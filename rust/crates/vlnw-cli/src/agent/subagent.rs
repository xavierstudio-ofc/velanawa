// © 2026 Velanawa · Dibuat oleh Xavier · MIT License · VLNW-XVR-20261214

//! Subagent dan papan tugas antar-agent.
//!
//! Paritas dengan `src/agent/subagent.ts` + `src/agent/tasks.ts`:
//! satu agent memegang satu tugas, tool dibatasi allowlist profil, budget lebih
//! kecil dari parent, dan subagent tidak boleh memanggil subagent (tool
//! `subagent_run` tidak ada di allowlist mana pun).

use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};

use serde_json::{json, Value};
use tokio::sync::watch;

use crate::agent::loop_::{AgentRunOptions, StreamFn};
use crate::agent::tools::{ToolDefinition, ToolOutcome, ToolRegistry};
use crate::agent::types::{AgentBudget, AgentEvent, ToolPermission};

pub const SUBAGENT_PROFILES: [&str; 3] = ["explorer", "reviewer", "editor"];
pub const SUBAGENT_TOOL_NAME: &str = "subagent_run";

/// Allowlist tool per profil; satu-satunya sumber kebenaran.
pub fn subagent_profile(profile: &str) -> Option<&'static [&'static str]> {
    match profile {
        "explorer" => Some(&["list_files", "read_file", "search_text"]),
        "reviewer" => Some(&[
            "read_file",
            "search_text",
            "git_status",
            "git_diff",
            "git_log",
            "git_show",
        ]),
        "editor" => Some(&[
            "read_file",
            "create_file",
            "edit_file",
            "apply_patch",
            "delete_file",
            "list_files",
            "search_text",
        ]),
        _ => None,
    }
}

/// Budget subagent; lebih kecil dari parent.
pub fn subagent_budget() -> AgentBudget {
    AgentBudget {
        max_iterations: 6,
        max_tool_calls_per_turn: 8,
        turn_timeout_ms: 90_000,
        tool_timeout_ms: 20_000,
        tool_output_bytes: 16 * 1024,
        max_consecutive_errors: 2,
        max_retries: 1,
        retry_base_delay_ms: 250,
        max_identical_tool_calls: 2,
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AgentTask {
    pub agent: String,
    pub objective: String,
    pub started_at: u128,
}

/// Satu agent hanya boleh memegang satu tugas pada satu waktu.
#[derive(Debug, Default)]
pub struct TaskBoard {
    tasks: std::collections::HashMap<String, AgentTask>,
}

impl TaskBoard {
    pub fn new() -> Self {
        Self::default()
    }

    /// `false` bila agent sudah memegang tugas lain.
    pub fn claim(&mut self, agent: &str, objective: &str) -> bool {
        if self.tasks.contains_key(agent) {
            return false;
        }

        let started_at = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |elapsed| elapsed.as_millis());

        self.tasks.insert(
            agent.to_string(),
            AgentTask {
                agent: agent.to_string(),
                objective: objective.to_string(),
                started_at,
            },
        );

        true
    }

    /// Aman walau agent tidak sedang bertugas.
    pub fn finish(&mut self, agent: &str) {
        self.tasks.remove(agent);
    }

    /// Agent yang masih bertugas, urut waktu mulai.
    pub fn list(&self) -> Vec<AgentTask> {
        let mut tasks: Vec<AgentTask> = self.tasks.values().cloned().collect();
        tasks.sort_by_key(|task| task.started_at);
        tasks
    }

    pub fn task_of(&self, agent: &str) -> Option<&AgentTask> {
        self.tasks.get(agent)
    }

    pub fn len(&self) -> usize {
        self.tasks.len()
    }

    pub fn is_empty(&self) -> bool {
        self.tasks.is_empty()
    }
}

/// Registry terbatas: hanya tool allowlist profil yang juga ada di parent.
pub fn restrict_tools_for_profile(parent: &ToolRegistry, profile: &str) -> ToolRegistry {
    let mut restricted = ToolRegistry::new();
    let Some(allowlist) = subagent_profile(profile) else {
        return restricted;
    };

    for name in allowlist {
        if let Some(tool) = parent.find(name) {
            // Klon berbagi implementasi asli: subagent menjalankan tool nyata,
            // bukan versi kosong.
            if restricted.register(tool.clone()).is_err() {
                continue;
            }
        }
    }
    restricted
}

/// Host yang menyediakan provider untuk subagent.
pub struct SubagentHost {
    pub options: AgentRunOptions,
    pub tools: Arc<ToolRegistry>,
    pub board: Option<Arc<Mutex<TaskBoard>>>,
    pub stream: Option<StreamFn>,
}

/// Menjalankan satu subagent dan mengembalikan envelope JSON.
pub async fn run_subagent(
    profile: &str,
    objective: &str,
    context: Option<&str>,
    host: &SubagentHost,
) -> ToolOutcome {
    let Some(allowlist) = subagent_profile(profile) else {
        return ToolOutcome {
            output: format!("Profile subagent tidak dikenal: {profile}"),
            is_error: true,
        };
    };

    if objective.trim().is_empty() {
        return ToolOutcome {
            output: "Objective subagent tidak boleh kosong.".to_string(),
            is_error: true,
        };
    }

    // Klaim sebelum kerja: dua agent tidak boleh memegang objective yang sama.
    if let Some(board) = &host.board {
        let claimed = match board.lock() {
            Ok(mut guard) => guard.claim(profile, objective),
            Err(_) => false,
        };

        if !claimed {
            return ToolOutcome {
                output: format!(
                    "Agent {profile} masih memegang tugas lain; selesaikan atau lepas dulu sebelum delegasi ulang."
                ),
                is_error: true,
            };
        }
    }

    let tools = restrict_tools_for_profile(&host.tools, profile);

    let mut system_lines: Vec<String> = Vec::new();
    if let Some(base) = &host.options.system {
        system_lines.push(base.clone());
    }
    system_lines.push(format!("Objective subagent: {objective}"));
    if let Some(context) = context {
        system_lines.push(format!("Konteks terbatas: {context}"));
    }
    system_lines.push(format!("Tool allowlist: {}", allowlist.join(", ")));
    system_lines.push(
        "Kembalikan JSON dengan kunci: goal, summary, files (opsional), tests (opsional)."
            .to_string(),
    );

    let mut options = AgentRunOptions::new(
        host.options.provider.clone(),
        host.options.model.clone(),
        host.options.workspace.clone(),
    );
    options.adapter = host.options.adapter;
    options.context = host.options.context.clone();
    options.tools = tools;
    options.policy = host.options.policy.clone();
    options.budget = subagent_budget();
    options.system = Some(system_lines.join("\n"));
    options.project_instructions = false;
    options.fallback = host.options.fallback.clone();
    options.max_tokens = host.options.max_tokens;
    options.temperature = host.options.temperature;
    if let Some(stream) = &host.stream {
        options = options.with_stream(stream.clone());
    }

    // `run_agent` meminjam sink event sehingga future-nya tidak `Send`.
    // Jalankan di thread sendiri dengan runtime current-thread; data yang
    // dikirim tetap `Send` (opsi sudah dimiliki).
    let goal = objective.to_string();
    let objective = objective.to_string();
    let outcome = tokio::task::spawn_blocking(move || {
        let runtime = match tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
        {
            Ok(runtime) => runtime,
            Err(error) => return (Err(error.to_string()), String::new()),
        };

        let mut final_text = String::new();
        let (_sender, mut cancelled) = watch::channel(false);

        let result = runtime.block_on(crate::agent::loop_::run_agent(
            &objective,
            options,
            &mut cancelled,
            &mut |event| {
                if let AgentEvent::TextDelta { text } = event {
                    final_text.push_str(&text);
                }
            },
        ));

        (
            result.map_err(|error| error.message.to_string()),
            final_text,
        )
    })
    .await;

    // Lepas klaim walau run gagal/dibatalkan, supaya agent tidak terkunci mati.
    if let Some(board) = &host.board {
        if let Ok(mut guard) = board.lock() {
            guard.finish(profile);
        }
    }

    let (result, final_text) = match outcome {
        Ok(value) => value,
        Err(error) => {
            return ToolOutcome {
                output: format!("Subagent gagal dijalankan: {error}"),
                is_error: true,
            }
        }
    };

    if let Err(message) = result {
        return ToolOutcome {
            output: format!("Subagent gagal: {message}"),
            is_error: true,
        };
    }

    let summary = if final_text.trim().is_empty() {
        "(subagent tidak mengembalikan teks)".to_string()
    } else {
        final_text
    };

    ToolOutcome {
        output: serde_json::to_string(&json!({
            "goal": goal,
            "summary": summary,
            "files": allowlist,
            "tests": "Tidak dijalankan oleh subagent; verifikasi nyata menjadi tanggung jawab parent.",
        }))
        .unwrap_or_else(|_| "{}".to_string()),
        is_error: false,
    }
}

/// Definisi tool `subagent_run` untuk registry parent.
pub fn create_subagent_tool(host: Arc<SubagentHost>) -> ToolDefinition {
    ToolDefinition::new(
        SUBAGENT_TOOL_NAME,
        "Jalankan subagent dengan objective, tool allowlist, dan batas lebih kecil dari parent.",
        json!({
            "type": "object",
            "properties": {
                "profile": { "type": "string", "enum": SUBAGENT_PROFILES },
                "objective": { "type": "string", "minLength": 1, "maxLength": 500 },
                "context": { "type": "string", "maxLength": 4000 },
            },
            "required": ["profile", "objective"],
            "additionalProperties": false,
        }),
        ToolPermission::Read,
        move |input: Value, _context| {
            let host = host.clone();
            Box::pin(async move {
                let Some(profile) = input.get("profile").and_then(Value::as_str) else {
                    return Ok(ToolOutcome {
                        output: "Profile subagent tidak dikenal.".to_string(),
                        is_error: true,
                    });
                };

                if !SUBAGENT_PROFILES.contains(&profile) {
                    return Ok(ToolOutcome {
                        output: format!("Profile subagent tidak dikenal: {profile}"),
                        is_error: true,
                    });
                }

                let Some(objective) = input.get("objective").and_then(Value::as_str) else {
                    return Ok(ToolOutcome {
                        output: "Objective subagent tidak boleh kosong.".to_string(),
                        is_error: true,
                    });
                };

                if objective.chars().count() > 500 {
                    return Ok(ToolOutcome {
                        output: "Objective subagent melebihi 500 karakter.".to_string(),
                        is_error: true,
                    });
                }

                let context = input.get("context").and_then(Value::as_str);
                Ok(run_subagent(profile, objective, context, &host).await)
            })
        },
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn papan_menolak_dua_tugas_untuk_agent_yang_sama() {
        let mut board = TaskBoard::new();
        assert!(board.claim("explorer", "cari bug"));
        assert!(!board.claim("explorer", "cari lain"));
        assert!(board.claim("reviewer", "tinjau"));

        board.finish("explorer");
        assert!(board.claim("explorer", "cari lagi"));
        assert_eq!(board.len(), 2);
    }

    #[test]
    fn finish_aman_untuk_agent_tak_bertugas() {
        let mut board = TaskBoard::new();
        board.finish("editor");
        assert!(board.is_empty());
    }

    #[test]
    fn allowlist_tidak_pernah_memuat_subagent() {
        for profile in SUBAGENT_PROFILES {
            let allowlist = subagent_profile(profile).unwrap();
            assert!(!allowlist.contains(&SUBAGENT_TOOL_NAME), "{profile}");
        }
    }

    #[test]
    fn profil_tidak_dikenal_tidak_punya_allowlist() {
        assert!(subagent_profile("lead").is_none());
    }

    #[test]
    fn budget_subagent_lebih_kecil_dari_default() {
        let budget = subagent_budget();
        let parent = AgentBudget::default();

        assert!(budget.max_iterations < parent.max_iterations);
        assert!(budget.max_tool_calls_per_turn < parent.max_tool_calls_per_turn);
        assert!(budget.turn_timeout_ms < parent.turn_timeout_ms);
        assert!(budget.tool_output_bytes < parent.tool_output_bytes);
    }

    #[test]
    fn registry_terbatas_hanya_berisi_allowlist() {
        use crate::agent::tools::ToolDefinition;

        let mut parent = ToolRegistry::new();
        for name in ["read_file", "edit_file", "run_shell"] {
            parent
                .register(ToolDefinition::new(
                    name,
                    "deskripsi",
                    json!({"type": "object"}),
                    ToolPermission::Read,
                    |_, _| {
                        Box::pin(async {
                            Ok(ToolOutcome {
                                output: String::new(),
                                is_error: false,
                            })
                        })
                    },
                ))
                .unwrap();
        }

        let explorer = restrict_tools_for_profile(&parent, "explorer");
        let names: Vec<&str> = explorer
            .list()
            .iter()
            .map(|tool| tool.name.as_str())
            .collect();
        assert_eq!(names, vec!["read_file"]);

        let reviewer = restrict_tools_for_profile(&parent, "reviewer");
        let names: Vec<&str> = reviewer
            .list()
            .iter()
            .map(|tool| tool.name.as_str())
            .collect();
        assert_eq!(names, vec!["read_file"]);
    }
}
