// © 2026 Velanawa · Dibuat oleh Xavier · MIT License · VLNW-XVR-20261214

//! Universal MCP (Model Context Protocol) client (`2025-06-18`).
//!
//! Mendukung transport: `stdio`, `sse` (legacy HTTP+SSE), dan `streamable-http`.
//! Dilengkapi health-check, timeout aman, auto-reconnect, dan risk guard.

pub mod client;
pub mod http_client;
pub mod manager;
pub mod protocol;
pub mod risk;
pub mod schema;
pub mod store;
pub mod tools;

use serde::{Deserialize, Serialize};

/// Versi protokol yang dikirim saat `initialize`; versi lain ditolak.
pub const MCP_PROTOCOL_VERSION: &str = "2025-06-18";
pub const MCP_CONFIG_FILE_NAME: &str = "mcp.json";
pub const MCP_CONFIG_SCHEMA_VERSION: u32 = 1;
pub const DEFAULT_MCP_TIMEOUT_MS: u64 = 30_000;

/// Permission server MCP. `allow` sengaja tidak ada: setiap panggilan tool
/// adalah aksi eksternal yang wajib melewati approval atau ditolak.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum McpPermission {
    #[default]
    Ask,
    Deny,
}

impl McpPermission {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Ask => "ask",
            Self::Deny => "deny",
        }
    }
}

/// Transport MCP universal yang didukung.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum McpTransport {
    #[default]
    #[serde(rename = "stdio")]
    Stdio,
    #[serde(rename = "sse")]
    Sse,
    #[serde(rename = "streamable-http")]
    StreamableHttp,
}

impl McpTransport {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Stdio => "stdio",
            Self::Sse => "sse",
            Self::StreamableHttp => "streamable-http",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        match value.trim().to_ascii_lowercase().as_str() {
            "stdio" => Some(Self::Stdio),
            "sse" => Some(Self::Sse),
            "streamable-http" | "http" => Some(Self::StreamableHttp),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct McpServerConfig {
    pub id: String,
    pub name: String,
    pub transport: McpTransport,
    /// Wajib untuk `stdio`.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub command: String,
    #[serde(default)]
    pub args: Vec<String>,
    /// Nilai wajib referensi `env:NAMA`; secret plaintext ditolak saat validasi.
    #[serde(default)]
    pub env: std::collections::BTreeMap<String, String>,
    /// Wajib untuk `sse` dan `streamable-http`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    /// Header HTTP; nilai wajib referensi `env:NAMA`.
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub headers: std::collections::BTreeMap<String, String>,
    #[serde(default)]
    pub allow_insecure_http: bool,
    #[serde(default)]
    pub allow_private_network: bool,
    #[serde(default)]
    pub permission: McpPermission,
    /// Default `false`: server baru tidak pernah dihubungkan diam-diam.
    #[serde(default)]
    pub enabled: bool,
    #[serde(default = "default_timeout")]
    pub timeout_ms: u64,
}

fn default_timeout() -> u64 {
    DEFAULT_MCP_TIMEOUT_MS
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct McpConfig {
    pub schema_version: u32,
    #[serde(default)]
    pub servers: Vec<McpServerConfig>,
}

impl McpConfig {
    pub fn empty() -> Self {
        Self {
            schema_version: MCP_CONFIG_SCHEMA_VERSION,
            servers: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct McpServerInfo {
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    pub version: String,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct McpInitializeResult {
    pub protocol_version: String,
    pub capabilities: serde_json::Value,
    pub server_info: McpServerInfo,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub instructions: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct McpDiscoveredTool {
    pub name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    pub description: String,
    pub input_schema: serde_json::Value,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct McpRejectedTool {
    pub name: String,
    pub reason: String,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct McpToolDiscovery {
    pub tools: Vec<McpDiscoveredTool>,
    pub rejected: Vec<McpRejectedTool>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct McpToolCallOutcome {
    pub output: String,
    pub is_error: bool,
}

/// Error MCP dengan kode stabil; pesan tidak pernah memuat secret.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct McpError {
    pub code: &'static str,
    pub message: String,
    pub rpc_code: Option<i64>,
}

impl McpError {
    pub fn new(code: &'static str, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
            rpc_code: None,
        }
    }

    pub fn with_rpc(code: &'static str, message: impl Into<String>, rpc_code: i64) -> Self {
        Self {
            code,
            message: message.into(),
            rpc_code: Some(rpc_code),
        }
    }
}

impl std::fmt::Display for McpError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(formatter, "{}", self.message)
    }
}

impl std::error::Error for McpError {}

impl McpError {
    /// Menerjemahkan ke error CLI dengan kode stabil yang sama.
    pub fn into_velanawa(self) -> crate::errors::VelanawaError {
        crate::errors::VelanawaError::new(self.code, self.message)
    }
}

/// Identitas klien yang dikirim saat `initialize`.
pub fn client_info() -> serde_json::Value {
    serde_json::json!({
        "name": "velanawa",
        "title": "Velanawa",
        "version": crate::version::VERSION,
    })
}
