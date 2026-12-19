// © 2026 Velanawa · Dibuat oleh Xavier · MIT License · VLNW-XVR-20261214

//! Loader `.env` (rahasia) dan `config.toml` (non-rahasia).
//!
//! Secret tidak pernah disimpan di `config.toml`; semua API key, bot token,
//! dan kredensial dibaca dari environment / `.env`.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::errors::{Result, VelanawaError};

pub const CONFIG_TOML_FILE_NAME: &str = "config.toml";
pub const DEFAULT_DB_FILE_NAME: &str = "velanawa.db";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct AgentSettings {
    pub max_iterations: u32,
    pub max_tool_calls_per_turn: u32,
    pub turn_timeout_ms: u64,
    pub tool_timeout_ms: u64,
    pub tool_output_bytes: usize,
    pub max_context_snippet_chars: usize,
    pub max_summary_chars: usize,
    pub strict_scope: bool,
}

impl Default for AgentSettings {
    fn default() -> Self {
        Self {
            max_iterations: 8,
            max_tool_calls_per_turn: 16,
            turn_timeout_ms: 120_000,
            tool_timeout_ms: 30_000,
            tool_output_bytes: 32 * 1024,
            max_context_snippet_chars: 6_000,
            max_summary_chars: 2_000,
            strict_scope: true,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct DatabaseSettings {
    pub path: Option<String>,
    pub wal_mode: bool,
    pub auto_migrate_jsonl: bool,
}

impl Default for DatabaseSettings {
    fn default() -> Self {
        Self {
            path: None,
            wal_mode: true,
            auto_migrate_jsonl: true,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct McpSettings {
    pub default_timeout_ms: u64,
    pub health_check_interval_secs: u64,
    pub max_reconnect_attempts: u32,
    pub reconnect_base_delay_ms: u64,
    pub require_approval_for_risky: bool,
}

impl Default for McpSettings {
    fn default() -> Self {
        Self {
            default_timeout_ms: 30_000,
            health_check_interval_secs: 60,
            max_reconnect_attempts: 3,
            reconnect_base_delay_ms: 500,
            require_approval_for_risky: true,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct UiSettings {
    pub syntax_highlighting: bool,
    pub streaming: bool,
    pub show_mcp_status: bool,
    pub show_router_state: bool,
}

impl Default for UiSettings {
    fn default() -> Self {
        Self {
            syntax_highlighting: true,
            streaming: true,
            show_mcp_status: true,
            show_router_state: true,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct BridgeSettings {
    pub ipc_host: String,
    pub ipc_port: u16,
    pub chunk_telegram: usize,
    pub chunk_discord: usize,
    pub chunk_whatsapp: usize,
}

impl Default for BridgeSettings {
    fn default() -> Self {
        Self {
            ipc_host: "127.0.0.1".to_string(),
            ipc_port: 19731,
            chunk_telegram: 4096,
            chunk_discord: 2000,
            chunk_whatsapp: 4000,
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct RuntimeConfig {
    pub agent: AgentSettings,
    pub database: DatabaseSettings,
    pub mcp: McpSettings,
    pub ui: UiSettings,
    pub bridge: BridgeSettings,
}

impl RuntimeConfig {
    /// Memuat `config.toml` dari workspace (prioritas) atau `<configDir>/config.toml`.
    /// Bila tidak ada, mengembalikan nilai default aman.
    pub fn load(workspace: &Path, config_dir: &Path) -> Result<Self> {
        let candidates = [
            workspace.join(CONFIG_TOML_FILE_NAME),
            config_dir.join(CONFIG_TOML_FILE_NAME),
        ];

        let Some(file) = candidates.into_iter().find(|path| path.is_file()) else {
            return Ok(Self::default());
        };

        let raw = std::fs::read_to_string(&file).map_err(|error| {
            VelanawaError::new(
                "ERR_CONFIG_TOML_READ",
                format!("Gagal membaca {}: {error}", file.display()),
            )
        })?;

        let parsed: Self = toml::from_str(&raw).map_err(|error| {
            VelanawaError::new(
                "ERR_CONFIG_TOML_INVALID",
                format!("config.toml tidak valid ({}): {error}", file.display()),
            )
        })?;

        if parsed.bridge.ipc_host != "127.0.0.1" && parsed.bridge.ipc_host != "localhost" {
            return Err(VelanawaError::new(
                "ERR_BRIDGE_HOST_UNSAFE",
                "bridge.ipc_host wajib loopback (127.0.0.1 atau localhost) demi keamanan.",
            ));
        }

        Ok(parsed)
    }

    /// Menentukan path database SQLite lokal.
    pub fn db_path(&self, data_dir: &Path) -> PathBuf {
        if let Ok(env_path) = std::env::var("VELANAWA_DB_PATH") {
            let trimmed = env_path.trim();
            if !trimmed.is_empty() {
                return PathBuf::from(trimmed);
            }
        }
        if let Some(configured) = self.database.path.as_deref() {
            let trimmed = configured.trim();
            if !trimmed.is_empty() {
                return PathBuf::from(trimmed);
            }
        }
        data_dir.join(DEFAULT_DB_FILE_NAME)
    }
}

/// Memuat file `.env` dari direktori kerja (jika ada) tanpa menimpa env yang
/// sudah di-set oleh sistem operasi.
pub fn load_dotenv(workspace: &Path, config_dir: &Path) {
    let candidates = [workspace.join(".env"), config_dir.join(".env")];
    for path in candidates {
        if path.is_file() {
            let _ = dotenvy::from_path(&path);
        }
    }
}

/// Parsing daftar ID whitelist dari env (dipisahkan koma, spasi dibuang).
pub fn parse_id_whitelist(env_var: &str) -> Vec<String> {
    std::env::var(env_var)
        .unwrap_or_default()
        .split(',')
        .map(str::trim)
        .filter(|entry| !entry.is_empty())
        .map(str::to_string)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_config_aman_dan_loopback() {
        let cfg = RuntimeConfig::default();
        assert_eq!(cfg.bridge.ipc_host, "127.0.0.1");
        assert!(cfg.database.wal_mode);
        assert!(cfg.mcp.require_approval_for_risky);
        assert!(cfg.agent.strict_scope);
    }

    #[test]
    fn db_path_default_di_data_dir() {
        let cfg = RuntimeConfig::default();
        let path = cfg.db_path(Path::new("/tmp/vlnw"));
        assert!(path.ends_with("velanawa.db"));
    }

    #[test]
    fn config_toml_menolak_host_non_loopback() {
        let dir = std::env::temp_dir().join(format!("vlnw-toml-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join("config.toml"),
            "[bridge]\nipc_host = \"0.0.0.0\"\n",
        )
        .unwrap();
        let err = RuntimeConfig::load(&dir, &dir).unwrap_err();
        assert_eq!(err.code, "ERR_BRIDGE_HOST_UNSAFE");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
