// © 2026 Velanawa · Dibuat oleh Xavier · MIT License · VLNW-XVR-20261214

//! Migrasi schema `config.json`.
//!
//! Paritas dengan `src/config/migrate.ts`: versi 0 (tanpa `schemaVersion`)
//! dilengkapi default tanpa menghapus data, versi yang lebih baru ditolak
//! (bukan dibersihkan), dan tidak ada jalur migration berarti error.

use serde_json::{Map, Value};

use crate::config::CONFIG_SCHEMA_VERSION;
use crate::errors::{Result, VelanawaError};

#[derive(Debug)]
pub struct MigrationResult {
    pub config: Value,
    // Dipertahankan untuk pesan diagnostik F4; saat ini hanya dipakai test.
    #[allow(dead_code)]
    pub from_version: u64,
    pub migrated: bool,
}

/// Versi schema dari data mentah; 0 bila tidak ada atau tidak valid.
pub fn detect_schema_version(raw: &Value) -> u64 {
    raw.get("schemaVersion")
        .and_then(Value::as_u64)
        .unwrap_or(0)
}

fn migrate_from_zero(config: &Map<String, Value>) -> Map<String, Value> {
    let mut next = config.clone();
    next.insert("schemaVersion".into(), Value::from(1u64));
    next.entry("defaultModel")
        .or_insert(Value::Null);
    if !next.get("providers").is_some_and(Value::is_array) {
        next.insert("providers".into(), Value::Array(Vec::new()));
    }
    next
}

/// Menerapkan migration berurutan sampai versi saat ini.
pub fn migrate(raw: Value) -> Result<MigrationResult> {
    let from_version = detect_schema_version(&raw);
    let mut version = from_version;
    let mut config = raw;

    if version > CONFIG_SCHEMA_VERSION {
        return Err(VelanawaError::new(
            "ERR_CONFIG_SCHEMA_NEWER",
            format!(
                "config.json memakai schemaVersion {version}, lebih baru dari yang didukung ({CONFIG_SCHEMA_VERSION}). Perbarui Velanawa."
            ),
        ));
    }

    while version < CONFIG_SCHEMA_VERSION {
        let Value::Object(object) = &config else {
            return Err(VelanawaError::new(
                "ERR_CONFIG_MIGRATION_MISSING",
                format!("Tidak ada migration dari schemaVersion {version}."),
            ));
        };

        let migrated = match version {
            0 => migrate_from_zero(object),
            _ => {
                return Err(VelanawaError::new(
                    "ERR_CONFIG_MIGRATION_MISSING",
                    format!("Tidak ada migration dari schemaVersion {version}."),
                ))
            }
        };

        config = Value::Object(migrated);
        let next = detect_schema_version(&config);
        if next <= version {
            return Err(VelanawaError::new(
                "ERR_CONFIG_MIGRATION_STUCK",
                format!("Migration schemaVersion {version} tidak menaikkan versi."),
            ));
        }

        version = next;
    }

    Ok(MigrationResult {
        config,
        from_version,
        migrated: from_version != version,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn config_tanpa_versi_dilengkapi() {
        let raw = json!({ "providers": [{ "id": "a" }] });
        let result = migrate(raw).unwrap();
        assert!(result.migrated);
        assert_eq!(result.from_version, 0);
        assert_eq!(result.config["schemaVersion"], 1);
        assert_eq!(result.config["defaultModel"], Value::Null);
        assert_eq!(result.config["providers"].as_array().unwrap().len(), 1);
    }

    #[test]
    fn versi_saat_ini_tidak_berubah() {
        let raw = json!({ "schemaVersion": 1 });
        let result = migrate(raw).unwrap();
        assert!(!result.migrated);
    }

    #[test]
    fn versi_lebih_baru_ditolak() {
        let error = migrate(json!({ "schemaVersion": 2 })).unwrap_err();
        assert_eq!(error.code, "ERR_CONFIG_SCHEMA_NEWER");
    }

    #[test]
    fn bukan_objek_ditolak() {
        let error = migrate(json!([1, 2, 3])).unwrap_err();
        assert_eq!(error.code, "ERR_CONFIG_MIGRATION_MISSING");
    }
}
