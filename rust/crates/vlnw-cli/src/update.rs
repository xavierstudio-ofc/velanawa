// © 2026 Velanawa · Dibuat oleh Xavier · MIT License · VLNW-XVR-20261214

//! Cek versi terbaru di registry npm dan pasang lewat `npm install -g`.
//!
//! Hasil cek disimpan di `data/update-check.json` supaya startup tidak
//! menunggu jaringan setiap kali; cek ulang hanya bila cache lebih tua dari
//! [`CACHE_TTL_SECS`]. Semua kegagalan jaringan bersifat diam (tidak ada
//! update yang ditampilkan), bukan error yang menghentikan sesi.

use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde_json::json;

pub const REGISTRY_URL: &str = "https://registry.npmjs.org/velanawa/latest";
pub const CACHE_TTL_SECS: u64 = 24 * 60 * 60;
const CACHE_FILE: &str = "update-check.json";

/// Versi numerik `major.minor.patch`; sufiks `-pre`/`+build` diabaikan.
fn parse_version(raw: &str) -> Option<[u64; 3]> {
    let core = raw.trim().split(['-', '+']).next()?.trim();
    let mut parts = core.split('.');
    let mut version = [0u64; 3];
    for slot in version.iter_mut() {
        *slot = parts.next()?.trim().parse().ok()?;
    }
    Some(version)
}

/// `true` bila `latest` lebih baru dari `current`; versi tak terbaca = bukan update.
pub fn is_newer(latest: &str, current: &str) -> bool {
    match (parse_version(latest), parse_version(current)) {
        (Some(latest), Some(current)) => latest > current,
        _ => false,
    }
}

fn cache_path(data_dir: &Path) -> PathBuf {
    data_dir.join(CACHE_FILE)
}

fn now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|elapsed| elapsed.as_secs())
        .unwrap_or(0)
}

/// Versi terbaru dari cache, hanya bila masih segar.
fn cached(data_dir: &Path, ttl_secs: u64) -> Option<String> {
    let path = cache_path(data_dir);
    let text = std::fs::read_to_string(&path).ok()?;
    let value: serde_json::Value = serde_json::from_str(&text).ok()?;
    let checked_at = value.get("checkedAt")?.as_u64()?;
    if now_secs().saturating_sub(checked_at) > ttl_secs {
        return None;
    }
    value.get("latest")?.as_str().map(str::to_string)
}

fn store(data_dir: &Path, latest: &str) {
    // Cache hanya optimisasi; gagal menulis tidak boleh mengganggu sesi.
    let _ = std::fs::create_dir_all(data_dir);
    let payload = json!({ "latest": latest, "checkedAt": now_secs() });
    let _ = std::fs::write(cache_path(data_dir), payload.to_string());
}

/// Ambil `version` dari registry npm; `None` bila jaringan/JSON gagal.
pub fn fetch_latest(timeout: Duration) -> Option<String> {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .ok()?;
    runtime.block_on(async {
        let client = reqwest::Client::builder().timeout(timeout).build().ok()?;
        let body: serde_json::Value = client
            .get(REGISTRY_URL)
            .header("accept", "application/json")
            .send()
            .await
            .ok()?
            .error_for_status()
            .ok()?
            .json()
            .await
            .ok()?;
        body.get("version")?.as_str().map(str::to_string)
    })
}

/// Cek paksa ke registry (mengabaikan umur cache), lalu simpan hasilnya.
/// Bila jaringan gagal, pakai cache apa pun umurnya sebagai cadangan.
pub fn refresh(data_dir: &Path, timeout: Duration) -> Option<String> {
    match fetch_latest(timeout) {
        Some(latest) => {
            store(data_dir, &latest);
            Some(latest)
        }
        None => cached_latest(data_dir),
    }
}

/// Versi dari cache apa pun umurnya; dipakai saat jaringan tidak boleh disentuh.
pub fn cached_latest(data_dir: &Path) -> Option<String> {
    cached(data_dir, u64::MAX)
}

/// Versi terbaru untuk ditampilkan saat startup: cache dulu, jaringan bila basi.
pub fn check(data_dir: &Path, timeout: Duration) -> Option<String> {
    if let Some(latest) = cached(data_dir, CACHE_TTL_SECS) {
        return Some(latest);
    }
    let latest = fetch_latest(timeout)?;
    store(data_dir, &latest);
    Some(latest)
}

/// Jalankan `npm install -g velanawa@latest`; output dikembalikan untuk laporan.
pub fn install_latest() -> Result<String, String> {
    let mut command = if cfg!(windows) {
        // `npm` di Windows hanya tersedia sebagai `npm.cmd`; butuh shell.
        let mut command = std::process::Command::new("cmd");
        command.args(["/C", "npm install -g velanawa@latest"]);
        command
    } else {
        let mut command = std::process::Command::new("npm");
        command.args(["install", "-g", "velanawa@latest"]);
        command
    };

    let output = command
        .output()
        .map_err(|error| format!("npm tidak dapat dijalankan: {error}"))?;

    let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
    if !output.status.success() {
        return Err(if stderr.is_empty() {
            "npm install gagal tanpa pesan".to_string()
        } else {
            stderr
        });
    }

    Ok(stderr)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versi_lebih_baru_dikenali() {
        assert!(is_newer("1.6.0", "1.5.1"));
        assert!(is_newer("1.5.10", "1.5.9"));
        assert!(!is_newer("1.5.1", "1.5.1"));
        assert!(!is_newer("1.4.9", "1.5.1"));
    }

    #[test]
    fn versi_aneh_bukan_update() {
        assert!(!is_newer("latest", "1.5.1"));
        assert!(!is_newer("1.6.0", ""));
        assert!(!is_newer("", ""));
    }

    #[test]
    fn cache_lama_tetap_bisa_dibaca_tanpa_jaringan() {
        let dir = std::env::temp_dir().join(format!("vlnw-update-lama-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();

        let stale = json!({ "latest": "9.9.8", "checkedAt": now_secs() - CACHE_TTL_SECS * 10 });
        std::fs::write(cache_path(&dir), stale.to_string()).unwrap();
        assert_eq!(cached_latest(&dir).as_deref(), Some("9.9.8"));

        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn cache_segar_dipakai_dan_yang_basi_diabaikan() {
        let dir = std::env::temp_dir().join(format!("vlnw-update-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();

        store(&dir, "9.9.9");
        assert_eq!(cached(&dir, CACHE_TTL_SECS).as_deref(), Some("9.9.9"));

        // Umur cache = TTL + 1 detik: harus dianggap basi.
        let stale = json!({ "latest": "9.9.9", "checkedAt": now_secs() - CACHE_TTL_SECS - 1 });
        std::fs::write(cache_path(&dir), stale.to_string()).unwrap();
        assert_eq!(cached(&dir, CACHE_TTL_SECS), None);

        std::fs::remove_file(cache_path(&dir)).ok();
        std::fs::remove_dir_all(&dir).ok();
    }
}
