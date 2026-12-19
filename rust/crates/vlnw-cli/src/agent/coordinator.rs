// © 2026 Velanawa · Dibuat oleh Xavier · MIT License · VLNW-XVR-20261214

//! Satu-satunya jalan eksekusi tool.
//!
//! Paritas dengan `src/agent/coordinator.ts`. Urutan: parse argumen → validasi
//! schema → evaluasi policy → approval → eksekusi dengan timeout/abort → batasi
//! output. Argumen rusak atau tidak valid tidak pernah sampai ke `execute`.

use std::future::Future;
use std::sync::Arc;
use std::time::{Duration, Instant};

use serde_json::Value;
use tokio::sync::watch;

use crate::agent::bytes::truncate_utf8;
use crate::agent::policy::PolicyEngine;
use crate::agent::tool_call::{parse_tool_call_arguments, validate_tool_input, ParsedArguments};
use crate::agent::tools::{ToolContext, ToolRegistry};
use crate::agent::types::{
    AgentBudget, ApprovalRequest, PolicyAction, ToolErrorInfo, ToolFailureCode, ToolResult,
};
use crate::provider::redact::truncate;

/// Handler approval; `None` berarti pengguna menolak.
pub type ApprovalFuture = std::pin::Pin<Box<dyn Future<Output = bool> + Send>>;
pub type ApprovalHandler = Arc<dyn Fn(ApprovalRequest) -> ApprovalFuture + Send + Sync>;

pub struct ToolCoordinator {
    tools: ToolRegistry,
    policy: PolicyEngine,
    budget: AgentBudget,
    workspace: std::path::PathBuf,
    approve: Option<ApprovalHandler>,
    output_sink: Option<crate::tools::process::OutputSink>,
}

impl ToolCoordinator {
    pub fn new(
        tools: ToolRegistry,
        policy: PolicyEngine,
        budget: AgentBudget,
        workspace: std::path::PathBuf,
    ) -> Self {
        Self {
            tools,
            policy,
            budget,
            workspace,
            approve: None,
            output_sink: None,
        }
    }

    pub fn with_approval(mut self, approve: ApprovalHandler) -> Self {
        self.approve = Some(approve);
        self
    }

    /// Menampilkan output command saat berjalan (paritas terminal).
    pub fn with_output_sink(mut self, sink: crate::tools::process::OutputSink) -> Self {
        self.output_sink = Some(sink);
        self
    }

    pub fn registry_ref(&self) -> &ToolRegistry {
        &self.tools
    }

    /// Eksekusi satu tool call; kegagalan apa pun menjadi [`ToolResult`] `ok: false`.
    pub async fn execute(
        &self,
        call_id: &str,
        name: &str,
        arguments: &str,
        cancelled: &mut watch::Receiver<bool>,
    ) -> ToolResult {
        let started = Instant::now();

        if *cancelled.borrow() {
            return failure(
                call_id,
                name,
                ToolFailureCode::Cancelled,
                "Run dibatalkan sebelum tool dijalankan.",
                started,
            );
        }

        let Some(tool) = self.tools.find(name) else {
            return failure(
                call_id,
                name,
                ToolFailureCode::UnknownTool,
                format!("Tool \"{name}\" tidak terdaftar dan tidak dijalankan."),
                started,
            );
        };

        let input = match parse_tool_call_arguments(arguments) {
            ParsedArguments::Ok(map) => Value::Object(map),
            ParsedArguments::Err(reason) => {
                return failure(
                    call_id,
                    name,
                    ToolFailureCode::MalformedArguments,
                    format!("Argumen tool tidak dieksekusi: {reason}."),
                    started,
                );
            }
        };

        let issues = validate_tool_input(&tool.input_schema, &input);
        if !issues.is_empty() {
            return failure(
                call_id,
                name,
                ToolFailureCode::InvalidArguments,
                format!("Argumen tool tidak dieksekusi: {}.", issues.join("; ")),
                started,
            );
        }

        let decision = self.policy.evaluate(tool.permission);
        if decision.action == PolicyAction::Deny {
            return failure(
                call_id,
                name,
                ToolFailureCode::PolicyDenied,
                format!("Tool ditolak: {}.", decision.reason),
                started,
            );
        }

        if decision.action == PolicyAction::Ask {
            let Some(approve) = &self.approve else {
                return failure(
                    call_id,
                    name,
                    ToolFailureCode::PolicyDenied,
                    "Persetujuan diperlukan tetapi tidak ada approval handler; tool tidak dijalankan.",
                    started,
                );
            };

            let request = ApprovalRequest {
                tool_name: name.to_string(),
                permission: tool.permission,
                description: tool.description.clone(),
                input: input.clone(),
            };

            // Approval juga harus bisa dibatalkan; abort bukan penolakan.
            let approved = tokio::select! {
                result = approve(request) => result,
                _ = wait_cancel(cancelled) => {
                    return failure(
                        call_id,
                        name,
                        ToolFailureCode::Cancelled,
                        "Run dibatalkan saat menunggu persetujuan; tool tidak dijalankan.",
                        started,
                    );
                }
            };

            if !approved {
                return failure(
                    call_id,
                    name,
                    ToolFailureCode::ApprovalDenied,
                    "Pengguna menolak eksekusi tool.",
                    started,
                );
            }
        }

        let timeout_ms = tool.timeout_ms.unwrap_or(self.budget.tool_timeout_ms);
        let context = ToolContext {
            workspace: self.workspace.clone(),
            tool_output_bytes: self.budget.tool_output_bytes,
            output_sink: self.output_sink.clone(),
        };

        let outcome = {
            let future = tool.call(input, context);
            let handle = tokio::time::sleep(Duration::from_millis(timeout_ms));
            tokio::pin!(handle);

            tokio::select! {
                result = future => Some(result),
                _ = &mut handle => None,
                _ = wait_cancel(cancelled) => {
                    return failure(
                        call_id,
                        name,
                        ToolFailureCode::Cancelled,
                        "Eksekusi tool dibatalkan.",
                        started,
                    );
                }
            }
        };

        let outcome = match outcome {
            Some(Ok(outcome)) => outcome,
            Some(Err(message)) => {
                let (detail_code, text) = match crate::tools::split_coded_tool_error(&message) {
                    Some((code, message)) => (Some(code.to_string()), message.to_string()),
                    None => (None, message),
                };
                let message = if text.trim().is_empty() {
                    "Tool gagal tanpa pesan error.".to_string()
                } else {
                    truncate(&text, 600)
                };
                return failure_with_detail(
                    call_id,
                    name,
                    ToolFailureCode::ToolFailed,
                    detail_code,
                    message,
                    started,
                );
            }
            None => {
                return failure(
                    call_id,
                    name,
                    ToolFailureCode::Timeout,
                    format!(
                        "Tool melebihi batas waktu {timeout_ms} ms; proses mungkin masih berjalan bila tool tidak mendukung pembatalan."
                    ),
                    started,
                );
            }
        };

        let limited = truncate_utf8(&outcome.output, self.budget.tool_output_bytes);
        if outcome.is_error {
            // Output error dari tool membawa kode stabil (mis. ERR_PATH_NOT_FOUND)
            // yang harus sampai ke model dan UI, bukan diganti `tool_failed`.
            let (detail_code, message) = match crate::tools::split_coded_tool_error(&limited.text) {
                Some((code, message)) => (Some(code.to_string()), message.to_string()),
                None => (None, limited.text.clone()),
            };
            let message = if message.trim().is_empty() {
                "Tool melaporkan kegagalan tanpa pesan.".to_string()
            } else {
                truncate(&message, 2_000)
            };
            return ToolResult {
                call_id: call_id.to_string(),
                name: name.to_string(),
                ok: false,
                output: message.clone(),
                duration_ms: started.elapsed().as_millis() as u64,
                truncated: limited.truncated,
                error: Some(ToolErrorInfo {
                    code: ToolFailureCode::ToolFailed,
                    detail_code,
                    message,
                }),
            };
        }

        ToolResult {
            call_id: call_id.to_string(),
            name: name.to_string(),
            ok: true,
            output: limited.text,
            duration_ms: started.elapsed().as_millis() as u64,
            truncated: limited.truncated,
            error: None,
        }
    }
}

/// Lihat catatan di `loop::wait_cancel`: pengirim hilang berarti tidak ada
/// pembatalan, bukan pembatalan.
async fn wait_cancel(cancelled: &mut watch::Receiver<bool>) {
    if cancelled.changed().await.is_err() {
        std::future::pending::<()>().await;
    }
}

fn failure(
    call_id: &str,
    name: &str,
    code: ToolFailureCode,
    message: impl Into<String>,
    started: Instant,
) -> ToolResult {
    failure_with_detail(call_id, name, code, None, message, started)
}

fn failure_with_detail(
    call_id: &str,
    name: &str,
    code: ToolFailureCode,
    detail_code: Option<String>,
    message: impl Into<String>,
    started: Instant,
) -> ToolResult {
    ToolResult {
        call_id: call_id.to_string(),
        name: name.to_string(),
        ok: false,
        output: String::new(),
        duration_ms: started.elapsed().as_millis() as u64,
        truncated: false,
        error: Some(ToolErrorInfo {
            code,
            detail_code,
            message: message.into(),
        }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agent::effort::PLAN_MODE_POLICY;
    use crate::agent::tools::{ToolDefinition, ToolOutcome};
    use crate::agent::types::ToolPermission;
    use serde_json::json;

    fn registry(name: &str) -> ToolRegistry {
        let mut registry = ToolRegistry::new();
        registry
            .register(ToolDefinition::new(
                name,
                "uji",
                json!({ "type": "object", "properties": { "path": { "type": "string" } } }),
                ToolPermission::Read,
                |_input, _context| {
                    Box::pin(async {
                        Ok(ToolOutcome {
                            output: "isi".into(),
                            is_error: false,
                        })
                    })
                },
            ))
            .unwrap();
        registry
    }

    fn coordinator(tools: ToolRegistry, policy: PolicyEngine) -> ToolCoordinator {
        ToolCoordinator::new(tools, policy, AgentBudget::default(), std::env::temp_dir())
    }

    #[tokio::test]
    async fn argumen_rusak_tidak_dieksekusi() {
        let (_tx, mut rx) = watch::channel(false);
        let result = coordinator(registry("baca"), PolicyEngine::default())
            .execute("c1", "baca", "{bukan json", &mut rx)
            .await;

        assert!(!result.ok);
        assert_eq!(
            result.error.unwrap().code,
            ToolFailureCode::MalformedArguments
        );
    }

    #[tokio::test]
    async fn tool_tak_dikenal_ditolak() {
        let (_tx, mut rx) = watch::channel(false);
        let result = coordinator(registry("baca"), PolicyEngine::default())
            .execute("c1", "hapus", "{}", &mut rx)
            .await;
        assert_eq!(result.error.unwrap().code, ToolFailureCode::UnknownTool);
    }

    #[tokio::test]
    async fn skema_tidak_cocok_ditolak() {
        let (_tx, mut rx) = watch::channel(false);
        let result = coordinator(registry("baca"), PolicyEngine::default())
            .execute("c1", "baca", r#"{"path":5}"#, &mut rx)
            .await;

        let error = result.error.unwrap();
        assert_eq!(error.code, ToolFailureCode::InvalidArguments);
        assert!(error.message.contains("harus bertipe string"));
    }

    #[tokio::test]
    async fn plan_mode_menolak_sebelum_eksekusi() {
        let (_tx, mut rx) = watch::channel(false);
        let policy = PolicyEngine::with_overrides(&PLAN_MODE_POLICY);
        let result = coordinator(registry("baca"), policy)
            .execute("c1", "baca", "{}", &mut rx)
            .await;

        // Read tetap allow di plan mode.
        assert!(result.ok);

        let mut tools = ToolRegistry::new();
        tools
            .register(ToolDefinition::new(
                "tulis",
                "uji",
                json!({ "type": "object" }),
                ToolPermission::Edit,
                |_input, _context| {
                    Box::pin(async {
                        Ok(ToolOutcome {
                            output: "x".into(),
                            is_error: false,
                        })
                    })
                },
            ))
            .unwrap();

        let policy = PolicyEngine::with_overrides(&PLAN_MODE_POLICY);
        let result = coordinator(tools, policy)
            .execute("c1", "tulis", "{}", &mut rx)
            .await;
        assert_eq!(result.error.unwrap().code, ToolFailureCode::PolicyDenied);
    }

    #[tokio::test]
    async fn ask_tanpa_handler_berarti_deny() {
        let (_tx, mut rx) = watch::channel(false);
        let mut tools = ToolRegistry::new();
        tools
            .register(ToolDefinition::new(
                "hapus",
                "uji",
                json!({ "type": "object" }),
                ToolPermission::Delete,
                |_input, _context| {
                    Box::pin(async {
                        Ok(ToolOutcome {
                            output: String::new(),
                            is_error: false,
                        })
                    })
                },
            ))
            .unwrap();

        let result = coordinator(tools, PolicyEngine::default())
            .execute("c1", "hapus", "{}", &mut rx)
            .await;
        let error = result.error.unwrap();
        assert_eq!(error.code, ToolFailureCode::PolicyDenied);
        assert!(error.message.contains("tidak ada approval handler"));
    }

    #[tokio::test]
    async fn approval_ditolak_dilaporkan() {
        let (_tx, mut rx) = watch::channel(false);
        let mut tools = ToolRegistry::new();
        tools
            .register(ToolDefinition::new(
                "hapus",
                "uji",
                json!({ "type": "object" }),
                ToolPermission::Delete,
                |_input, _context| {
                    Box::pin(async {
                        Ok(ToolOutcome {
                            output: String::new(),
                            is_error: false,
                        })
                    })
                },
            ))
            .unwrap();

        let approve: ApprovalHandler = Arc::new(|_request| Box::pin(async { false }));
        let result = ToolCoordinator::new(
            tools,
            PolicyEngine::default(),
            AgentBudget::default(),
            std::env::temp_dir(),
        )
        .with_approval(approve)
        .execute("c1", "hapus", "{}", &mut rx)
        .await;

        assert_eq!(result.error.unwrap().code, ToolFailureCode::ApprovalDenied);
    }

    #[tokio::test]
    async fn output_dipotong_sesuai_budget() {
        let (_tx, mut rx) = watch::channel(false);
        let mut tools = ToolRegistry::new();
        tools
            .register(ToolDefinition::new(
                "baca",
                "uji",
                json!({ "type": "object" }),
                ToolPermission::Read,
                |_input, _context| {
                    Box::pin(async {
                        Ok(ToolOutcome {
                            output: "x".repeat(100),
                            is_error: false,
                        })
                    })
                },
            ))
            .unwrap();

        let budget = AgentBudget {
            tool_output_bytes: 8,
            ..AgentBudget::default()
        };
        let result =
            ToolCoordinator::new(tools, PolicyEngine::default(), budget, std::env::temp_dir())
                .execute("c1", "baca", "{}", &mut rx)
                .await;

        assert!(result.ok);
        assert!(result.truncated);
        assert_eq!(result.output, "xxxxxxxx");
    }

    #[tokio::test]
    async fn timeout_dilaporkan() {
        let (_tx, mut rx) = watch::channel(false);
        let mut tools = ToolRegistry::new();
        tools
            .register(
                ToolDefinition::new(
                    "lambat",
                    "uji",
                    json!({ "type": "object" }),
                    ToolPermission::Read,
                    |_input, _context| {
                        Box::pin(async {
                            tokio::time::sleep(Duration::from_secs(5)).await;
                            Ok(ToolOutcome {
                                output: String::new(),
                                is_error: false,
                            })
                        })
                    },
                )
                .with_timeout(10),
            )
            .unwrap();

        let result = ToolCoordinator::new(
            tools,
            PolicyEngine::default(),
            AgentBudget::default(),
            std::env::temp_dir(),
        )
        .execute("c1", "lambat", "{}", &mut rx)
        .await;

        assert_eq!(result.error.unwrap().code, ToolFailureCode::Timeout);
    }
}
