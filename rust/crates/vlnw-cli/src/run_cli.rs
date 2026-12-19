// © 2026 Velanawa · Dibuat oleh Xavier · MIT License · VLNW-XVR-20261214

//! `velanawa run "<task>"`: mode eksekusi non-interaktif/automation.
//!
//! Menjalankan agent engine menggunakan Deterministic State Router (tanpa
//! bloated system prompt), auto-save turn ke SQLite, dan Output Guard check.

use std::path::Path;
use std::sync::{Arc, Mutex};

use serde_json::json;
use tokio::sync::watch;

use crate::agent::effort::DEFAULT_EFFORT;
use crate::agent::loop_::{run_agent, AgentRunOptions, FallbackCandidate};
use crate::agent::policy::PolicyEngine;
use crate::agent::session::{SessionLog, SessionMeta};
use crate::agent::tools::ToolRegistry;
use crate::agent::types::{AgentBudget, AgentEvent, AgentStopReason, PolicyAction, ToolPermission};
use crate::config_store::ConfigStore;
use crate::db::HistoryDb;
use crate::env_config::RuntimeConfig;
use crate::errors::VelanawaError;
use crate::mcp::manager::McpManager;
use crate::mcp::store::McpConfigStore;
use crate::output;
use crate::paths::AppPaths;
use crate::provider::registry::Registry;
use crate::provider::{Adapter, AdapterContext};
use crate::terminal::sanitize;
use crate::theme::{Color, Theme};
use crate::tools::register::{register_all_tools, RegisterOptions};
use crate::ui::highlight::highlight_markdown;

pub struct RunOptions {
    pub task: String,
    pub model_selector: Option<String>,
    pub session_id: Option<String>,
    pub max_iterations: Option<u32>,
    pub allow_shell: bool,
    pub json_output: bool,
}

pub async fn run_task(
    theme: &Theme,
    paths: &AppPaths,
    workspace: &Path,
    opts: RunOptions,
) -> Result<i32, VelanawaError> {
    if opts.task.trim().is_empty() {
        return Err(VelanawaError::new(
            "ERR_TASK_EMPTY",
            "Tugas tidak boleh kosong. Contoh: velanawa run \"jalankan cargo check\"",
        ));
    }

    let runtime = RuntimeConfig::load(workspace, &paths.config_dir).unwrap_or_default();
    let registry = Registry::load(ConfigStore::new(&paths.config_dir))?;

    let (provider_id, model_id) = match opts.model_selector.as_deref() {
        Some(sel) => sel.split_once('/').ok_or_else(|| {
            VelanawaError::new(
                "ERR_MODEL_SELECTOR_INVALID",
                format!("Format model harus <provider>/<model>: {}", sanitize(sel)),
            )
        })?,
        None => {
            let def = registry.config().default_model.as_ref().ok_or_else(|| {
                VelanawaError::new(
                    "ERR_MODEL_NOT_CONFIGURED",
                    "Belum ada model default. Jalankan `velanawa provider add` lalu `velanawa model use <provider>/<model>`.",
                )
            })?;
            (def.provider_id.as_str(), def.model_id.as_str())
        }
    };

    let provider = registry
        .list()
        .iter()
        .find(|p| p.id == provider_id)
        .cloned()
        .ok_or_else(|| {
            VelanawaError::new(
                "ERR_PROVIDER_NOT_FOUND",
                format!("Provider tidak ditemukan: {}", sanitize(provider_id)),
            )
        })?;

    let mut tools = ToolRegistry::new();
    register_all_tools(&mut tools, RegisterOptions::new(workspace))
        .map_err(|err| VelanawaError::new(err.code, err.message))?;

    // Hubungkan server MCP yang aktif (gagal satu server tidak menghentikan run).
    let env = std::env::vars().collect();
    let mut mcp_manager = McpManager::new(workspace, env);
    if let Ok(mcp_cfg) = McpConfigStore::new(&paths.config_dir).load() {
        mcp_manager
            .connect_enabled(&mut tools, &mcp_cfg.servers, &mut |notice| {
                if !opts.json_output {
                    output::error_line(&theme.dim(&format!("[mcp] {}", sanitize(&notice.message))));
                }
            })
            .await;
    }

    let mut overrides = vec![
        (ToolPermission::Read, PolicyAction::Allow),
        (ToolPermission::Create, PolicyAction::Allow),
        (ToolPermission::Edit, PolicyAction::Allow),
        (ToolPermission::GitRead, PolicyAction::Allow),
        (ToolPermission::Delete, PolicyAction::Deny),
        (ToolPermission::External, PolicyAction::Deny),
        (ToolPermission::Secret, PolicyAction::Deny),
    ];
    if opts.allow_shell {
        overrides.push((ToolPermission::Shell, PolicyAction::Allow));
    } else {
        overrides.push((ToolPermission::Shell, PolicyAction::Deny));
    }
    let policy = PolicyEngine::with_overrides(&overrides);

    let mut budget = AgentBudget {
        max_iterations: opts.max_iterations.unwrap_or(runtime.agent.max_iterations),
        max_tool_calls_per_turn: runtime.agent.max_tool_calls_per_turn,
        turn_timeout_ms: runtime.agent.turn_timeout_ms,
        tool_timeout_ms: runtime.agent.tool_timeout_ms,
        tool_output_bytes: runtime.agent.tool_output_bytes,
        ..DEFAULT_EFFORT.budget()
    };
    if let Some(max_it) = opts.max_iterations {
        budget.max_iterations = max_it.clamp(1, 32);
    }

    let session_id = opts
        .session_id
        .unwrap_or_else(crate::agent::session::new_session_id);

    // Siapkan konteks ringkas dari SQLite jika melanjutkan sesi.
    let db = HistoryDb::open(runtime.db_path(&paths.data_dir), runtime.database.wal_mode).ok();
    let resume_summary = db
        .as_ref()
        .and_then(|d| {
            d.compact_resume_context(&session_id, runtime.agent.max_summary_chars)
                .ok()
                .flatten()
        });

    if let Some(ref d) = db {
        let _ = d.ensure_session(
            &session_id,
            "",
            &workspace.to_string_lossy(),
            provider_id,
            model_id,
        );
        let _ = d.append_message(&session_id, "user", &opts.task, 0, 0);
    }

    let session_log = Arc::new(Mutex::new(SessionLog::new(
        &session_id,
        SessionMeta {
            workspace: workspace.to_string_lossy().to_string(),
            provider: provider_id.to_string(),
            model: model_id.to_string(),
            summary: resume_summary.clone(),
            ..SessionMeta::default()
        },
    )));

    let mut run_opts = AgentRunOptions::new(provider.clone(), model_id, workspace.to_path_buf());
    run_opts.adapter = Adapter::for_protocol(provider.protocol);
    run_opts.context = AdapterContext::from_provider(&provider)?;
    run_opts.tools = tools;
    run_opts.policy = policy;
    run_opts.budget = budget;
    run_opts.system = resume_summary;
    run_opts.session = Some(Arc::clone(&session_log));
    run_opts.fallback = Vec::<FallbackCandidate>::new();

    let (_tx, mut rx) = watch::channel(false);
    let mut final_text = String::new();
    let mut stop_reason = AgentStopReason::Completed;
    let mut input_tokens = 0u64;
    let mut output_tokens = 0u64;
    let mut tool_count = 0usize;

    let mut emit = |event: AgentEvent| match event {
        AgentEvent::TextDelta { text } => {
            if !opts.json_output && !theme.enabled() {
                print!("{text}");
            }
            final_text.push_str(&text);
        }
        AgentEvent::ToolResult(res) => {
            tool_count += 1;
            if let Some(ref d) = db {
                let code = res
                    .error
                    .as_ref()
                    .and_then(|e| e.detail_code.as_deref())
                    .or_else(|| res.error.as_ref().map(|e| e.code.as_str()));
                let _ = d.record_tool_call(
                    &session_id,
                    &res.call_id,
                    &res.name,
                    "{}",
                    res.ok,
                    code,
                    res.duration_ms,
                    res.output.len() as u64,
                );
            }
            if !opts.json_output {
                let badge = if res.ok {
                    theme.paint(Color::Success, "OK")
                } else {
                    theme.paint(Color::Error, "ERR")
                };
                output::error_line(&format!(
                    "  [{badge}] {} ({} ms)",
                    sanitize(&res.name),
                    res.duration_ms
                ));
            }
        }
        AgentEvent::Notice { message, .. } => {
            if !opts.json_output {
                output::error_line(&theme.paint(Color::Warning, &sanitize(&message)));
            }
        }
        AgentEvent::Completed {
            stop_reason: reason,
            text,
            input_tokens: inp,
            output_tokens: out,
            error,
            ..
        } => {
            stop_reason = reason;
            if !text.is_empty() {
                final_text = text;
            }
            input_tokens = inp.unwrap_or(0);
            output_tokens = out.unwrap_or(0);
            if let Some(err) = error {
                if !opts.json_output {
                    output::error_line(&format!("Error ({}): {}", err.category, sanitize(&err.message)));
                }
            }
        }
        _ => {}
    };

    run_agent(&opts.task, run_opts, &mut rx, &mut emit).await?;

    if let Some(ref d) = db {
        let _ = d.append_message(&session_id, "assistant", &final_text, input_tokens, output_tokens);
    }

    if opts.json_output {
        output::json(&json!({
            "sessionId": session_id,
            "stopReason": stop_reason.as_str(),
            "toolCalls": tool_count,
            "inputTokens": input_tokens,
            "outputTokens": output_tokens,
            "text": final_text,
        }));
    } else if theme.enabled() && !final_text.is_empty() {
        output::line(&highlight_markdown(theme, &final_text));
    } else if !final_text.is_empty() {
        output::line("");
    }

    let ok = stop_reason == AgentStopReason::Completed;
    Ok(i32::from(!ok))
}
