// © 2026 Velanawa · Dibuat oleh Xavier · MIT License · VLNW-XVR-20261214

//! Baca/tulis `config.json` secara atomik.
//!
//! Paritas dengan `src/config/store.ts`. Tiga aturan yang tidak boleh dilanggar:
//! file yang hilang menghasilkan konfigurasi default, JSON rusak adalah error
//! eksplisit (bukan reset diam-diam), dan penulisan lewat file sementara lalu
//! `rename` supaya file tidak pernah setengah tertulis.

use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

use serde_json::Value;

use crate::config::{self, AppConfig, CONFIG_FILE_NAME};
use crate::errors::{Result, VelanawaError};
use crate::migrate;

/// Suffix file backup sebelum migration menulis ulang config.
pub const CONFIG_BACKUP_SUFFIX: &str = ".bak";

#[derive(Debug, Clone)]
pub struct ConfigStore {
    pub config_dir: PathBuf,
    pub file_path: PathBuf,
}

impl ConfigStore {
    pub fn new(config_dir: impl AsRef<Path>) -> Self {
        let config_dir = config_dir.as_ref().to_path_buf();
        let file_path = config_dir.join(CONFIG_FILE_NAME);
        Self {
            config_dir,
            file_path,
        }
    }

    pub fn exists(&self) -> bool {
        self.file_path.is_file()
    }

    /// Memuat konfigurasi; file yang belum ada menghasilkan default.
    pub fn load(&self) -> Result<AppConfig> {
        let raw = match fs::read_to_string(&self.file_path) {
            Ok(text) => text,
            Err(error) if error.kind() == ErrorKind::NotFound => return Ok(AppConfig::default()),
            Err(error) => {
                return Err(VelanawaError::new(
                    "ERR_CONFIG_UNREADABLE",
                    format!("Konfigurasi tidak dapat dibaca: {error}"),
                ))
            }
        };

        let parsed: Value = serde_json::from_str(&raw).map_err(|error| {
            VelanawaError::new(
                "ERR_CONFIG_MALFORMED",
                format!("config.json bukan JSON valid: {error}"),
            )
        })?;

        let migration = migrate::migrate(parsed)?;
        let config = config::parse(migration.config)?;

        if migration.migrated {
            // Backup dulu; bila penulisan gagal, file lama tetap utuh.
            let timestamp = timestamp_label();
            let backup = PathBuf::from(format!(
                "{}{CONFIG_BACKUP_SUFFIX}-{timestamp}",
                self.file_path.display()
            ));
            fs::copy(&self.file_path, &backup).map_err(|error| {
                VelanawaError::new(
                    "ERR_CONFIG_WRITE_FAILED",
                    format!("Backup konfigurasi gagal dibuat: {error}"),
                )
            })?;
            self.save(&config)?;
        }

        Ok(config)
    }

    /// Menulis konfigurasi ke file sementara lalu `rename` (atomik).
    pub fn save(&self, config: &AppConfig) -> Result<()> {
        let issues = config::validate(config);
        if !issues.is_empty() {
            return Err(VelanawaError::new(
                "ERR_CONFIG_INVALID",
                format!("Konfigurasi tidak valid: {}", issues.join("; ")),
            ));
        }

        fs::create_dir_all(&self.config_dir).map_err(|error| {
            VelanawaError::new(
                "ERR_CONFIG_WRITE_FAILED",
                format!("Direktori konfigurasi gagal dibuat: {error}"),
            )
        })?;

        let temporary = self
            .file_path
            .with_extension(format!("tmp-{}", std::process::id()));
        let mut contents = serde_json::to_string_pretty(config).map_err(|error| {
            VelanawaError::new(
                "ERR_CONFIG_WRITE_FAILED",
                format!("Konfigurasi gagal diserialisasi: {error}"),
            )
        })?;
        contents.push('\n');

        let write = |path: &Path| fs::write(path, &contents);
        write(&temporary)
            .and_then(|()| fs::rename(&temporary, &self.file_path))
            .map_err(|error| {
                let _ = fs::remove_file(&temporary);
                VelanawaError::new(
                    "ERR_CONFIG_WRITE_FAILED",
                    format!("Konfigurasi gagal disimpan: {error}"),
                )
            })?;

        // Hanya pemilik yang boleh membaca; secret tetap di env, ini pertahanan tambahan.
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = fs::set_permissions(&self.file_path, fs::Permissions::from_mode(0o600));
        }

        Ok(())
    }
}

/// Timestamp untuk nama file backup: `2026-12-18T10-11-12-345Z`.
fn timestamp_label() -> String {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis();

    format!("{now}")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::{DefaultModel, Protocol, ProviderConfig};

    fn temp_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "vlnw-store-{name}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn sample() -> AppConfig {
        AppConfig {
            default_model: Some(DefaultModel {
                provider_id: "lokal".into(),
                model_id: "model-a".into(),
            }),
            providers: vec![ProviderConfig {
                id: "lokal".into(),
                name: "Lokal".into(),
                protocol: Protocol::OpenAiChat,
                base_url: "https://api.contoh.com/v1".into(),
                api_key_ref: "env:CONTOH_KEY".into(),
                headers: Default::default(),
                timeout_ms: 60_000,
                models: vec![crate::config::ModelConfig {
                    id: "model-a".into(),
                    label: None,
                    context_window: None,
                    max_output_tokens: None,
                    capabilities: None,
                }],
                enabled: true,
                allow_insecure_http: false,
                allow_private_network: false,
            }],
            ..AppConfig::default()
        }
    }

    #[test]
    fn file_hilang_menghasilkan_default() {
        let dir = temp_dir("hilang");
        let store = ConfigStore::new(&dir);
        assert!(!store.exists());
        assert_eq!(store.load().unwrap(), AppConfig::default());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn round_trip_lewat_disk() {
        let dir = temp_dir("roundtrip");
        let store = ConfigStore::new(&dir);
        let config = sample();
        store.save(&config).unwrap();
        assert!(store.exists());
        assert_eq!(store.load().unwrap(), config);

        // Bentuk JSON harus sama dengan yang ditulis versi Node.
        let text = fs::read_to_string(&store.file_path).unwrap();
        assert!(text.contains("\"schemaVersion\": 1"));
        assert!(text.ends_with('\n'));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn json_rusak_adalah_error_bukan_reset() {
        let dir = temp_dir("rusak");
        let store = ConfigStore::new(&dir);
        fs::write(&store.file_path, "{ bukan json").unwrap();
        let error = store.load().unwrap_err();
        assert_eq!(error.code, "ERR_CONFIG_MALFORMED");
        // File asli tidak boleh disentuh.
        assert_eq!(
            fs::read_to_string(&store.file_path).unwrap(),
            "{ bukan json"
        );
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn config_tanpa_versi_dimigrasi_dan_dibackup() {
        let dir = temp_dir("migrasi");
        let store = ConfigStore::new(&dir);
        fs::write(&store.file_path, "{\"providers\": []}").unwrap();

        let config = store.load().unwrap();
        assert_eq!(config.schema_version, 1);

        let backups: Vec<_> = fs::read_dir(&dir)
            .unwrap()
            .filter_map(|entry| entry.ok())
            .filter(|entry| {
                entry
                    .file_name()
                    .to_string_lossy()
                    .contains(CONFIG_BACKUP_SUFFIX)
            })
            .collect();
        assert_eq!(backups.len(), 1, "harus ada tepat satu backup");
        let _ = fs::remove_dir_all(&dir);
    }
}
