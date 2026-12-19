// © 2026 Velanawa · Dibuat oleh Xavier · MIT License · VLNW-XVR-20261214

//! Manajemen koneksi server MCP untuk satu sesi.
//!
//! Paritas dengan `src/mcp/manager.ts`: hanya server `enabled` DAN
//! `permission: ask` yang dihubungkan, sehingga tidak ada koneksi diam-diam.
//! Semua tool dicabut kembali saat [`McpManager::disconnect_all`].

use std::collections::HashMap;
use std::sync::Arc;

use crate::agent::tools::ToolRegistry;
use crate::mcp::client::McpStdioClient;
use crate::mcp::http_client::McpHttpClient;
use crate::mcp::tools::{register_mcp_tools, McpTransportClient, RegisteredMcpTool};
use crate::mcp::{
    McpDiscoveredTool, McpError, McpPermission, McpRejectedTool, McpServerConfig, McpServerInfo,
    McpToolDiscovery, McpTransport,
};
use crate::provider::redact::truncate;
use crate::terminal::sanitize;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct McpNotice {
    pub level: NoticeLevel,
    pub message: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NoticeLevel {
    Info,
    Warning,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct McpConnectedTool {
    pub name: String,
    pub remote_name: String,
    pub description: String,
}

/// Ringkasan koneksi untuk ditampilkan ke pengguna.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct McpConnectionSummary {
    pub id: String,
    pub name: String,
    pub transport: McpTransport,
    pub source: String,
    pub permission: McpPermission,
    pub server_info: McpServerInfo,
    pub protocol_version: String,
    pub tools: Vec<McpConnectedTool>,
    pub rejected_tools: Vec<McpRejectedTool>,
}

/// Deskripsi sumber/transport yang aman ditampilkan (tanpa nilai env/header).
pub fn describe_mcp_source(server: &McpServerConfig) -> String {
    match server.transport {
        McpTransport::Stdio => {
            let mut parts = vec![server.command.clone()];
            parts.extend(server.args.iter().cloned());
            truncate(&sanitize(&parts.join(" ")), 240)
        }
        McpTransport::Sse | McpTransport::StreamableHttp => {
            let url = server.url.as_deref().unwrap_or("-");
            truncate(&sanitize(url), 240)
        }
    }
}

struct ConnectionEntry {
    server: McpServerConfig,
    client: Arc<McpTransportClient>,
    summary: McpConnectionSummary,
    tool_names: Vec<String>,
}

/// Membuat transport client yang sesuai (`stdio`, `sse`, atau `streamable-http`).
pub fn build_transport_client(
    server: &McpServerConfig,
    workspace: &std::path::Path,
    env: &HashMap<String, String>,
) -> Result<McpTransportClient, McpError> {
    match server.transport {
        McpTransport::Stdio => Ok(McpTransportClient::Stdio(McpStdioClient::new(
            server.clone(),
            workspace.to_path_buf(),
            env.clone(),
        ))),
        McpTransport::Sse | McpTransport::StreamableHttp => {
            let http = McpHttpClient::new(server.clone(), env.clone())?;
            Ok(McpTransportClient::Http(http))
        }
    }
}

/// Mengelola koneksi server MCP untuk satu sesi.
pub struct McpManager {
    workspace: std::path::PathBuf,
    env: HashMap<String, String>,
    entries: Vec<ConnectionEntry>,
}

impl McpManager {
    pub fn new(workspace: impl Into<std::path::PathBuf>, env: HashMap<String, String>) -> Self {
        Self {
            workspace: workspace.into(),
            env,
            entries: Vec::new(),
        }
    }

    pub fn connections(&self) -> Vec<McpConnectionSummary> {
        self.entries
            .iter()
            .map(|entry| entry.summary.clone())
            .collect()
    }

    pub fn has_tools(&self) -> bool {
        self.entries
            .iter()
            .any(|entry| !entry.tool_names.is_empty())
    }

    /// Menghubungkan semua server yang di-opt-in (`enabled`) dan diizinkan (`ask`).
    pub async fn connect_enabled(
        &mut self,
        registry: &mut ToolRegistry,
        servers: &[McpServerConfig],
        on_notice: &mut dyn FnMut(McpNotice),
    ) {
        for server in servers {
            if !server.enabled {
                continue;
            }
            if server.permission == McpPermission::Deny {
                on_notice(McpNotice {
                    level: NoticeLevel::Warning,
                    message: format!(
                        "Server MCP \"{}\" berstatus enabled tetapi permission deny; server tidak dihubungkan dan tool tidak diekspos.",
                        sanitize(&server.id)
                    ),
                });
                continue;
            }

            self.connect_server(registry, server, on_notice).await;
        }
    }

    /// Menghubungkan satu server secara eksplisit dan mendaftarkan tool-nya.
    pub async fn connect_server(
        &mut self,
        registry: &mut ToolRegistry,
        server: &McpServerConfig,
        on_notice: &mut dyn FnMut(McpNotice),
    ) -> Option<McpConnectionSummary> {
        if server.permission != McpPermission::Ask {
            on_notice(McpNotice {
                level: NoticeLevel::Warning,
                message: format!(
                    "Server MCP \"{}\" memiliki permission \"{}\"; server tidak dihubungkan.",
                    sanitize(&server.id),
                    server.permission.as_str()
                ),
            });
            return None;
        }

        if self
            .entries
            .iter()
            .any(|entry| entry.server.id == server.id)
        {
            on_notice(McpNotice {
                level: NoticeLevel::Warning,
                message: format!("Server MCP \"{}\" sudah terhubung.", sanitize(&server.id)),
            });
            return None;
        }

        let client = match build_transport_client(server, &self.workspace, &self.env) {
            Ok(client) => Arc::new(client),
            Err(error) => {
                on_notice(McpNotice {
                    level: NoticeLevel::Warning,
                    message: format!(
                        "Server MCP \"{}\" gagal diinisialisasi: {}: {}",
                        sanitize(&server.id),
                        error.code,
                        sanitize(&error.message)
                    ),
                });
                return None;
            }
        };

        let outcome = self
            .connect_with_client(registry, server, Arc::clone(&client))
            .await;

        match outcome {
            Ok((init_info, discovery, registration)) => {
                let descriptions: HashMap<&str, &McpDiscoveredTool> = discovery
                    .tools
                    .iter()
                    .map(|tool| (tool.name.as_str(), tool))
                    .collect();

                let mut rejected = discovery.rejected.clone();
                rejected.extend(registration.skipped.iter().map(|tool| McpRejectedTool {
                    name: tool.name.clone(),
                    reason: tool.reason.clone(),
                }));

                let summary = McpConnectionSummary {
                    id: server.id.clone(),
                    name: server.name.clone(),
                    transport: server.transport,
                    source: describe_mcp_source(server),
                    permission: server.permission,
                    server_info: init_info.server_info.clone(),
                    protocol_version: init_info.protocol_version.clone(),
                    tools: registration
                        .registered
                        .iter()
                        .map(|item| McpConnectedTool {
                            name: item.tool_name.clone(),
                            remote_name: item.remote_name.clone(),
                            description: descriptions
                                .get(item.remote_name.as_str())
                                .map(|tool| tool.description.clone())
                                .unwrap_or_default(),
                        })
                        .collect(),
                    rejected_tools: rejected,
                };

                let tool_names: Vec<String> = registration
                    .registered
                    .iter()
                    .map(|item: &RegisteredMcpTool| item.tool_name.clone())
                    .collect();

                on_notice(McpNotice {
                    level: NoticeLevel::Info,
                    message: format!(
                        "MCP \"{}\" terhubung · {} · sumber: {} · {} tool · permission {}",
                        sanitize(&server.id),
                        server.transport.as_str(),
                        describe_mcp_source(server),
                        registration.registered.len(),
                        server.permission.as_str()
                    ),
                });

                if !summary.rejected_tools.is_empty() {
                    let detail = summary
                        .rejected_tools
                        .iter()
                        .map(|tool| format!("{}: {}", sanitize(&tool.name), sanitize(&tool.reason)))
                        .collect::<Vec<_>>()
                        .join("; ");
                    on_notice(McpNotice {
                        level: NoticeLevel::Warning,
                        message: format!(
                            "MCP \"{}\": {} tool ditolak ({detail})",
                            sanitize(&server.id),
                            summary.rejected_tools.len()
                        ),
                    });
                }

                self.entries.push(ConnectionEntry {
                    server: server.clone(),
                    client,
                    summary: summary.clone(),
                    tool_names,
                });

                Some(summary)
            }
            Err(error) => {
                let _ = client.disconnect().await;
                on_notice(McpNotice {
                    level: NoticeLevel::Warning,
                    message: format!(
                        "Server MCP \"{}\" gagal dihubungkan: {}",
                        sanitize(&server.id),
                        sanitize(&truncate(
                            &format!("{}: {}", error.code, error.message),
                            400
                        ))
                    ),
                });
                None
            }
        }
    }

    async fn connect_with_client(
        &mut self,
        registry: &mut ToolRegistry,
        server: &McpServerConfig,
        client: Arc<McpTransportClient>,
    ) -> Result<
        (
            crate::mcp::McpInitializeResult,
            McpToolDiscovery,
            crate::mcp::tools::McpToolRegistration,
        ),
        McpError,
    > {
        let init = client.connect().await?;
        let discovery = client.list_tools().await?;
        let registration =
            register_mcp_tools(registry, server, Arc::clone(&client), &discovery.tools);
        Ok((init, discovery, registration))
    }

    /// Health-check semua server aktif; server yang terputus dicoba reconnect otomatis.
    pub async fn health_check_and_reconnect(
        &mut self,
        registry: &mut ToolRegistry,
        max_attempts: u32,
        base_delay_ms: u64,
        on_notice: &mut dyn FnMut(McpNotice),
    ) -> Vec<(String, bool)> {
        let mut results = Vec::new();
        let mut dropped = Vec::new();

        for entry in &self.entries {
            match entry.client.ping().await {
                Ok(()) => results.push((entry.server.id.clone(), true)),
                Err(_) => dropped.push(entry.server.clone()),
            }
        }

        for server in dropped {
            // Cabut koneksi lama dan tool-nya dulu.
            if let Some(pos) = self.entries.iter().position(|e| e.server.id == server.id) {
                let old = self.entries.remove(pos);
                for name in &old.tool_names {
                    registry.unregister(name);
                }
                let _ = old.client.disconnect().await;
            }

            let mut reconnected = false;
            for attempt in 1..=max_attempts.max(1) {
                let wait = base_delay_ms.saturating_mul(1u64 << (attempt - 1).min(5));
                tokio::time::sleep(std::time::Duration::from_millis(wait)).await;
                if self.connect_server(registry, &server, on_notice).await.is_some() {
                    reconnected = true;
                    break;
                }
            }
            results.push((server.id.clone(), reconnected));
        }

        results
    }

    /// Memutus semua koneksi dan mencabut tool MCP dari registry.
    pub async fn disconnect_all(&mut self, registry: &mut ToolRegistry) {
        let entries = std::mem::take(&mut self.entries);

        for entry in &entries {
            for name in &entry.tool_names {
                registry.unregister(name);
            }
        }

        for entry in entries {
            let _ = entry.client.disconnect().await;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn server(id: &str, permission: McpPermission, enabled: bool) -> McpServerConfig {
        McpServerConfig {
            id: id.to_string(),
            name: format!("Nama {id}"),
            transport: McpTransport::Stdio,
            command: "node".into(),
            args: vec!["server.js".into()],
            env: Default::default(),
            url: None,
            headers: Default::default(),
            allow_insecure_http: false,
            allow_private_network: false,
            permission,
            enabled,
            timeout_ms: 30_000,
        }
    }

    #[test]
    fn sumber_tidak_memuat_env() {
        let mut config = server("srv", McpPermission::Ask, true);
        config.env.insert("TOKEN".into(), "env:RAHASIA".into());
        let source = describe_mcp_source(&config);
        assert_eq!(source, "node server.js");
        assert!(!source.contains("RAHASIA"));
    }

    #[tokio::test]
    async fn server_deny_tidak_pernah_dihubungkan() {
        let mut registry = ToolRegistry::new();
        let mut manager = McpManager::new(".", HashMap::new());
        let mut notices = Vec::new();

        manager
            .connect_enabled(
                &mut registry,
                &[server("srv", McpPermission::Deny, true)],
                &mut |notice| notices.push(notice),
            )
            .await;

        assert!(manager.connections().is_empty());
        assert_eq!(notices.len(), 1);
        assert!(notices[0].message.contains("permission deny"));
        assert!(registry.is_empty());
    }

    #[tokio::test]
    async fn server_disabled_dilewati_tanpa_notice() {
        let mut registry = ToolRegistry::new();
        let mut manager = McpManager::new(".", HashMap::new());
        let mut notices = Vec::new();

        manager
            .connect_enabled(
                &mut registry,
                &[server("srv", McpPermission::Ask, false)],
                &mut |notice| notices.push(notice),
            )
            .await;

        assert!(notices.is_empty());
        assert!(manager.connections().is_empty());
    }

    #[tokio::test]
    async fn command_tidak_ada_dilaporkan_sebagai_warning() {
        let mut registry = ToolRegistry::new();
        let mut manager = McpManager::new(".", HashMap::new());
        let mut notices = Vec::new();

        let mut config = server("srv", McpPermission::Ask, true);
        config.command = "perintah-tidak-ada-vlnw".into();
        config.args.clear();

        let summary = manager
            .connect_server(&mut registry, &config, &mut |notice| notices.push(notice))
            .await;

        assert!(summary.is_none());
        assert_eq!(notices.len(), 1);
        assert!(
            notices[0].message.contains("gagal dihubungkan"),
            "{}",
            notices[0].message
        );
        assert!(registry.is_empty());
    }
}
