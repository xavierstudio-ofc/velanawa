// © 2026 Velanawa · Dibuat oleh Xavier · MIT License · VLNW-XVR-20261214

//! Baca/tulis `mcp.json` secara atomik.
//!
//! Paritas dengan `src/mcp/store.ts`: file hilang berarti belum ada server
//! (bukan error), JSON rusak adalah error eksplisit, dan penulisan lewat file
//! sementara lalu `rename`.

use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

use serde_json::Value;

use crate::mcp::schema::parse_config;
use crate::mcp::{McpConfig, McpError, MCP_CONFIG_FILE_NAME};

#[derive(Debug, Clone)]
pub struct McpConfigStore {
    pub config_dir: PathBuf,
    pub file_path: PathBuf,
}

impl McpConfigStore {
    pub fn new(config_dir: impl AsRef<Path>) -> Self {
        let config_dir = config_dir.as_ref().to_path_buf();
        let file_path = config_dir.join(MCP_CONFIG_FILE_NAME);
        Self {
            config_dir,
            file_path,
        }
    }

    #[cfg(test)]
    pub fn exists(&self) -> bool {
        self.file_path.is_file()
    }

    pub fn load(&self) -> Result<McpConfig, McpError> {
        let raw = match fs::read_to_string(&self.file_path) {
            Ok(text) => text,
            Err(error) if error.kind() == ErrorKind::NotFound => return Ok(McpConfig::empty()),
            Err(_) => {
                return Err(McpError::new(
                    "ERR_MCP_CONFIG_UNREADABLE",
                    "Konfigurasi MCP tidak dapat dibaca.",
                ))
            }
        };

        let parsed: Value = serde_json::from_str(&raw)
            .map_err(|_| McpError::new("ERR_MCP_CONFIG_MALFORMED", "mcp.json bukan JSON valid."))?;

        parse_config(&parsed)
            .map_err(|error| McpError::new("ERR_MCP_CONFIG_MALFORMED", error.message))
    }

    /// Menulis lewat file sementara lalu `rename` (atomik).
    pub fn save(&self, config: &McpConfig) -> Result<(), McpError> {
        let serialized = serde_json::to_string_pretty(config).map_err(|error| {
            McpError::new(
                "ERR_MCP_CONFIG_INVALID",
                format!("Konfigurasi MCP tidak valid: {error}"),
            )
        })?;

        // Validasi hasil serialisasi: jangan pernah menulis file yang tidak bisa dibaca ulang.
        let value: Value = serde_json::from_str(&serialized).map_err(|error| {
            McpError::new(
                "ERR_MCP_CONFIG_INVALID",
                format!("Konfigurasi MCP tidak valid: {error}"),
            )
        })?;
        parse_config(&value)?;

        fs::create_dir_all(&self.config_dir).map_err(|_| {
            McpError::new(
                "ERR_MCP_CONFIG_WRITE_FAILED",
                "Konfigurasi MCP gagal disimpan.",
            )
        })?;

        let temporary = self
            .file_path
            .with_extension(format!("json.tmp-{}", std::process::id()));

        let write = fs::write(&temporary, format!("{serialized}\n"))
            .and_then(|()| fs::rename(&temporary, &self.file_path));

        if write.is_err() {
            let _ = fs::remove_file(&temporary);
            return Err(McpError::new(
                "ERR_MCP_CONFIG_WRITE_FAILED",
                "Konfigurasi MCP gagal disimpan.",
            ));
        }

        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mcp::{McpPermission, McpServerConfig, McpTransport};

    fn temp_dir(label: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "vlnw-mcp-{label}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|elapsed| elapsed.as_nanos())
                .unwrap_or(0)
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn server(id: &str) -> McpServerConfig {
        McpServerConfig {
            id: id.to_string(),
            name: id.to_string(),
            transport: McpTransport::Stdio,
            command: "node".into(),
            args: vec!["server.js".into()],
            env: Default::default(),
            url: None,
            headers: Default::default(),
            allow_insecure_http: false,
            allow_private_network: false,
            permission: McpPermission::Ask,
            enabled: false,
            timeout_ms: 30_000,
        }
    }

    #[test]
    fn file_hilang_berarti_config_kosong() {
        let store = McpConfigStore::new(temp_dir("kosong"));
        assert!(!store.exists());
        let config = store.load().unwrap();
        assert!(config.servers.is_empty());
        assert_eq!(config.schema_version, 1);
    }

    #[test]
    fn round_trip_tanpa_file_sementara() {
        let dir = temp_dir("roundtrip");
        let store = McpConfigStore::new(&dir);
        store
            .save(&McpConfig {
                schema_version: 1,
                servers: vec![server("contoh")],
            })
            .unwrap();

        let config = store.load().unwrap();
        assert_eq!(config.servers.len(), 1);
        assert_eq!(config.servers[0].id, "contoh");

        let files: Vec<String> = fs::read_dir(&dir)
            .unwrap()
            .flatten()
            .map(|entry| entry.file_name().to_string_lossy().to_string())
            .collect();
        assert_eq!(files, vec!["mcp.json"]);
    }

    #[test]
    fn json_rusak_adalah_error_eksplisit() {
        let dir = temp_dir("rusak");
        let store = McpConfigStore::new(&dir);
        fs::write(&store.file_path, "{bukan json").unwrap();
        let error = store.load().unwrap_err();
        assert_eq!(error.code, "ERR_MCP_CONFIG_MALFORMED");
    }

    #[test]
    fn config_tidak_valid_ditolak() {
        let dir = temp_dir("invalid");
        let store = McpConfigStore::new(&dir);
        fs::write(
            &store.file_path,
            serde_json::json!({
                "schemaVersion": 1,
                "servers": [{ "id": "contoh", "name": "Contoh", "transport": "http", "command": "node" }],
            })
            .to_string(),
        )
        .unwrap();

        let error = store.load().unwrap_err();
        assert_eq!(error.code, "ERR_MCP_CONFIG_MALFORMED");
    }
}
