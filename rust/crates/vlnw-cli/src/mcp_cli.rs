// © 2026 Velanawa · Dibuat oleh Xavier · MIT License · VLNW-XVR-20261214

//! `velanawa mcp add|list|inspect|test|remove|enable|disable`.
//!
//! Paritas dengan `src/cli/commands/mcp.ts`: teks, kunci JSON, dan kode exit
//! sama. Server MCP disimpan di `<configDir>/mcp.json`.

use std::collections::HashMap;
use std::path::Path;

use serde_json::json;

use crate::errors::VelanawaError;
use crate::mcp::manager::{build_transport_client, describe_mcp_source};
use crate::mcp::protocol::mcp_tool_name;
use crate::mcp::schema::parse_server;
use crate::mcp::store::McpConfigStore;
use crate::mcp::{
    McpConfig, McpInitializeResult, McpPermission, McpServerConfig, McpToolDiscovery, McpTransport,
    MCP_CONFIG_SCHEMA_VERSION, MCP_PROTOCOL_VERSION,
};
use crate::output;
use crate::terminal::sanitize;
use crate::theme::Theme;

fn one_line(text: &str, max: usize) -> String {
    let single = sanitize(text)
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    if single.chars().count() <= max {
        return single;
    }
    let mut cut: String = single.chars().take(max.saturating_sub(1)).collect();
    cut.push('…');
    cut
}

fn store(config_dir: &Path) -> McpConfigStore {
    McpConfigStore::new(config_dir)
}

fn find_server(config: &McpConfig, id: &str) -> Result<McpServerConfig, VelanawaError> {
    config
        .servers
        .iter()
        .find(|entry| entry.id == id)
        .cloned()
        .ok_or_else(|| {
            VelanawaError::new(
                "ERR_MCP_SERVER_NOT_FOUND",
                format!("Server MCP tidak ditemukan: {}", sanitize(id)),
            )
        })
}

fn parse_env_pair(raw: &str) -> Result<(String, String), VelanawaError> {
    match raw.find('=') {
        Some(separator) if separator > 0 => Ok((
            raw[..separator].trim().to_string(),
            raw[separator + 1..].trim().to_string(),
        )),
        _ => Err(VelanawaError::new(
            "ERR_MCP_ENV_FLAG_INVALID",
            format!("--env harus berformat NAMA=env:VARIABEL: {}", sanitize(raw)),
        )),
    }
}

fn parse_timeout(raw: Option<&str>) -> Result<u64, VelanawaError> {
    let Some(raw) = raw else { return Ok(30_000) };
    let trimmed = raw.trim();
    if trimmed.is_empty() || !trimmed.bytes().all(|byte| byte.is_ascii_digit()) {
        return Err(VelanawaError::new(
            "ERR_MCP_TIMEOUT_INVALID",
            format!("Timeout tidak valid: {}", sanitize(raw)),
        ));
    }
    trimmed.parse::<u64>().map_err(|_| {
        VelanawaError::new(
            "ERR_MCP_TIMEOUT_INVALID",
            format!("Timeout tidak valid: {}", sanitize(raw)),
        )
    })
}

fn permission_note(permission: McpPermission) -> &'static str {
    match permission {
        McpPermission::Deny => {
            "permission deny: server tidak dihubungkan dan tool tidak diekspos ke agent"
        }
        McpPermission::Ask => "permission ask: setiap pemanggilan tool wajib disetujui pengguna",
    }
}

struct Probe {
    init: McpInitializeResult,
    discovery: McpToolDiscovery,
    duration_ms: u64,
}

async fn probe_server(
    cwd: &Path,
    server: &McpServerConfig,
    env: HashMap<String, String>,
) -> Result<Probe, VelanawaError> {
    let client = build_transport_client(server, cwd, &env).map_err(|error| error.into_velanawa())?;
    let started = std::time::Instant::now();

    let result = async {
        let init = client.connect().await?;
        let discovery = client.list_tools().await?;
        Ok::<_, crate::mcp::McpError>((init, discovery))
    }
    .await;

    let _ = client.disconnect().await;

    let (init, discovery) = result.map_err(|error| error.into_velanawa())?;
    Ok(Probe {
        init,
        discovery,
        duration_ms: started.elapsed().as_millis() as u64,
    })
}

/// Opsi `mcp add` (mendukung stdio, sse, dan streamable-http).
#[derive(Debug, Default)]
pub struct AddOptions {
    pub transport: Option<String>,
    pub command: Option<String>,
    pub url: Option<String>,
    pub args: Vec<String>,
    pub env: Vec<String>,
    pub headers: Vec<String>,
    pub allow_insecure_http: bool,
    pub allow_private_network: bool,
    pub name: Option<String>,
    pub permission: Option<String>,
    pub timeout: Option<String>,
    pub enable: bool,
}

/// `velanawa mcp add <id> [--transport stdio|sse|streamable-http] ...`
pub async fn run_add(
    theme: &Theme,
    config_dir: &Path,
    id: &str,
    options: AddOptions,
    json_output: bool,
) -> Result<i32, VelanawaError> {
    let mut env: std::collections::BTreeMap<String, String> = Default::default();
    for pair in &options.env {
        let (key, value) = parse_env_pair(pair)?;
        if env.contains_key(&key) {
            return Err(VelanawaError::new(
                "ERR_MCP_ENV_FLAG_DUPLICATE",
                format!("Variabel env duplikat: {}", sanitize(&key)),
            ));
        }
        env.insert(key, value);
    }

    let mut headers: std::collections::BTreeMap<String, String> = Default::default();
    for pair in &options.headers {
        let (key, value) = parse_env_pair(pair)?;
        headers.insert(key, value);
    }

    let transport_str = options
        .transport
        .as_deref()
        .map(|s| s.trim().to_ascii_lowercase())
        .unwrap_or_else(|| {
            if options.url.is_some() && options.command.is_none() {
                "streamable-http".to_string()
            } else {
                "stdio".to_string()
            }
        });
    let transport = McpTransport::parse(&transport_str).ok_or_else(|| {
        VelanawaError::new(
            "ERR_MCP_TRANSPORT_INVALID",
            format!("Transport tidak didukung: {transport_str} (gunakan stdio, sse, atau streamable-http)"),
        )
    })?;

    let mut raw = serde_json::Map::new();
    raw.insert("id".into(), json!(id));
    raw.insert(
        "name".into(),
        json!(options.name.clone().unwrap_or_else(|| id.to_string())),
    );
    raw.insert("transport".into(), json!(transport.as_str()));
    if let Some(cmd) = &options.command {
        raw.insert("command".into(), json!(cmd));
    }
    raw.insert("args".into(), json!(options.args));
    raw.insert("env".into(), json!(env));
    if let Some(url) = &options.url {
        raw.insert("url".into(), json!(url));
    }
    if !headers.is_empty() {
        raw.insert("headers".into(), json!(headers));
    }
    if options.allow_insecure_http {
        raw.insert("allowInsecureHttp".into(), json!(true));
    }
    if options.allow_private_network {
        raw.insert("allowPrivateNetwork".into(), json!(true));
    }
    raw.insert(
        "permission".into(),
        json!(options.permission.clone().unwrap_or_else(|| "ask".into())),
    );
    raw.insert("enabled".into(), json!(options.enable));
    raw.insert(
        "timeoutMs".into(),
        json!(parse_timeout(options.timeout.as_deref())?),
    );

    let server = parse_server(&serde_json::Value::Object(raw))
        .map_err(|error| VelanawaError::new(error.code, error.message))?;

    let config_store = store(config_dir);
    let config = config_store
        .load()
        .map_err(|error| VelanawaError::new(error.code, error.message))?;
    if config.servers.iter().any(|entry| entry.id == server.id) {
        return Err(VelanawaError::new(
            "ERR_MCP_SERVER_DUPLICATE",
            format!(
                "Server MCP dengan id \"{}\" sudah ada.",
                sanitize(&server.id)
            ),
        ));
    }

    let mut servers = config.servers.clone();
    servers.push(server.clone());
    config_store
        .save(&McpConfig {
            schema_version: MCP_CONFIG_SCHEMA_VERSION,
            servers,
        })
        .map_err(|error| VelanawaError::new(error.code, error.message))?;

    let note = if server.enabled {
        format!(
            "Server akan dicoba dihubungkan saat sesi interaktif berikutnya (ditampilkan saat startup): velanawa akan memakai permission {}.",
            server.permission.as_str()
        )
    } else {
        format!(
            "Server TIDAK dihubungkan otomatis. Jalankan \"velanawa mcp enable {}\" untuk mengaktifkan di sesi interaktif.",
            server.id
        )
    };

    if json_output {
        let added = serde_json::to_value(&server).unwrap_or_default();
        output::json(&json!({
            "added": added,
            "file": config_store.file_path.to_string_lossy(),
            "note": note,
        }));
        return Ok(0);
    }

    output::line(&theme.bold(&format!("Server MCP ditambahkan: {}", sanitize(&server.id))));
    output::line(&format!(
        "  {} {}",
        theme.dim("nama      "),
        sanitize(&server.name)
    ));
    output::line(&format!(
        "  {} {}",
        theme.dim("transport "),
        server.transport.as_str()
    ));
    output::line(&format!(
        "  {} {}",
        theme.dim("sumber    "),
        describe_mcp_source(&server)
    ));
    output::line(&format!(
        "  {} {} — {}",
        theme.dim("permission"),
        server.permission.as_str(),
        permission_note(server.permission)
    ));
    output::line(&format!(
        "  {} {} ms",
        theme.dim("timeout   "),
        server.timeout_ms
    ));
    output::line(&format!(
        "  {} {}",
        theme.dim("enabled   "),
        if server.enabled { "ya" } else { "tidak" }
    ));
    output::line(&format!(
        "  {} {}",
        theme.dim("file      "),
        sanitize(&config_store.file_path.to_string_lossy())
    ));
    output::line("");
    output::line(&note);
    Ok(0)
}

/// `velanawa mcp list`: daftar server tanpa menghubungkannya.
pub fn run_list(theme: &Theme, config_dir: &Path, json_output: bool) -> Result<i32, VelanawaError> {
    let config_store = store(config_dir);
    let config = config_store
        .load()
        .map_err(|error| VelanawaError::new(error.code, error.message))?;

    if json_output {
        let servers = serde_json::to_value(&config.servers).unwrap_or_default();
        output::json(&json!({
            "file": config_store.file_path.to_string_lossy(),
            "protocolVersion": MCP_PROTOCOL_VERSION,
            "servers": servers,
        }));
        return Ok(0);
    }

    output::line(&theme.bold("Server MCP"));
    output::line(&theme.dim(&format!(
        "file: {} · protokol: {MCP_PROTOCOL_VERSION} · transport: stdio, sse, streamable-http",
        sanitize(&config_store.file_path.to_string_lossy())
    )));
    output::line("");

    if config.servers.is_empty() {
        output::line(
            "Belum ada server MCP. Tambahkan dengan \"velanawa mcp add <id> --command <cmd>\".",
        );
        return Ok(0);
    }

    for server in &config.servers {
        output::line(&format!(
            "{} · {}",
            theme.bold(&sanitize(&server.id)),
            sanitize(&server.name)
        ));
        output::line(&format!(
            "  {} {} · permission: {} · enabled: {} · timeout: {} ms",
            theme.dim("transport "),
            server.transport.as_str(),
            server.permission.as_str(),
            if server.enabled { "ya" } else { "tidak" },
            server.timeout_ms
        ));
        output::line(&format!(
            "  {} {}",
            theme.dim("sumber    "),
            describe_mcp_source(server)
        ));
        let env_keys = if server.env.is_empty() {
            "-".to_string()
        } else {
            server
                .env
                .keys()
                .map(|key| sanitize(key))
                .collect::<Vec<_>>()
                .join(", ")
        };
        output::line(&format!(
            "  {} {} {}",
            theme.dim("env       "),
            env_keys,
            theme.dim("(referensi env saja)")
        ));
    }

    output::line("");
    output::line(&theme.dim(
        "Daftar ini tidak menghubungkan server. Gunakan \"velanawa mcp inspect <id>\" untuk discovery tool.",
    ));
    Ok(0)
}

/// `velanawa mcp remove <id>`: menghapus konfigurasi server.
pub fn run_remove(
    theme: &Theme,
    config_dir: &Path,
    id: &str,
    json_output: bool,
) -> Result<i32, VelanawaError> {
    let config_store = store(config_dir);
    let config = config_store
        .load()
        .map_err(|error| VelanawaError::new(error.code, error.message))?;
    find_server(&config, id)?;

    let servers: Vec<McpServerConfig> = config
        .servers
        .iter()
        .filter(|entry| entry.id != id)
        .cloned()
        .collect();
    config_store
        .save(&McpConfig {
            schema_version: MCP_CONFIG_SCHEMA_VERSION,
            servers,
        })
        .map_err(|error| VelanawaError::new(error.code, error.message))?;

    if json_output {
        output::json(&json!({
            "removed": id,
            "file": config_store.file_path.to_string_lossy(),
        }));
        return Ok(0);
    }

    output::line(&format!(
        "Server MCP dihapus dari konfigurasi: {}",
        sanitize(id)
    ));
    let _ = theme;
    Ok(0)
}

/// `velanawa mcp enable|disable <id>`: opt-in eksplisit untuk sesi interaktif.
pub fn run_set_enabled(
    theme: &Theme,
    config_dir: &Path,
    id: &str,
    enabled: bool,
    json_output: bool,
) -> Result<i32, VelanawaError> {
    let config_store = store(config_dir);
    let config = config_store
        .load()
        .map_err(|error| VelanawaError::new(error.code, error.message))?;
    let existing = find_server(&config, id)?;
    let updated = McpServerConfig {
        enabled,
        ..existing
    };

    let servers: Vec<McpServerConfig> = config
        .servers
        .iter()
        .map(|entry| {
            if entry.id == id {
                updated.clone()
            } else {
                entry.clone()
            }
        })
        .collect();
    config_store
        .save(&McpConfig {
            schema_version: MCP_CONFIG_SCHEMA_VERSION,
            servers,
        })
        .map_err(|error| VelanawaError::new(error.code, error.message))?;

    let note = if enabled {
        if updated.permission == McpPermission::Deny {
            "Catatan: permission server adalah deny sehingga server tetap tidak dihubungkan/diekspos."
        } else {
            "Server akan dicoba dihubungkan saat sesi interaktif berikutnya dan ditampilkan saat startup."
        }
    } else {
        "Server tidak akan dihubungkan pada sesi interaktif berikutnya."
    };

    if json_output {
        let value = serde_json::to_value(&updated).unwrap_or_default();
        output::json(&json!({ "updated": value, "note": note }));
        return Ok(0);
    }

    output::line(&format!(
        "Server MCP {} {}.",
        sanitize(id),
        if enabled {
            "diaktifkan"
        } else {
            "dinonaktifkan"
        }
    ));
    output::line(note);
    let _ = theme;
    Ok(0)
}

/// `velanawa mcp inspect <id>`: hubungkan eksplisit, tampilkan detail + tools.
pub async fn run_inspect(
    theme: &Theme,
    config_dir: &Path,
    cwd: &Path,
    id: &str,
    env: HashMap<String, String>,
    json_output: bool,
) -> Result<i32, VelanawaError> {
    let config_store = store(config_dir);
    let config = config_store
        .load()
        .map_err(|error| VelanawaError::new(error.code, error.message))?;
    let server = find_server(&config, id)?;
    let probe = probe_server(cwd, &server, env).await?;

    let tools: Vec<serde_json::Value> = probe
        .discovery
        .tools
        .iter()
        .map(|tool| {
            json!({
                "name": mcp_tool_name(&server.id, &tool.name, false),
                "remoteName": tool.name,
                "title": tool.title,
                "description": tool.description,
                "permission": server.permission.as_str(),
                "exposed": server.permission == McpPermission::Ask,
                "inputSchema": tool.input_schema,
            })
        })
        .collect();

    if json_output {
        output::json(&json!({
            "server": serde_json::to_value(&server).unwrap_or_default(),
            "file": config_store.file_path.to_string_lossy(),
            "protocolVersion": probe.init.protocol_version,
            "serverInfo": probe.init.server_info,
            "durationMs": probe.duration_ms,
            "tools": tools,
            "rejectedTools": probe.discovery.rejected,
        }));
        return Ok(0);
    }

    output::line(&theme.bold(&format!("Server MCP: {}", sanitize(&server.id))));
    output::line(&format!(
        "  {} {}",
        theme.dim("nama      "),
        sanitize(&server.name)
    ));
    output::line(&format!(
        "  {} {}",
        theme.dim("transport "),
        server.transport.as_str()
    ));
    output::line(&format!(
        "  {} {}",
        theme.dim("sumber    "),
        describe_mcp_source(&server)
    ));
    output::line(&format!(
        "  {} {} — {}",
        theme.dim("permission"),
        server.permission.as_str(),
        permission_note(server.permission)
    ));
    output::line(&format!(
        "  {} {}",
        theme.dim("enabled   "),
        if server.enabled { "ya" } else { "tidak" }
    ));
    let title = probe
        .init
        .server_info
        .title
        .as_deref()
        .map(|text| format!(" ({})", sanitize(text)))
        .unwrap_or_default();
    output::line(&format!(
        "  {} {} · server: {} {}{}",
        theme.dim("protokol  "),
        sanitize(&probe.init.protocol_version),
        sanitize(&probe.init.server_info.name),
        sanitize(&probe.init.server_info.version),
        title
    ));
    output::line("");
    output::line(&format!(
        "{} {}",
        theme.bold(&format!("Tools ({})", tools.len())),
        theme.dim(if server.permission == McpPermission::Ask {
            "— akan diekspos dengan approval per panggilan"
        } else {
            "— tidak diekspos ke agent (permission deny)"
        })
    ));

    for tool in &probe.discovery.tools {
        output::line(&format!(
            "  - {} {}",
            sanitize(&mcp_tool_name(&server.id, &tool.name, false)),
            theme.dim(&format!("(remote: {})", sanitize(&tool.name)))
        ));
        let description = if tool.description.is_empty() {
            "tanpa deskripsi"
        } else {
            &tool.description
        };
        output::line(&format!("    {}", one_line(description, 120)));
    }

    for rejected in &probe.discovery.rejected {
        output::error_line(&theme.paint(
            crate::theme::Color::Warning,
            &format!(
                "Tool ditolak {}: {}",
                sanitize(&rejected.name),
                sanitize(&rejected.reason)
            ),
        ));
    }

    if tools.is_empty() {
        output::line(&theme.dim("  (tidak ada tool valid)"));
    }

    output::line("");
    output::line(
        &theme.dim("Koneksi inspect ditutup kembali; tidak ada tool yang didaftarkan ke agent."),
    );
    Ok(0)
}

/// `velanawa mcp test <id>`: uji initialize + tools/list lalu disconnect.
pub async fn run_test(
    theme: &Theme,
    config_dir: &Path,
    cwd: &Path,
    id: &str,
    env: HashMap<String, String>,
    json_output: bool,
) -> Result<i32, VelanawaError> {
    let config_store = store(config_dir);
    let config = config_store
        .load()
        .map_err(|error| VelanawaError::new(error.code, error.message))?;
    let server = find_server(&config, id)?;
    let probe = probe_server(cwd, &server, env).await?;

    let tools: Vec<serde_json::Value> = probe
        .discovery
        .tools
        .iter()
        .map(|tool| {
            json!({
                "name": mcp_tool_name(&server.id, &tool.name, false),
                "remoteName": tool.name,
                "description": tool.description,
            })
        })
        .collect();

    let payload = json!({
        "ok": true,
        "id": server.id,
        "name": server.name,
        "transport": server.transport.as_str(),
        "source": describe_mcp_source(&server),
        "permission": server.permission.as_str(),
        "protocolVersion": probe.init.protocol_version,
        "serverInfo": probe.init.server_info,
        "toolCount": probe.discovery.tools.len(),
        "rejectedToolCount": probe.discovery.rejected.len(),
        "tools": tools,
        "rejectedTools": probe.discovery.rejected,
        "durationMs": probe.duration_ms,
    });

    if json_output {
        output::json(&payload);
        return Ok(0);
    }

    output::line(&format!(
        "{} server MCP \"{}\" · {} · {} {} · protokol {} · {} tool · {} ditolak · {} ms · permission {}",
        theme.paint(crate::theme::Color::Primary, "OK"),
        sanitize(&server.id),
        server.transport.as_str(),
        sanitize(&probe.init.server_info.name),
        sanitize(&probe.init.server_info.version),
        sanitize(&probe.init.protocol_version),
        probe.discovery.tools.len(),
        probe.discovery.rejected.len(),
        probe.duration_ms,
        server.permission.as_str()
    ));
    output::line(
        &theme.dim("Koneksi uji ditutup kembali; tidak ada server yang terhubung diam-diam."),
    );
    Ok(0)
}

/// `velanawa mcp sync`: health-check dan auto-discovery tool untuk semua server aktif.
pub async fn run_sync(
    theme: &Theme,
    config_dir: &Path,
    cwd: &Path,
    env: HashMap<String, String>,
    json_output: bool,
) -> Result<i32, VelanawaError> {
    let config_store = store(config_dir);
    let config = config_store
        .load()
        .map_err(|error| VelanawaError::new(error.code, error.message))?;

    let active: Vec<&McpServerConfig> = config
        .servers
        .iter()
        .filter(|srv| srv.enabled && srv.permission == McpPermission::Ask)
        .collect();

    if active.is_empty() {
        if json_output {
            output::json(&json!({ "synced": [], "okCount": 0, "failCount": 0 }));
        } else {
            output::line(&theme.dim(
                "Tidak ada server MCP aktif (enabled + permission ask) untuk disinkronkan.",
            ));
        }
        return Ok(0);
    }

    let mut results = Vec::new();
    let mut ok_count = 0usize;
    let mut fail_count = 0usize;

    for server in active {
        match probe_server(cwd, server, env.clone()).await {
            Ok(probe) => {
                ok_count += 1;
                results.push(json!({
                    "id": server.id,
                    "transport": server.transport.as_str(),
                    "ok": true,
                    "protocolVersion": probe.init.protocol_version,
                    "toolCount": probe.discovery.tools.len(),
                    "durationMs": probe.duration_ms,
                }));
                if !json_output {
                    output::line(&format!(
                        "  {} {} ({}) · {} tool · {} ms",
                        theme.paint(crate::theme::Color::Success, "OK  "),
                        sanitize(&server.id),
                        server.transport.as_str(),
                        probe.discovery.tools.len(),
                        probe.duration_ms
                    ));
                }
            }
            Err(error) => {
                fail_count += 1;
                results.push(json!({
                    "id": server.id,
                    "transport": server.transport.as_str(),
                    "ok": false,
                    "error": error.message,
                }));
                if !json_output {
                    output::line(&format!(
                        "  {} {} ({}) · {}",
                        theme.paint(crate::theme::Color::Error, "FAIL"),
                        sanitize(&server.id),
                        server.transport.as_str(),
                        sanitize(&error.message)
                    ));
                }
            }
        }
    }

    if json_output {
        output::json(&json!({
            "synced": results,
            "okCount": ok_count,
            "failCount": fail_count,
        }));
    } else {
        output::line("");
        output::line(&format!(
            "Sinkronisasi selesai: {ok_count} sehat, {fail_count} gagal."
        ));
    }
    Ok(i32::from(fail_count > 0))
}
