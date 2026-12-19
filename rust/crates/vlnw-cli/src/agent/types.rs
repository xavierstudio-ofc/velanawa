// © 2026 Velanawa · Dibuat oleh Xavier · MIT License · VLNW-XVR-20261214

//! Tipe runtime agent yang stabil.
//!
//! Paritas dengan `src/agent/types.ts`. Nilai default budget di sini adalah
//! kontrak: mengubahnya mengubah perilaku semua tingkatan `/effort`.

use serde_json::Value;

/// Permission class yang menentukan kebijakan default sebuah tool.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ToolPermission {
    Read,
    Create,
    Edit,
    Delete,
    Shell,
    Network,
    GitRead,
    GitWrite,
    External,
    Secret,
}

impl ToolPermission {
    pub const ALL: [Self; 10] = [
        Self::Read,
        Self::Create,
        Self::Edit,
        Self::Delete,
        Self::Shell,
        Self::Network,
        Self::GitRead,
        Self::GitWrite,
        Self::External,
        Self::Secret,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Read => "read",
            Self::Create => "create",
            Self::Edit => "edit",
            Self::Delete => "delete",
            Self::Shell => "shell",
            Self::Network => "network",
            Self::GitRead => "git-read",
            Self::GitWrite => "git-write",
            Self::External => "external",
            Self::Secret => "secret",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|entry| entry.as_str() == value)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PolicyAction {
    Allow,
    Ask,
    Deny,
}

impl PolicyAction {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Allow => "allow",
            Self::Ask => "ask",
            Self::Deny => "deny",
        }
    }
}

/// Alasan yang tampil ke pengguna; teksnya sama dengan versi Node.
pub fn action_reason(action: PolicyAction) -> &'static str {
    match action {
        PolicyAction::Allow => "diizinkan oleh kebijakan default",
        PolicyAction::Ask => "memerlukan persetujuan pengguna",
        PolicyAction::Deny => "ditolak oleh kebijakan default",
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PolicyDecision {
    pub action: PolicyAction,
    pub reason: &'static str,
}

/// Budget runtime; semua nilai positif dan dibatasi agar tidak membuka DoS.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AgentBudget {
    pub max_iterations: u32,
    pub max_tool_calls_per_turn: u32,
    pub turn_timeout_ms: u64,
    pub tool_timeout_ms: u64,
    pub tool_output_bytes: usize,
    pub max_consecutive_errors: u32,
    pub max_retries: u32,
    pub retry_base_delay_ms: u64,
    pub max_identical_tool_calls: u32,
}

impl Default for AgentBudget {
    fn default() -> Self {
        Self {
            max_iterations: 8,
            max_tool_calls_per_turn: 16,
            turn_timeout_ms: 120_000,
            tool_timeout_ms: 30_000,
            tool_output_bytes: 32 * 1024,
            max_consecutive_errors: 3,
            max_retries: 2,
            retry_base_delay_ms: 250,
            max_identical_tool_calls: 3,
        }
    }
}

/// Alasan agent berhenti; dipakai UI dan audit.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AgentStopReason {
    Completed,
    Cancelled,
    Timeout,
    IterationBudget,
    ToolBudget,
    ConsecutiveErrors,
    PolicyDenied,
    RepeatedToolCall,
    ProviderError,
}

impl AgentStopReason {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Completed => "completed",
            Self::Cancelled => "cancelled",
            Self::Timeout => "timeout",
            Self::IterationBudget => "iteration_budget",
            Self::ToolBudget => "tool_budget",
            Self::ConsecutiveErrors => "consecutive_errors",
            Self::PolicyDenied => "policy_denied",
            Self::RepeatedToolCall => "repeated_tool_call",
            Self::ProviderError => "provider_error",
        }
    }
}

/// Kode kegagalan tool yang stabil.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ToolFailureCode {
    UnknownTool,
    MalformedArguments,
    InvalidArguments,
    PolicyDenied,
    ApprovalDenied,
    ToolFailed,
    Timeout,
    Cancelled,
    OutputTooLarge,
}

impl ToolFailureCode {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::UnknownTool => "unknown_tool",
            Self::MalformedArguments => "malformed_arguments",
            Self::InvalidArguments => "invalid_arguments",
            Self::PolicyDenied => "policy_denied",
            Self::ApprovalDenied => "approval_denied",
            Self::ToolFailed => "tool_failed",
            Self::Timeout => "timeout",
            Self::Cancelled => "cancelled",
            Self::OutputTooLarge => "output_too_large",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToolErrorInfo {
    pub code: ToolFailureCode,
    /// Kode stabil dari tool (mis. `ERR_PATH_NOT_FOUND`) bila tersedia.
    pub detail_code: Option<String>,
    pub message: String,
}

/// Hasil eksekusi tool yang selalu aman dikirim kembali ke model.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToolResult {
    pub call_id: String,
    pub name: String,
    pub ok: bool,
    pub output: String,
    pub duration_ms: u64,
    pub truncated: bool,
    pub error: Option<ToolErrorInfo>,
}

/// Permintaan approval; harus spesifik pada aksi yang akan dijalankan.
#[derive(Debug, Clone, PartialEq)]
pub struct ApprovalRequest {
    pub tool_name: String,
    pub permission: ToolPermission,
    pub description: String,
    pub input: Value,
}

/// Event runtime yang dikonsumsi UI atau printer CLI.
///
/// Beberapa varian baru dipakai loop (langkah berikutnya), jadi konstruksinya
/// belum ada di modul ini.
#[allow(dead_code)]
#[derive(Debug, Clone, PartialEq)]
pub enum AgentEvent {
    TurnStart {
        iteration: u32,
    },
    TextDelta {
        text: String,
    },
    ToolCallStart {
        id: String,
        name: String,
    },
    ToolCall {
        id: String,
        name: String,
        arguments: String,
    },
    ToolResult(Box<ToolResult>),
    Notice {
        level: NoticeLevel,
        message: String,
    },
    Usage {
        input_tokens: Option<u64>,
        output_tokens: Option<u64>,
    },
    Completed {
        stop_reason: AgentStopReason,
        iterations: u32,
        text: String,
        finish_reason: crate::provider::StopReason,
        input_tokens: Option<u64>,
        output_tokens: Option<u64>,
        error: Option<ProviderFailure>,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NoticeLevel {
    Info,
    Warning,
}

#[allow(dead_code)]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProviderFailure {
    pub category: &'static str,
    pub message: String,
}
