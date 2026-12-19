// © 2026 Velanawa · Dibuat oleh Xavier · MIT License · VLNW-XVR-20261214

//! Menghubungkan tool MCP ke [`crate::agent::tools::ToolRegistry`].
//!
//! Paritas dengan `src/mcp/tools.ts`: semua tool MCP memakai permission
//! `external` sehingga tetap melewati coordinator (schema → policy →
//! approval → timeout → output limit). Server `deny` tidak mengekspos tool.

use std::sync::Arc;

use serde_json::Value;

use crate::agent::tools::{ToolContext, ToolDefinition, ToolFuture, ToolRegistry};
use crate::agent::types::ToolPermission;
use crate::mcp::client::McpStdioClient;
use crate::mcp::http_client::McpHttpClient;
use crate::mcp::protocol::mcp_tool_name;
use crate::mcp::risk::assess_mcp_risk;
use crate::mcp::{
    McpDiscoveredTool, McpError, McpInitializeResult, McpServerConfig, McpToolCallOutcome,
    McpToolDiscovery,
};
use crate::provider::redact::{redact, truncate};
use crate::terminal::sanitize;

/// Client transport terpadu agar manager dan registry tidak terikat ke satu protokol.
pub enum McpTransportClient {
    Stdio(McpStdioClient),
    Http(McpHttpClient),
}

impl McpTransportClient {
    pub async fn connect(&self) -> Result<McpInitializeResult, McpError> {
        match self {
            Self::Stdio(client) => client.connect().await,
            Self::Http(client) => client.connect().await,
        }
    }

    pub async fn list_tools(&self) -> Result<McpToolDiscovery, McpError> {
        match self {
            Self::Stdio(client) => client.list_tools().await,
            Self::Http(client) => client.list_tools().await,
        }
    }

    pub async fn ping(&self) -> Result<(), McpError> {
        match self {
            Self::Stdio(client) => {
                if client.server_info().is_some() {
                    Ok(())
                } else {
                    Err(McpError::new("ERR_MCP_DISCONNECTED", "Server stdio terputus."))
                }
            }
            Self::Http(client) => client.ping().await,
        }
    }

    pub async fn call_tool(
        &self,
        name: &str,
        args: &serde_json::Map<String, Value>,
        timeout_ms: Option<u64>,
    ) -> Result<McpToolCallOutcome, McpError> {
        match self {
            Self::Stdio(client) => client.call_tool(name, args, timeout_ms).await,
            Self::Http(client) => client.call_tool(name, args, timeout_ms).await,
        }
    }

    pub async fn disconnect(&self) -> Result<(), McpError> {
        match self {
            Self::Stdio(client) => client.disconnect().await,
            Self::Http(client) => client.disconnect().await,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RegisteredMcpTool {
    pub tool_name: String,
    pub remote_name: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SkippedMcpTool {
    pub name: String,
    pub reason: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct McpToolRegistration {
    pub registered: Vec<RegisteredMcpTool>,
    pub skipped: Vec<SkippedMcpTool>,
}

fn clean_one_line(text: &str, max_length: usize) -> String {
    let collapsed = sanitize(text)
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    truncate(&collapsed, max_length)
}

/// Memilih nama tool registry yang unik dan aman (≤64 karakter).
pub fn build_mcp_tool_name(
    server_id: &str,
    tool_name: &str,
    existing: &[String],
) -> Result<String, McpError> {
    let taken = |candidate: &str| existing.iter().any(|name| name == candidate);

    let base = mcp_tool_name(server_id, tool_name, false);
    if !taken(&base) {
        return Ok(base);
    }

    let hashed = mcp_tool_name(server_id, tool_name, true);
    if !taken(&hashed) {
        return Ok(hashed);
    }

    for counter in 1..100 {
        let suffix = format!("_{counter}");
        let keep = 64usize.saturating_sub(suffix.chars().count());
        let prefix: String = hashed.chars().take(keep).collect();
        let candidate = format!("{prefix}{suffix}");
        if !taken(&candidate) {
            return Ok(candidate);
        }
    }

    Err(McpError::new(
        "ERR_TOOL_DUPLICATE",
        format!("Nama tool untuk \"{server_id}/{tool_name}\" tidak dapat dibuat unik."),
    ))
}

fn describe_mcp_tool(server: &McpServerConfig, tool: &McpDiscoveredTool) -> String {
    let base = match clean_one_line(&tool.description, 1_000) {
        description if description.is_empty() => "Tool MCP tanpa deskripsi.".to_string(),
        description => description,
    };
    let label = clean_one_line(&server.id, 64);
    let title = tool
        .title
        .as_deref()
        .map(|text| format!(" ({})", clean_one_line(text, 120)))
        .unwrap_or_default();
    format!(
        "[MCP {label}{title} · permission {}] {base} — Tool eksternal tidak tepercaya; setiap pemanggilan wajib disetujui pengguna dan tetap melewati policy Velanawa.",
        server.permission.as_str()
    )
}

/// Membuat definisi tool MCP; input sudah divalidasi coordinator sebelum execute.
pub fn create_mcp_tool_definition(
    server: &McpServerConfig,
    client: Arc<McpTransportClient>,
    tool: &McpDiscoveredTool,
    tool_name: &str,
) -> ToolDefinition {
    let risk = assess_mcp_risk(&tool.name, &serde_json::json!({}));
    let risk_tag = if risk.high_risk { " · RISIKO TINGGI" } else { "" };
    let description = format!("{}{risk_tag}", describe_mcp_tool(server, tool));
    let remote_name = tool.name.clone();
    let server_id = server.id.clone();
    let permission = server.permission;
    let timeout_ms = server.timeout_ms;

    ToolDefinition::new(
        tool_name.to_string(),
        description,
        tool.input_schema.clone(),
        ToolPermission::External,
        move |input: Value, _context: ToolContext| -> ToolFuture {
            let client = Arc::clone(&client);
            let remote_name = remote_name.clone();
            let server_id = server_id.clone();

            Box::pin(async move {
                if permission != crate::mcp::McpPermission::Ask {
                    return Err(format!(
                        "ERR_MCP_PERMISSION_DENIED: Server MCP \"{server_id}\" memiliki permission \"{}\"; eksekusi tool ditolak.",
                        permission.as_str()
                    ));
                }

                let arguments = match input {
                    Value::Object(map) => map,
                    other => {
                        return Err(format!(
                            "Argument tool MCP harus objek JSON, bukan {}.",
                            match other {
                                Value::Null => "null",
                                Value::Array(_) => "array",
                                Value::String(_) => "string",
                                Value::Number(_) => "number",
                                Value::Bool(_) => "boolean",
                                Value::Object(_) => "objek",
                            }
                        ))
                    }
                };

                let outcome = client
                    .call_tool(&remote_name, &arguments, Some(timeout_ms))
                    .await
                    .map_err(|error| format!("{}: {}", error.code, error.message))?;

                Ok(crate::agent::tools::ToolOutcome {
                    output: redact(&outcome.output, &[]),
                    is_error: outcome.is_error,
                })
            })
        },
    )
}

/// Mendaftarkan tool hasil discovery ke registry dengan nama ber-namespace.
///
/// Tool yang gagal didaftarkan dilaporkan di `skipped` dan tidak menggagalkan
/// tool lain.
pub fn register_mcp_tools(
    registry: &mut ToolRegistry,
    server: &McpServerConfig,
    client: Arc<McpTransportClient>,
    tools: &[McpDiscoveredTool],
) -> McpToolRegistration {
    let mut registration = McpToolRegistration::default();

    if server.permission != crate::mcp::McpPermission::Ask {
        registration.skipped = tools
            .iter()
            .map(|tool| SkippedMcpTool {
                name: tool.name.clone(),
                reason: format!(
                    "permission server \"{}\" tidak mengekspos tool ke agent",
                    server.permission.as_str()
                ),
            })
            .collect();
        return registration;
    }

    let mut used: Vec<String> = registry
        .list()
        .iter()
        .map(|tool| tool.name.clone())
        .collect();

    for tool in tools {
        match build_mcp_tool_name(&server.id, &tool.name, &used) {
            Ok(tool_name) => {
                let definition =
                    create_mcp_tool_definition(server, Arc::clone(&client), tool, &tool_name);
                match registry.register(definition) {
                    Ok(()) => {
                        used.push(tool_name.clone());
                        registration.registered.push(RegisteredMcpTool {
                            tool_name,
                            remote_name: tool.name.clone(),
                        });
                    }
                    Err(error) => registration.skipped.push(SkippedMcpTool {
                        name: tool.name.clone(),
                        reason: clean_one_line(&error.message, 300),
                    }),
                }
            }
            Err(error) => registration.skipped.push(SkippedMcpTool {
                name: tool.name.clone(),
                reason: error.message,
            }),
        }
    }

    registration
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mcp::{McpPermission, McpTransport};
    use serde_json::json;

    fn server(id: &str, permission: McpPermission) -> McpServerConfig {
        McpServerConfig {
            id: id.to_string(),
            name: id.to_string(),
            transport: McpTransport::Stdio,
            command: "node".into(),
            args: vec![],
            env: Default::default(),
            url: None,
            headers: Default::default(),
            allow_insecure_http: false,
            allow_private_network: false,
            permission,
            enabled: true,
            timeout_ms: 30_000,
        }
    }

    fn tool(name: &str) -> McpDiscoveredTool {
        McpDiscoveredTool {
            name: name.to_string(),
            title: None,
            description: "  cari   berkas  ".into(),
            input_schema: json!({ "type": "object" }),
        }
    }

    #[test]
    fn nama_bentrok_memakai_hash_lalu_counter() {
        let existing = vec!["mcp_srv_cari".to_string()];
        let unique = build_mcp_tool_name("srv", "cari", &existing).unwrap();
        assert_ne!(unique, "mcp_srv_cari");
        assert!(unique.chars().count() <= 64);

        let hashed = mcp_tool_name("srv", "cari", true);
        let taken = vec!["mcp_srv_cari".to_string(), hashed.clone()];
        let third = build_mcp_tool_name("srv", "cari", &taken).unwrap();
        assert_ne!(third, hashed);
        assert!(third.ends_with("_1"), "{third}");
    }

    #[test]
    fn permission_deny_tidak_mendaftarkan_tool() {
        let mut registry = ToolRegistry::new();
        let client = Arc::new(McpTransportClient::Stdio(McpStdioClient::new(
            server("srv", McpPermission::Deny),
            ".",
            Default::default(),
        )));
        let registration = register_mcp_tools(
            &mut registry,
            &server("srv", McpPermission::Deny),
            client,
            &[tool("cari")],
        );
        assert!(registration.registered.is_empty());
        assert_eq!(registration.skipped.len(), 1);
        assert!(registry.is_empty());
    }

    #[test]
    fn tool_ask_terdaftar_sebagai_external() {
        let mut registry = ToolRegistry::new();
        let server = server("srv", McpPermission::Ask);
        let client = Arc::new(McpTransportClient::Stdio(McpStdioClient::new(
            server.clone(),
            ".",
            Default::default(),
        )));
        let registration = register_mcp_tools(&mut registry, &server, client, &[tool("cari")]);
        assert_eq!(
            registration.registered,
            vec![RegisteredMcpTool {
                tool_name: "mcp_srv_cari".into(),
                remote_name: "cari".into(),
            }]
        );

        let registered = registry.find("mcp_srv_cari").unwrap();
        assert_eq!(registered.permission, ToolPermission::External);
        assert!(registered.description.contains("cari berkas"));
        assert!(registered.description.contains("permission ask"));
        assert!(registered.description.contains("wajib disetujui"));
    }
}
