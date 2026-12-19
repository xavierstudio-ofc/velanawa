// © 2026 Velanawa · Dibuat oleh Xavier · MIT License · VLNW-XVR-20261214

//! Backup sebelum file diubah/dihapus.
//!
//! Paritas dengan `src/tools/backup.ts`: disimpan di
//! `<workspace>/.velanawa/backups/<run>/<path>` dan dikembalikan sebagai path
//! relatif. Direktori backup yang berupa symlink menggagalkan operasi tulis.

use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BackupError {
    pub code: &'static str,
    pub message: String,
}

impl BackupError {
    fn new(code: &'static str, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
        }
    }
}

impl std::fmt::Display for BackupError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(formatter, "{}", self.message)
    }
}

impl std::error::Error for BackupError {}

#[derive(Debug, Clone)]
pub struct BackupStore {
    workspace_root: PathBuf,
    run_directory: Option<PathBuf>,
}

impl BackupStore {
    pub fn new(workspace_root: impl Into<PathBuf>) -> Self {
        Self {
            workspace_root: workspace_root.into(),
            run_directory: None,
        }
    }

    /// Menyalin `source` ke backup dan mengembalikan path relatif backup.
    ///
    /// Bila file untuk `relative` sudah ada di run yang sama, suffix unik
    /// ditambahkan alih-alih menggagalkan edit.
    pub fn save(&mut self, source: &Path, relative: &str) -> Result<String, BackupError> {
        let run_directory = self.ensure_run_directory()?;
        let mut destination = join_segments(&run_directory, relative);

        if let Some(parent) = destination.parent() {
            std::fs::create_dir_all(parent).map_err(|error| {
                BackupError::new(
                    "ERR_BACKUP_WRITE",
                    format!(
                        "Backup gagal ditulis ({}).",
                        error.kind().to_string().to_ascii_uppercase()
                    ),
                )
            })?;
        }

        // File sudah dibackup pada run yang sama: pakai nama unik.
        if destination.exists() {
            let mut segments: Vec<String> = relative.split('/').map(str::to_string).collect();
            let basename = segments.pop().unwrap_or_else(|| "file".to_string());
            segments.push(format!("{basename}.{}.bak", unique_suffix()));

            destination = segments
                .iter()
                .fold(run_directory.clone(), |path, segment| path.join(segment));

            if let Some(parent) = destination.parent() {
                std::fs::create_dir_all(parent).map_err(|error| {
                    BackupError::new(
                        "ERR_BACKUP_WRITE",
                        format!(
                            "Backup gagal ditulis ({}).",
                            error.kind().to_string().to_ascii_uppercase()
                        ),
                    )
                })?;
            }
        }

        std::fs::copy(source, &destination).map_err(|error| {
            BackupError::new(
                "ERR_BACKUP_WRITE",
                format!(
                    "Backup gagal ditulis ({}).",
                    error.kind().to_string().to_ascii_uppercase()
                ),
            )
        })?;

        let relative_backup = destination
            .strip_prefix(&self.workspace_root)
            .unwrap_or(&destination);

        Ok(relative_backup
            .components()
            .map(|component| component.as_os_str().to_string_lossy())
            .collect::<Vec<_>>()
            .join("/"))
    }

    fn ensure_run_directory(&mut self) -> Result<PathBuf, BackupError> {
        if let Some(directory) = &self.run_directory {
            return Ok(directory.clone());
        }

        let base = self.workspace_root.join(".velanawa");
        ensure_safe_directory(&base)?;

        let backups = base.join("backups");
        ensure_safe_directory(&backups)?;

        let run = backups.join(format!("{}-{}", timestamp(), unique_suffix()));
        std::fs::create_dir(&run).map_err(|error| {
            BackupError::new(
                "ERR_BACKUP_UNSAFE",
                format!(
                    "Direktori backup tidak dapat dibuat ({}).",
                    error.kind().to_string().to_ascii_uppercase()
                ),
            )
        })?;

        self.run_directory = Some(run.clone());
        Ok(run)
    }
}

fn join_segments(root: &Path, relative: &str) -> PathBuf {
    relative
        .split('/')
        .fold(root.to_path_buf(), |path, segment| path.join(segment))
}

fn unique_suffix() -> String {
    // Cukup unik untuk satu proses: waktu + alamat counter atomik.
    use std::sync::atomic::{AtomicU64, Ordering};
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.subsec_nanos());
    let count = COUNTER.fetch_add(1, Ordering::Relaxed);
    format!("{:08x}{:04x}", nanos, count as u16)
}

fn timestamp() -> String {
    // `YYYYMMDD-HHMMSS` dari detik Unix; cukup untuk pengurutan antar run.
    let seconds = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_secs());

    let days = seconds / 86_400;
    let remainder = seconds % 86_400;
    let (year, month, day) = civil_from_days(days as i64);

    format!(
        "{year:04}{month:02}{day:02}-{:02}{:02}{:02}",
        remainder / 3_600,
        (remainder % 3_600) / 60,
        remainder % 60
    )
}

/// Konversi hari Unix ke tanggal sipil (algoritma Hinnant).
fn civil_from_days(days: i64) -> (i64, u32, u32) {
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let year = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let month = if mp < 10 { mp + 3 } else { mp - 9 } as u32;

    (if month <= 2 { year + 1 } else { year }, month, day)
}

fn ensure_safe_directory(directory: &Path) -> Result<(), BackupError> {
    match std::fs::symlink_metadata(directory) {
        Ok(metadata) => {
            if metadata.file_type().is_symlink() {
                return Err(BackupError::new(
                    "ERR_BACKUP_SYMLINK",
                    "Direktori backup adalah symlink; operasi dibatalkan.",
                ));
            }

            if !metadata.is_dir() {
                return Err(BackupError::new(
                    "ERR_BACKUP_NOT_DIRECTORY",
                    "Direktori backup bukan direktori; operasi dibatalkan.",
                ));
            }

            Ok(())
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            std::fs::create_dir(directory).map_err(|_| {
                BackupError::new("ERR_BACKUP_UNSAFE", "Direktori backup tidak dapat dibuat.")
            })
        }
        Err(_) => Err(BackupError::new(
            "ERR_BACKUP_UNSAFE",
            "Direktori backup tidak dapat diperiksa.",
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tanggal_sipil_benar() {
        // 2026-12-14 = 20801 hari sejak epoch.
        assert_eq!(civil_from_days(20_801), (2026, 12, 14));
        assert_eq!(civil_from_days(0), (1970, 1, 1));
    }

    #[test]
    fn backup_menyalin_dan_mengembalikan_path_relatif() {
        let dir = std::env::temp_dir().join(format!("vlnw-backup-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("src")).unwrap();
        std::fs::write(dir.join("src/a.txt"), "isi").unwrap();

        let mut store = BackupStore::new(&dir);
        let relative = store.save(&dir.join("src/a.txt"), "src/a.txt").unwrap();

        assert!(relative.starts_with(".velanawa/backups/"));
        assert!(relative.ends_with("src/a.txt"));
        assert_eq!(std::fs::read_to_string(dir.join(&relative)).unwrap(), "isi");

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn backup_kedua_memakai_suffix_unik() {
        let dir = std::env::temp_dir().join(format!("vlnw-backup2-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("a.txt"), "satu").unwrap();

        let mut store = BackupStore::new(&dir);
        let first = store.save(&dir.join("a.txt"), "a.txt").unwrap();
        std::fs::write(dir.join("a.txt"), "dua").unwrap();
        let second = store.save(&dir.join("a.txt"), "a.txt").unwrap();

        assert_ne!(first, second);
        assert!(second.contains(".bak"));
        assert_eq!(std::fs::read_to_string(dir.join(&second)).unwrap(), "dua");

        let _ = std::fs::remove_dir_all(&dir);
    }
}
