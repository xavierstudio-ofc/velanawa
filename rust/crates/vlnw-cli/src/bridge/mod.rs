// © 2026 Velanawa · Dibuat oleh Xavier · MIT License · VLNW-XVR-20261214

//! Multi-Platform Messaging Bridge layer (terisolasi dari Core Engine).
//!
//! - Telegram (`teloxide` di crate `vlnw-bridge`)
//! - Discord (`serenity` di crate `vlnw-bridge`)
//! - WhatsApp (sidecar Node.js `@whiskeysockets/baileys` via loopback IPC)
//!
//! Fitur wajib:
//! - Whitelist user/admin ID (keamanan wajib; menolak ID tak terdaftar).
//! - Chunking otomatis balasan panjang menjaga code fence tetap rapi.
//! - Perintah cepat seragam: `/new`, `/history`, `/mcp`, `/stop`, `/status`.
//! - Tracking status & PID di `<dataDir>/bridges/<platform>.json`.

pub mod ipc;

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::db::HistoryDb;
use crate::env_config::{parse_id_whitelist, RuntimeConfig};
use crate::errors::{Result, VelanawaError};
use crate::mcp::store::McpConfigStore;
use crate::output;
use crate::paths::AppPaths;
use crate::terminal::sanitize;
use crate::theme::{Color, Theme};
use crate::tools::planner::iso_now;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum BridgePlatform {
    Telegram,
    Discord,
    Whatsapp,
}

impl BridgePlatform {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Telegram => "telegram",
            Self::Discord => "discord",
            Self::Whatsapp => "whatsapp",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        match value.trim().to_ascii_lowercase().as_str() {
            "telegram" | "tg" => Some(Self::Telegram),
            "discord" | "dc" => Some(Self::Discord),
            "whatsapp" | "wa" => Some(Self::Whatsapp),
            _ => None,
        }
    }

    pub fn token_env_var(self) -> Option<&'static str> {
        match self {
            Self::Telegram => Some("TELEGRAM_BOT_TOKEN"),
            Self::Discord => Some("DISCORD_BOT_TOKEN"),
            Self::Whatsapp => Some("WHATSAPP_BRIDGE_SECRET"),
        }
    }

    pub fn whitelist_env_var(self) -> &'static str {
        match self {
            Self::Telegram => "TELEGRAM_ALLOWED_USERS",
            Self::Discord => "DISCORD_ALLOWED_USERS",
            Self::Whatsapp => "WHATSAPP_ALLOWED_USERS",
        }
    }

    pub fn default_chunk_limit(self) -> usize {
        match self {
            Self::Telegram => 4096,
            Self::Discord => 2000,
            Self::Whatsapp => 4000,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BridgeState {
    pub platform: BridgePlatform,
    pub running: bool,
    pub pid: Option<u32>,
    pub started_at: Option<String>,
    pub whitelist_count: usize,
    pub detail: String,
}

fn state_path(data_dir: &Path, platform: BridgePlatform) -> PathBuf {
    data_dir
        .join("bridges")
        .join(format!("{}.json", platform.as_str()))
}

pub fn load_state(data_dir: &Path, platform: BridgePlatform) -> BridgeState {
    let file = state_path(data_dir, platform);
    if let Ok(raw) = std::fs::read_to_string(&file) {
        if let Ok(mut parsed) = serde_json::from_str::<BridgeState>(&raw) {
            if parsed.running {
                if let Some(pid) = parsed.pid {
                    if !is_pid_alive(pid) {
                        parsed.running = false;
                        parsed.detail = "proses tidak aktif lagi".to_string();
                    }
                }
            }
            return parsed;
        }
    }
    BridgeState {
        platform,
        running: false,
        pid: None,
        started_at: None,
        whitelist_count: 0,
        detail: "belum dijalankan".to_string(),
    }
}

fn save_state(data_dir: &Path, state: &BridgeState) -> Result<()> {
    let file = state_path(data_dir, state.platform);
    if let Some(parent) = file.parent() {
        std::fs::create_dir_all(parent).map_err(|err| {
            VelanawaError::new("ERR_BRIDGE_STATE_DIR", format!("Gagal membuat folder state: {err}"))
        })?;
    }
    let body = serde_json::to_string_pretty(state).map_err(|err| {
        VelanawaError::new("ERR_BRIDGE_STATE_SER", format!("Gagal serialisasi state: {err}"))
    })?;
    std::fs::write(&file, body).map_err(|err| {
        VelanawaError::new("ERR_BRIDGE_STATE_WRITE", format!("Gagal menulis state: {err}"))
    })
}

fn is_pid_alive(pid: u32) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        std::process::Command::new("tasklist")
            .args(["/FI", &format!("PID eq {pid}"), "/NH"])
            .creation_flags(CREATE_NO_WINDOW)
            .output()
            .ok()
            .map(|out| String::from_utf8_lossy(&out.stdout).contains(&pid.to_string()))
            .unwrap_or(false)
    }
    #[cfg(not(windows))]
    {
        std::path::Path::new(&format!("/proc/{pid}")).exists()
    }
}

fn kill_pid(pid: u32) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        std::process::Command::new("taskkill")
            .args(["/PID", &pid.to_string(), "/T", "/F"])
            .creation_flags(CREATE_NO_WINDOW)
            .output()
            .map(|out| out.status.success())
            .unwrap_or(false)
    }
    #[cfg(not(windows))]
    {
        std::process::Command::new("kill")
            .args(["-TERM", &pid.to_string()])
            .status()
            .map(|st| st.success())
            .unwrap_or(false)
    }
}

/// Pemeriksaan whitelist wajib sebelum pesan diproses Core Engine.
pub fn is_user_allowed(user_id: &str, allowed_ids: &[String]) -> bool {
    if allowed_ids.is_empty() {
        return false;
    }
    let normalized = user_id.trim();
    if normalized.is_empty() {
        return false;
    }
    let digits_only = normalized.split('@').next().unwrap_or(normalized);
    allowed_ids.iter().any(|allowed| {
        let a = allowed.trim();
        a == normalized || a == digits_only || a == "*"
    })
}

/// Memotong balasan panjang agar sesuai batas karakter platform tanpa merusak baris/code fence.
pub fn chunk_message(text: &str, max_chars: usize) -> Vec<String> {
    let limit = max_chars.max(64);
    if text.chars().count() <= limit {
        return vec![text.to_string()];
    }

    let mut chunks = Vec::new();
    let mut current = String::new();
    let mut in_fence = false;

    for line in text.lines() {
        let line_len = line.chars().count() + 1;
        if !current.is_empty() && current.chars().count() + line_len > limit.saturating_sub(8) {
            if in_fence {
                current.push_str("\n```");
            }
            chunks.push(current.trim_end().to_string());
            current = if in_fence {
                "```\n".to_string()
            } else {
                String::new()
            };
        }

        if line.trim_start().starts_with("```") {
            in_fence = !in_fence;
        }

        if line.chars().count() > limit {
            let mut rest = line;
            while !rest.is_empty() {
                let take: String = rest.chars().take(limit.saturating_sub(16)).collect();
                let byte_len = take.len();
                chunks.push(take);
                rest = &rest[byte_len..];
            }
            continue;
        }

        current.push_str(line);
        current.push('\n');
    }

    if !current.trim().is_empty() {
        chunks.push(current.trim_end().to_string());
    }
    chunks
}

/// Perintah cepat seragam across Telegram/Discord/WhatsApp.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum QuickCommand {
    New,
    History,
    Mcp,
    Stop,
    Status,
    Prompt(String),
}

pub fn parse_quick_command(text: &str) -> QuickCommand {
    let trimmed = text.trim();
    match trimmed.split_whitespace().next().unwrap_or("") {
        "/new" => QuickCommand::New,
        "/history" => QuickCommand::History,
        "/mcp" => QuickCommand::Mcp,
        "/stop" => QuickCommand::Stop,
        "/status" => QuickCommand::Status,
        _ => QuickCommand::Prompt(trimmed.to_string()),
    }
}

/// Menangani perintah cepat secara deterministik langsung dari SQLite & mcp.json.
pub fn handle_quick_command(
    cmd: &QuickCommand,
    platform: BridgePlatform,
    paths: &AppPaths,
    workspace: &Path,
    active_session_id: &str,
) -> Option<String> {
    match cmd {
        QuickCommand::New => Some("Sesi baru siap. Kirim instruksi Anda.".to_string()),
        QuickCommand::Stop => Some("Run aktif dibatalkan (sinyal stop terkirim).".to_string()),
        QuickCommand::History => {
            let runtime = RuntimeConfig::load(workspace, &paths.config_dir).unwrap_or_default();
            match HistoryDb::open(runtime.db_path(&paths.data_dir), runtime.database.wal_mode) {
                Ok(db) => match db.list_sessions(8) {
                    Ok(list) if list.is_empty() => Some("Belum ada riwayat sesi.".to_string()),
                    Ok(list) => {
                        let lines = list
                            .iter()
                            .map(|s| {
                                format!(
                                    "- `{}` {} ({} msg)",
                                    s.id,
                                    if s.title.is_empty() {
                                        "(tanpa judul)"
                                    } else {
                                        &s.title
                                    },
                                    s.message_count
                                )
                            })
                            .collect::<Vec<_>>()
                            .join("\n");
                        Some(format!("Riwayat terbaru:\n{lines}"))
                    }
                    Err(e) => Some(format!("Gagal membaca riwayat: {}", e.message)),
                },
                Err(e) => Some(format!("Database tidak tersedia: {}", e.message)),
            }
        }
        QuickCommand::Mcp => {
            let store = McpConfigStore::new(&paths.config_dir);
            match store.load() {
                Ok(cfg) if cfg.servers.is_empty() => {
                    Some("Belum ada server MCP terdaftar di mcp.json.".to_string())
                }
                Ok(cfg) => {
                    let lines = cfg
                        .servers
                        .iter()
                        .map(|s| {
                            format!(
                                "- `{}` ({}) [{}]",
                                s.id,
                                s.transport.as_str(),
                                if s.enabled { "enabled" } else { "disabled" }
                            )
                        })
                        .collect::<Vec<_>>()
                        .join("\n");
                    Some(format!("Server MCP:\n{lines}"))
                }
                Err(e) => Some(format!("Gagal membaca mcp.json: {}", e.message)),
            }
        }
        QuickCommand::Status => {
            let state = load_state(&paths.data_dir, platform);
            Some(format!(
                "Velanawa Bridge Status\n- Platform: {}\n- Running: {}\n- Whitelist IDs: {}\n- Active Session: `{}`\n- Detail: {}",
                platform.as_str(),
                state.running,
                state.whitelist_count,
                active_session_id,
                state.detail
            ))
        }
        QuickCommand::Prompt(_) => None,
    }
}

/// `velanawa bridge <platform> status`
pub fn run_status(
    theme: &Theme,
    paths: &AppPaths,
    platform: BridgePlatform,
    json_output: bool,
) -> i32 {
    let state = load_state(&paths.data_dir, platform);
    let whitelist = parse_id_whitelist(platform.whitelist_env_var());
    let token_present = platform
        .token_env_var()
        .map(|k| std::env::var(k).map(|v| !v.trim().is_empty()).unwrap_or(false))
        .unwrap_or(false);

    if json_output {
        output::json(&json!({
            "platform": platform.as_str(),
            "running": state.running,
            "pid": state.pid,
            "startedAt": state.started_at,
            "tokenConfigured": token_present,
            "whitelistCount": whitelist.len(),
            "detail": state.detail,
        }));
        return 0;
    }

    let badge = if state.running {
        theme.paint(Color::Success, "RUNNING")
    } else {
        theme.paint(Color::Muted, "STOPPED")
    };
    output::line(&format!(
        "{} {} {}",
        theme.bold(&format!("Bridge {}", platform.as_str())),
        badge,
        theme.dim(&format!("· {}", sanitize(&state.detail)))
    ));
    output::line(&format!(
        "  env token : {} ({})",
        platform.token_env_var().unwrap_or("-"),
        if token_present { "terpasang" } else { "belum diset" }
    ));
    output::line(&format!(
        "  whitelist : {} ({} ID)",
        platform.whitelist_env_var(),
        whitelist.len()
    ));
    if let Some(pid) = state.pid {
        output::line(&format!("  pid       : {pid}"));
    }
    0
}

/// `velanawa bridge <platform> stop`
pub fn run_stop(
    theme: &Theme,
    paths: &AppPaths,
    platform: BridgePlatform,
    json_output: bool,
) -> i32 {
    let mut state = load_state(&paths.data_dir, platform);
    let mut stopped = false;
    if let Some(pid) = state.pid {
        if state.running {
            stopped = kill_pid(pid);
        }
    }
    state.running = false;
    state.pid = None;
    state.detail = "dihentikan oleh pengguna".to_string();
    if let Err(err) = save_state(&paths.data_dir, &state) {
        output::error_line(&format!("Error: {}", err.message));
        return 1;
    }

    if json_output {
        output::json(&json!({ "platform": platform.as_str(), "stopped": stopped }));
    } else {
        let _ = theme;
        output::line(&format!(
            "Bridge {} dihentikan.",
            platform.as_str()
        ));
    }
    0
}

/// `velanawa bridge <platform> start`
pub async fn run_start(
    theme: &Theme,
    paths: &AppPaths,
    workspace: &Path,
    platform: BridgePlatform,
    json_output: bool,
) -> i32 {
    let whitelist = parse_id_whitelist(platform.whitelist_env_var());
    if whitelist.is_empty() {
        output::error_line(&format!(
            "Error: {} wajib diisi (whitelist ID pengguna/admin) sebelum menjalankan bridge {}.",
            platform.whitelist_env_var(),
            platform.as_str()
        ));
        return 1;
    }

    if let Some(token_var) = platform.token_env_var() {
        let missing = std::env::var(token_var)
            .map(|v| v.trim().is_empty())
            .unwrap_or(true);
        if missing {
            output::error_line(&format!(
                "Error: {} belum diset di environment atau .env.",
                token_var
            ));
            return 1;
        }
    }

    let runtime = RuntimeConfig::load(workspace, &paths.config_dir).unwrap_or_default();

    match platform {
        BridgePlatform::Whatsapp => {
            let sidecar_entry = workspace.join("bridges").join("whatsapp").join("index.mjs");
            if !sidecar_entry.is_file() {
                output::error_line(&format!(
                    "Error: sidecar WhatsApp tidak ditemukan di {}",
                    sidecar_entry.display()
                ));
                return 1;
            }
            let secret = std::env::var("WHATSAPP_BRIDGE_SECRET").unwrap_or_default();
            let port = std::env::var("WHATSAPP_BRIDGE_PORT")
                .ok()
                .and_then(|v| v.parse::<u16>().ok())
                .unwrap_or(runtime.bridge.ipc_port);

            let state = BridgeState {
                platform,
                running: true,
                pid: Some(std::process::id()),
                started_at: Some(iso_now()),
                whitelist_count: whitelist.len(),
                detail: format!("IPC loopback {}:{}", runtime.bridge.ipc_host, port),
            };
            let _ = save_state(&paths.data_dir, &state);

            if !json_output {
                output::line(&format!(
                    "{} WhatsApp IPC server di {}:{} (sidecar: {})",
                    theme.paint(Color::Success, "START"),
                    runtime.bridge.ipc_host,
                    port,
                    sidecar_entry.display()
                ));
                output::line(&theme.dim(
                    "Jalankan sidecar: cd bridges/whatsapp && npm install && node index.mjs",
                ));
            }

            if let Err(err) = ipc::run_loopback_ipc(
                &runtime.bridge.ipc_host,
                port,
                &secret,
                &whitelist,
                paths,
                workspace,
            )
            .await
            {
                let mut failed = state;
                failed.running = false;
                failed.detail = err.message.clone();
                let _ = save_state(&paths.data_dir, &failed);
                output::error_line(&format!("Error: {}", err.message));
                return 1;
            }
            0
        }
        BridgePlatform::Telegram | BridgePlatform::Discord => {
            let state = BridgeState {
                platform,
                running: true,
                pid: Some(std::process::id()),
                started_at: Some(iso_now()),
                whitelist_count: whitelist.len(),
                detail: format!(
                    "siap dijalankan via crate vlnw-bridge ({})",
                    if platform == BridgePlatform::Telegram {
                        "teloxide"
                    } else {
                        "serenity"
                    }
                ),
            };
            let _ = save_state(&paths.data_dir, &state);

            if json_output {
                output::json(&json!({
                    "platform": platform.as_str(),
                    "status": "ready",
                    "crate": "vlnw-bridge",
                    "feature": platform.as_str(),
                    "whitelistCount": whitelist.len(),
                }));
            } else {
                output::line(&format!(
                    "{} Konfigurasi bridge {} valid ({} user di whitelist).",
                    theme.paint(Color::Success, "OK"),
                    platform.as_str(),
                    whitelist.len()
                ));
                output::line(&format!(
                    "Jalankan worker Rust terisolasi: {}",
                    theme.bold(&format!(
                        "cargo run --manifest-path rust/crates/vlnw-bridge/Cargo.toml --features {} -- {}",
                        platform.as_str(),
                        platform.as_str()
                    ))
                ));
            }
            0
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn whitelist_menolak_kosong_dan_id_asing() {
        assert!(!is_user_allowed("12345", &[]));
        let allowed = vec!["12345".to_string(), "628111222333".to_string()];
        assert!(is_user_allowed("12345", &allowed));
        assert!(is_user_allowed("628111222333@s.whatsapp.net", &allowed));
        assert!(!is_user_allowed("99999", &allowed));
    }

    #[test]
    fn chunking_menjaga_batas_dan_code_fence() {
        let code = format!("```rust\n{}\n```", "let x = 1;\n".repeat(40));
        let chunks = chunk_message(&code, 180);
        assert!(chunks.len() > 1);
        for chunk in &chunks {
            assert!(chunk.chars().count() <= 190);
        }
        assert!(chunks[0].ends_with("```"));
        assert!(chunks[1].starts_with("```"));
    }

    #[test]
    fn quick_command_parser_akurat() {
        assert_eq!(parse_quick_command("/new"), QuickCommand::New);
        assert_eq!(parse_quick_command("/history"), QuickCommand::History);
        assert_eq!(parse_quick_command("/mcp"), QuickCommand::Mcp);
        assert_eq!(parse_quick_command("/stop"), QuickCommand::Stop);
        assert_eq!(parse_quick_command("/status"), QuickCommand::Status);
        assert_eq!(
            parse_quick_command("cek kode rust"),
            QuickCommand::Prompt("cek kode rust".into())
        );
    }
}
