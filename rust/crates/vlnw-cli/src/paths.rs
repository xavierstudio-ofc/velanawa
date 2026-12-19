// © 2026 Velanawa · Dibuat oleh Xavier · MIT License · VLNW-XVR-20261214

//! Resolusi direktori aplikasi.
//!
//! Paritas dengan `src/config/paths.ts`: aturan per OS sama persis, dan
//! override environment hanya diterima bila berupa path absolut — supaya
//! konfigurasi tidak pernah jatuh ke direktori relatif yang tidak jelas.
//!
//! Fungsi inti menerima peta environment eksplisit agar bisa diuji untuk
//! ketiga platform dari satu mesin, sama seperti versi Node.

use std::collections::BTreeMap;
use std::path::{Component, Path, PathBuf};

use crate::errors::{Result, VelanawaError};

pub const APP_DIR_NAME: &str = "Velanawa";
pub const POSIX_APP_DIR_NAME: &str = "velanawa";

pub const OVERRIDE_CONFIG_DIR: &str = "VELANAWA_CONFIG_DIR";
pub const OVERRIDE_DATA_DIR: &str = "VELANAWA_DATA_DIR";
pub const OVERRIDE_CACHE_DIR: &str = "VELANAWA_CACHE_DIR";
pub const OVERRIDE_LOG_DIR: &str = "VELANAWA_LOG_DIR";

/// Urutan sama dengan `PATH_OVERRIDES` versi Node.
pub const PATH_OVERRIDES: [&str; 4] = [
    OVERRIDE_CONFIG_DIR,
    OVERRIDE_DATA_DIR,
    OVERRIDE_CACHE_DIR,
    OVERRIDE_LOG_DIR,
];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppPaths {
    pub config_dir: PathBuf,
    pub data_dir: PathBuf,
    pub cache_dir: PathBuf,
    pub log_dir: PathBuf,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Platform {
    Windows,
    MacOs,
    Linux,
}

impl Platform {
    pub fn current() -> Self {
        if cfg!(windows) {
            Self::Windows
        } else if cfg!(target_os = "macos") {
            Self::MacOs
        } else {
            Self::Linux
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Windows => "win32",
            Self::MacOs => "darwin",
            Self::Linux => "linux",
        }
    }
}

pub type EnvMap = BTreeMap<String, String>;

/// Ambil nilai environment yang tidak kosong (setelah trim).
fn read_env(env: &EnvMap, name: &str) -> Option<String> {
    let value = env.get(name)?;
    let trimmed = value.trim();
    if trimmed.is_empty() {
        None
    } else {
        Some(trimmed.to_string())
    }
}

fn base_paths(platform: Platform, env: &EnvMap, home: &Path) -> AppPaths {
    match platform {
        Platform::Windows => {
            let roaming = read_env(env, "APPDATA")
                .map(PathBuf::from)
                .unwrap_or_else(|| home.join("AppData").join("Roaming"));
            let local = read_env(env, "LOCALAPPDATA")
                .map(PathBuf::from)
                .unwrap_or_else(|| home.join("AppData").join("Local"));

            AppPaths {
                config_dir: roaming.join(APP_DIR_NAME),
                data_dir: local.join(APP_DIR_NAME),
                cache_dir: local.join(APP_DIR_NAME).join("Cache"),
                log_dir: local.join(APP_DIR_NAME).join("Logs"),
            }
        }
        Platform::MacOs => {
            let library = home.join("Library");
            let support = library.join("Application Support").join(APP_DIR_NAME);

            AppPaths {
                config_dir: support.clone(),
                data_dir: support,
                cache_dir: library.join("Caches").join(APP_DIR_NAME),
                log_dir: library.join("Logs").join(APP_DIR_NAME),
            }
        }
        Platform::Linux => {
            let xdg = |variable: &str, fallback: &[&str]| {
                read_env(env, variable)
                    .map(PathBuf::from)
                    .unwrap_or_else(|| {
                        fallback
                            .iter()
                            .fold(home.to_path_buf(), |path, part| path.join(part))
                    })
            };

            AppPaths {
                config_dir: xdg("XDG_CONFIG_HOME", &[".config"]).join(POSIX_APP_DIR_NAME),
                data_dir: xdg("XDG_DATA_HOME", &[".local", "share"]).join(POSIX_APP_DIR_NAME),
                cache_dir: xdg("XDG_CACHE_HOME", &[".cache"]).join(POSIX_APP_DIR_NAME),
                log_dir: xdg("XDG_STATE_HOME", &[".local", "state"]).join(POSIX_APP_DIR_NAME),
            }
        }
    }
}

/// Path absolut tanpa `..` dan tanpa separator di akhir (kecuali root).
fn normalize(value: &str) -> PathBuf {
    let mut normalized = PathBuf::new();

    for component in Path::new(value).components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => {
                normalized.pop();
            }
            other => normalized.push(other.as_os_str()),
        }
    }

    normalized
}

/// Resolusi dengan environment dan home eksplisit (dipakai test).
pub fn resolve_with(platform: Platform, env: &EnvMap, home: &Path) -> Result<AppPaths> {
    let mut paths = base_paths(platform, env, home);

    for (variable, slot) in [
        (OVERRIDE_CONFIG_DIR, 0),
        (OVERRIDE_DATA_DIR, 1),
        (OVERRIDE_CACHE_DIR, 2),
        (OVERRIDE_LOG_DIR, 3),
    ] {
        let Some(value) = read_env(env, variable) else {
            continue;
        };

        let path = Path::new(&value);
        if !path.is_absolute() && !path.has_root() {
            return Err(VelanawaError::new(
                "ERR_CONFIG_PATH_NOT_ABSOLUTE",
                format!("{variable} harus berupa path absolut."),
            ));
        }

        let resolved = normalize(&value);
        match slot {
            0 => paths.config_dir = resolved,
            1 => paths.data_dir = resolved,
            2 => paths.cache_dir = resolved,
            _ => paths.log_dir = resolved,
        }
    }

    Ok(paths)
}

/// Resolusi dari proses saat ini.
pub fn resolve(platform: Platform) -> Result<AppPaths> {
    let env: EnvMap = std::env::vars().collect();
    let home = home_dir(platform, &env)?;
    resolve_with(platform, &env, &home)
}

fn home_dir(platform: Platform, env: &EnvMap) -> Result<PathBuf> {
    let variable = if platform == Platform::Windows {
        "USERPROFILE"
    } else {
        "HOME"
    };

    if let Some(home) = read_env(env, variable) {
        return Ok(PathBuf::from(home));
    }

    // Fallback terakhir: ada lingkungan yang tidak mengekspor HOME (mis. service).
    let fallback = if platform == Platform::Windows {
        "HOMEDRIVE"
    } else {
        "PWD"
    };

    read_env(env, fallback).map(PathBuf::from).ok_or_else(|| {
        VelanawaError::new(
            "ERR_CONFIG_HOME_MISSING",
            format!("Direktori home tidak diketahui: {variable} dan {fallback} kosong."),
        )
    })
}

/// Label platform untuk output (`win32`, `darwin`, `linux`).
pub fn platform_label() -> &'static str {
    Platform::current().label()
}

/// Arsitektur CPU dengan nama yang dipakai Node (`x64`, `arm64`) agar launcher
/// npm dan `doctor` memakai kunci platform yang sama.
pub fn arch_label() -> &'static str {
    match std::env::consts::ARCH {
        "x86_64" => "x64",
        "aarch64" => "arm64",
        "x86" => "ia32",
        other => other,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn env(pairs: &[(&str, &str)]) -> EnvMap {
        pairs
            .iter()
            .map(|(key, value)| ((*key).to_string(), (*value).to_string()))
            .collect()
    }

    #[test]
    fn linux_memakai_xdg() {
        let home = Path::new("/home/xavier");
        let paths = resolve_with(Platform::Linux, &env(&[]), home).unwrap();
        assert_eq!(paths.config_dir, Path::new("/home/xavier/.config/velanawa"));
        assert_eq!(
            paths.data_dir,
            Path::new("/home/xavier/.local/share/velanawa")
        );
        assert_eq!(paths.cache_dir, Path::new("/home/xavier/.cache/velanawa"));
        assert_eq!(
            paths.log_dir,
            Path::new("/home/xavier/.local/state/velanawa")
        );
    }

    #[test]
    fn linux_menghormati_xdg() {
        let paths = resolve_with(
            Platform::Linux,
            &env(&[("XDG_CONFIG_HOME", "/etc/vlnw")]),
            Path::new("/home/xavier"),
        )
        .unwrap();
        assert_eq!(paths.config_dir, Path::new("/etc/vlnw/velanawa"));
    }

    #[test]
    fn windows_memakai_roaming_dan_local() {
        let paths = resolve_with(
            Platform::Windows,
            &env(&[
                ("APPDATA", r"C:\Users\x\AppData\Roaming"),
                ("LOCALAPPDATA", r"C:\Users\x\AppData\Local"),
            ]),
            Path::new(r"C:\Users\x"),
        )
        .unwrap();
        // `join` hanya menambahkan satu komponen, jadi hasilnya sama di host
        // Windows maupun Linux; yang diuji adalah pemilihan APPDATA/LOCALAPPDATA.
        let roaming = Path::new(r"C:\Users\x\AppData\Roaming").join("Velanawa");
        let local = Path::new(r"C:\Users\x\AppData\Local").join("Velanawa");

        assert_eq!(paths.config_dir, roaming);
        assert_eq!(paths.data_dir, local);
        assert_eq!(paths.cache_dir, local.join("Cache"));
        assert_eq!(paths.log_dir, local.join("Logs"));
    }

    #[test]
    fn macos_config_sama_dengan_data() {
        let paths = resolve_with(Platform::MacOs, &env(&[]), Path::new("/Users/xavier")).unwrap();
        assert_eq!(paths.config_dir, paths.data_dir);
        assert_eq!(
            paths.config_dir,
            Path::new("/Users/xavier/Library/Application Support/Velanawa")
        );
        assert_eq!(
            paths.cache_dir,
            Path::new("/Users/xavier/Library/Caches/Velanawa")
        );
    }

    #[test]
    fn override_absolut_dipakai() {
        let value = if cfg!(windows) {
            r"C:\vlnw\cfg"
        } else {
            "/vlnw/cfg"
        };
        let paths = resolve_with(
            Platform::current(),
            &env(&[(OVERRIDE_CONFIG_DIR, value)]),
            Path::new(if cfg!(windows) {
                r"C:\Users\x"
            } else {
                "/home/x"
            }),
        )
        .unwrap();
        assert_eq!(paths.config_dir, Path::new(value));
    }

    #[test]
    fn override_relatif_ditolak() {
        let error = resolve_with(
            Platform::Linux,
            &env(&[(OVERRIDE_DATA_DIR, "relatif/dir")]),
            Path::new("/home/x"),
        )
        .unwrap_err();
        assert_eq!(error.code, "ERR_CONFIG_PATH_NOT_ABSOLUTE");
    }

    #[test]
    fn home_hilang_ditolak_jelas() {
        let error = home_dir(Platform::Linux, &env(&[])).unwrap_err();
        assert_eq!(error.code, "ERR_CONFIG_HOME_MISSING");
    }
}
