// © 2026 Velanawa · Dibuat oleh Xavier · MIT License · VLNW-XVR-20261214

//! `velanawa about|config|doctor`.
//!
//! Paritas dengan `src/cli/commands/{about,config,doctor}.ts`: kunci JSON dan
//! urutannya sama supaya skrip pengguna tidak pecah. Satu perbedaan yang
//! disengaja: `doctor` versi Node melaporkan Node.js, versi Rust melaporkan
//! biner itu sendiri — mengklaim versi Node dari biner Rust akan bohong.

use std::env;
use std::path::{Path, PathBuf};

use serde_json::{json, Value};

use crate::banner;
use crate::config_store::ConfigStore;
use crate::identity::{EXECUTABLE_NAME, LICENSE_ID, OWNER_NAME, OWNER_NOTICE, PRODUCT_NAME};
use crate::output;
use crate::paths::{self, AppPaths, PATH_OVERRIDES};
use crate::terminal::sanitize;
use crate::theme::{Color, Theme};
use crate::version;

/// Tahap pengembangan yang jujur (tidak mengklaim fitur yang belum ada).
pub const CURRENT_PHASE: &str = "Rilis stabil";

fn path_text(path: &Path) -> String {
    path.to_string_lossy().to_string()
}

fn path_overrides_json() -> Value {
    json!({
        "configDir": PATH_OVERRIDES[0],
        "dataDir": PATH_OVERRIDES[1],
        "cacheDir": PATH_OVERRIDES[2],
        "logDir": PATH_OVERRIDES[3],
    })
}

/// `velanawa about`: identitas, lisensi, dan lokasi data.
pub fn about(
    theme: &Theme,
    paths: &AppPaths,
    cwd: &Path,
    json_output: bool,
    columns: usize,
) -> i32 {
    if json_output {
        let mut payload = version::version_payload();
        let object = payload.as_object_mut().expect("payload selalu objek");
        object.insert("phase".into(), json!(CURRENT_PHASE));
        object.insert("workspace".into(), json!(path_text(cwd)));
        object.insert(
            "paths".into(),
            json!({
                "configDir": path_text(&paths.config_dir),
                "dataDir": path_text(&paths.data_dir),
                "cacheDir": path_text(&paths.cache_dir),
                "logDir": path_text(&paths.log_dir),
            }),
        );
        object.insert("pathOverrides".into(), path_overrides_json());
        output::json(&payload);
        return 0;
    }

    let label = |text: &str| theme.paint(Color::Muted, text);

    for line in banner::render_banner(columns) {
        output::line(&theme.paint(Color::Primary, line));
    }

    output::line("");
    output::line(&theme.bold(&format!("{PRODUCT_NAME} {}", version::VERSION)));
    output::line("AI coding agent CLI — clean-room implementation");
    output::line("");
    output::line(&format!("{} {OWNER_NAME}", label("Pemilik  ")));
    output::line(&format!("{} {LICENSE_ID}", label("Lisensi  ")));
    output::line(&format!("{} {EXECUTABLE_NAME}", label("Executable")));
    output::line(&format!("{} {CURRENT_PHASE}", label("Tahap    ")));
    output::line(&format!(
        "{} {}",
        label("Workspace"),
        sanitize(&path_text(cwd))
    ));
    output::line("");
    output::line(&label("Direktori data"));
    output::line(&format!(
        "  config {}",
        sanitize(&path_text(&paths.config_dir))
    ));
    output::line(&format!(
        "  data   {}",
        sanitize(&path_text(&paths.data_dir))
    ));
    output::line(&format!(
        "  cache  {}",
        sanitize(&path_text(&paths.cache_dir))
    ));
    output::line(&format!(
        "  log    {}",
        sanitize(&path_text(&paths.log_dir))
    ));
    output::line("");
    output::line(OWNER_NOTICE);
    0
}

/// `velanawa config`: hanya memeriksa lokasi, tanpa memuat atau menulis apa pun.
pub fn config(theme: &Theme, paths: &AppPaths, json_output: bool) -> i32 {
    let rows = [
        ("configDir", "config", &paths.config_dir),
        ("dataDir", "data", &paths.data_dir),
        ("cacheDir", "cache", &paths.cache_dir),
        ("logDir", "log", &paths.log_dir),
    ];

    let store = ConfigStore::new(&paths.config_dir);
    let config_exists = store.exists();

    if json_output {
        let mut directories = serde_json::Map::new();
        for (key, _, path) in rows {
            directories.insert(
                key.into(),
                json!({ "path": path_text(path), "exists": path.exists() }),
            );
        }

        output::json(&json!({
            "directories": directories,
            "configFile": { "path": path_text(&store.file_path), "exists": config_exists },
            "overrides": path_overrides_json(),
        }));
        return 0;
    }

    output::line(&theme.bold("Direktori Velanawa"));
    for (_, label, path) in rows {
        let status = if path.exists() {
            theme.paint(Color::Success, "ada")
        } else {
            theme.paint(Color::Muted, "belum dibuat")
        };
        output::line(&format!(
            "  {:<7} {}  {status}",
            label,
            sanitize(&path_text(path))
        ));
    }

    let file_status = if config_exists {
        theme.paint(Color::Success, "ada")
    } else {
        theme.paint(Color::Muted, "belum dibuat")
    };
    output::line(&format!(
        "  {:<7} {}  {file_status}",
        "file",
        sanitize(&path_text(&store.file_path))
    ));

    output::line("");
    output::line(&theme.dim(&format!(
        "Override: {} (harus path absolut)",
        PATH_OVERRIDES.join(", ")
    )));
    0
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Status {
    Ok,
    Warn,
    Fail,
}

impl Status {
    fn as_str(self) -> &'static str {
        match self {
            Self::Ok => "ok",
            Self::Warn => "warn",
            Self::Fail => "fail",
        }
    }
}

struct Check {
    name: &'static str,
    status: Status,
    detail: String,
}

fn check_directory(name: &'static str, path: &Path) -> Check {
    if !path.exists() {
        return Check {
            name,
            status: Status::Warn,
            detail: format!("{} belum dibuat (dibuat saat dibutuhkan)", path_text(path)),
        };
    }

    if !path.is_dir() {
        return Check {
            name,
            status: Status::Fail,
            detail: format!("{} bukan direktori", path_text(path)),
        };
    }

    // Tulis nyata lebih jujur daripada memeriksa bit permission di Windows.
    let probe = path.join(format!(".vlnw-probe-{}", std::process::id()));
    match std::fs::write(&probe, b"") {
        Ok(()) => {
            let _ = std::fs::remove_file(&probe);
            Check {
                name,
                status: Status::Ok,
                detail: format!("{} (dapat ditulis)", path_text(path)),
            }
        }
        Err(_) => Check {
            name,
            status: Status::Fail,
            detail: format!("{} tidak dapat ditulis", path_text(path)),
        },
    }
}

fn check_config_file(paths: &AppPaths) -> Check {
    let store = ConfigStore::new(&paths.config_dir);
    if !store.exists() {
        return Check {
            name: "Config file",
            status: Status::Ok,
            detail: format!("{} belum dibuat", path_text(&store.file_path)),
        };
    }

    match store.load() {
        // `load` sudah memvalidasi; sampai di sini berarti sah.
        Ok(_config) => Check {
            name: "Config file",
            status: Status::Ok,
            detail: format!("{} valid", path_text(&store.file_path)),
        },
        Err(error) => Check {
            name: "Config file",
            status: Status::Fail,
            detail: format!("{}: {}", path_text(&store.file_path), error.message),
        },
    }
}

fn check_terminal(theme: &Theme, columns: usize) -> Check {
    let mode = if output::stdout_is_tty() {
        "TTY"
    } else {
        "non-TTY (output dipipe)"
    };
    let color = if theme.enabled() {
        "warna aktif"
    } else {
        "warna mati"
    };

    Check {
        name: "Terminal",
        status: Status::Ok,
        detail: format!("{mode}, {color}, {columns} kolom"),
    }
}

fn collect_checks(theme: &Theme, paths: &AppPaths, cwd: &Path, columns: usize) -> Vec<Check> {
    let workspace = if !cwd.is_dir() {
        Check {
            name: "Workspace",
            status: Status::Fail,
            detail: format!("{} bukan direktori", path_text(cwd)),
        }
    } else {
        match std::fs::read_dir(cwd) {
            Ok(_) => Check {
                name: "Workspace",
                status: Status::Ok,
                detail: format!("{} (dapat dibaca)", path_text(cwd)),
            },
            Err(_) => Check {
                name: "Workspace",
                status: Status::Fail,
                detail: format!("{} tidak dapat dibaca", path_text(cwd)),
            },
        }
    };

    vec![
        Check {
            name: "Runtime",
            status: Status::Ok,
            detail: format!("velanawa {} (rust, tanpa Node.js)", version::VERSION),
        },
        Check {
            name: "Platform",
            status: Status::Ok,
            detail: format!("{} ({})", paths::platform_label(), paths::arch_label()),
        },
        workspace,
        check_directory("Config dir", &paths.config_dir),
        check_directory("Data dir", &paths.data_dir),
        check_config_file(paths),
        check_terminal(theme, columns),
    ]
}

/// `velanawa doctor`: exit 1 bila ada pemeriksaan `fail`.
pub fn doctor(
    theme: &Theme,
    paths: &AppPaths,
    cwd: &Path,
    json_output: bool,
    columns: usize,
) -> i32 {
    let checks = collect_checks(theme, paths, cwd, columns);
    let failures = checks.iter().filter(|c| c.status == Status::Fail).count();
    let warnings = checks.iter().filter(|c| c.status == Status::Warn).count();

    if json_output {
        let list: Vec<Value> = checks
            .iter()
            .map(|check| {
                json!({
                    "name": check.name,
                    "status": check.status.as_str(),
                    "detail": check.detail,
                })
            })
            .collect();

        output::json(&json!({
            "checks": list,
            "summary": {
                "ok": checks.len() - failures - warnings,
                "warnings": warnings,
                "failures": failures,
            },
        }));
        return i32::from(failures > 0);
    }

    output::line(&theme.bold("Velanawa doctor"));
    for check in &checks {
        let badge = match check.status {
            Status::Ok => theme.paint(Color::Success, "OK  "),
            Status::Warn => theme.paint(Color::Warning, "WARN"),
            Status::Fail => theme.paint(Color::Error, "FAIL"),
        };
        output::line(&format!(
            "  {badge} {:<12} {}",
            sanitize(check.name),
            sanitize(&check.detail)
        ));
    }

    output::line("");
    if failures > 0 {
        output::line(&theme.paint(
            Color::Error,
            &format!("{failures} pemeriksaan gagal, {warnings} peringatan."),
        ));
        return 1;
    }

    let summary = if warnings > 0 {
        format!("Semua pemeriksaan wajib lulus, {warnings} peringatan.")
    } else {
        "Semua pemeriksaan lulus.".to_string()
    };
    output::line(&theme.paint(Color::Success, &summary));
    0
}

/// Direktori kerja saat ini; fallback ke `.` bila dihapus saat berjalan.
pub fn current_dir() -> PathBuf {
    env::current_dir().unwrap_or_else(|_| PathBuf::from("."))
}

/// Lebar terminal; 80 bila tidak diketahui (mis. output dipipe).
pub fn columns() -> usize {
    env::var("COLUMNS")
        .ok()
        .and_then(|value| value.trim().parse::<usize>().ok())
        .filter(|value| *value > 0)
        .unwrap_or(80)
}

/// `velanawa new <folder>`: folder wajib, relatif, lalu masuk sesi interaktif.
pub fn new_project(
    theme: &Theme,
    paths: &AppPaths,
    cwd: &Path,
    folder: &str,
    skills: &[String],
) -> i32 {
    let name = folder.trim();
    if name.is_empty() {
        output::error_line(&format!(
            "{}: velanawa new <folder>",
            theme.paint(Color::Error, "Nama folder wajib diisi")
        ));
        return 1;
    }

    let candidate = Path::new(name);
    // `Path::is_absolute` bergantung host (`/x` tidak absolut di Windows dan
    // `C:\x` tidak absolut di Linux), jadi kedua bentuk ditolak secara eksplisit.
    let windows_absolute = {
        let bytes = name.as_bytes();
        name.starts_with("\\\\")
            || (bytes.len() > 1 && bytes[1] == b':' && bytes[0].is_ascii_alphabetic())
    };
    let escapes = candidate.is_absolute()
        || candidate.has_root()
        || windows_absolute
        || name.split(['\\', '/']).any(|segment| segment == "..");

    if escapes {
        output::error_line(&format!(
            "{}: {}",
            theme.paint(
                Color::Error,
                "Folder harus relatif di dalam direktori kerja"
            ),
            sanitize(name)
        ));
        return 1;
    }

    let target = cwd.join(candidate);

    if let Err(error) = std::fs::create_dir_all(&target) {
        output::error_line(&format!(
            "{}: {}",
            theme.paint(Color::Error, "Folder gagal disiapkan"),
            sanitize(&error.to_string())
        ));
        return 1;
    }

    let entries = std::fs::read_dir(&target)
        .map(|entries| entries.count())
        .unwrap_or(0);
    if entries > 0 {
        output::error_line(&format!(
            "{}: {}. Pilih folder lain, atau jalankan \"velanawa {}\" untuk membukanya.",
            theme.paint(Color::Error, "Folder sudah berisi file"),
            sanitize(&target.to_string_lossy()),
            sanitize(name)
        ));
        return 1;
    }

    let label = target
        .file_name()
        .map(|value| value.to_string_lossy().to_string())
        .unwrap_or_else(|| name.to_string());
    let agents = format!(
        "# {label}\n\nInstruksi project untuk Velanawa. Tulis aturan, gaya kode, dan perintah verifikasi di sini.\n"
    );
    if let Err(error) = std::fs::write(target.join("AGENTS.md"), agents) {
        output::error_line(&format!(
            "{}: {}",
            theme.paint(Color::Error, "Folder gagal disiapkan"),
            sanitize(&error.to_string())
        ));
        return 1;
    }

    output::line(&format!(
        "{}: {}",
        theme.paint(Color::Success, "Project dibuat"),
        sanitize(&target.to_string_lossy())
    ));
    output::line(&theme.dim("AGENTS.md disiapkan; semua file baru dibuat di dalam folder ini."));

    crate::interactive::run(theme, paths, target, None, skills, false)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn check_directory_melaporkan_warn_bila_hilang() {
        let path = env::temp_dir().join("vlnw-doctor-tidak-ada-xyz");
        let check = check_directory("X", &path);
        assert_eq!(check.status, Status::Warn);
    }

    #[test]
    fn check_directory_melaporkan_ok_bila_bisa_ditulis() {
        let check = check_directory("X", &env::temp_dir());
        assert_eq!(check.status, Status::Ok);
    }

    #[test]
    fn new_menolak_folder_absolut_lintas_platform() {
        let paths = crate::paths::resolve(crate::paths::Platform::current()).unwrap();
        let cwd = env::temp_dir();
        let theme = crate::theme::Theme::new(false);
        for folder in [
            "/luar",
            "C:\\luar",
            "\\\\server\\share",
            "../luar",
            "a/../../b",
        ] {
            let code = new_project(&theme, &paths, &cwd, folder, &[]);
            assert_eq!(code, 1, "folder {folder} seharusnya ditolak");
        }
    }
}
