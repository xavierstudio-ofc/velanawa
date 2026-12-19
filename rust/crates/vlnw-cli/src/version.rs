// © 2026 Velanawa · Dibuat oleh Xavier · MIT License · VLNW-XVR-20261214

//! `velanawa --version` dan `--version --json`.
//!
//! Kunci JSON wajib sama dengan `src/cli/commands/version.ts` karena automasi
//! pengguna sudah memakainya.

use serde_json::{json, Value};

use crate::banner;
use crate::identity::{
    COPYRIGHT_NOTICE, EXECUTABLE_NAME, LICENSE_ID, OWNER_NAME, OWNER_NOTICE, PRODUCT_NAME,
};
use crate::output;
use crate::theme::{Color, Theme};

/// Versi biner; wajib sama dengan `package.json` dan `Cargo.toml`.
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

/// Data versi stabil untuk automasi.
pub fn version_payload() -> Value {
    json!({
        "product": PRODUCT_NAME,
        "version": VERSION,
        "executable": EXECUTABLE_NAME,
        "owner": OWNER_NAME,
        "licenseId": LICENSE_ID,
        "notice": OWNER_NOTICE,
        "copyright": COPYRIGHT_NOTICE,
    })
}

/// Mencetak banner lalu baris versi dan notice.
pub fn run(theme: &Theme, json_output: bool, columns: usize) -> i32 {
    if json_output {
        output::json(&version_payload());
        return 0;
    }

    for line in banner::render_banner(columns) {
        output::line(&theme.paint(Color::Primary, line));
    }

    output::line("");
    output::line(&theme.bold(&format!("{PRODUCT_NAME} {VERSION}")));
    output::line(&format!("{OWNER_NOTICE} · MIT License · {LICENSE_ID}"));
    0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn payload_memuat_kunci_stabil() {
        let payload = version_payload();
        for key in [
            "product",
            "version",
            "executable",
            "owner",
            "licenseId",
            "notice",
            "copyright",
        ] {
            assert!(payload.get(key).is_some(), "kunci hilang: {key}");
        }

        assert_eq!(payload["product"], "Velanawa");
        assert_eq!(payload["executable"], "velanawa");
        assert_eq!(payload["owner"], "Xavier");
        assert_eq!(payload["licenseId"], "VLNW-XVR-20261214");
    }

    #[test]
    fn versi_sama_dengan_manifest() {
        assert_eq!(VERSION, env!("CARGO_PKG_VERSION"));
        assert!(VERSION.split('.').count() >= 3);
    }
}
