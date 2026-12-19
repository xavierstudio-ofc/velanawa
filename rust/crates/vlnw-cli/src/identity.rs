// © 2026 Velanawa · Dibuat oleh Xavier · MIT License · VLNW-XVR-20261214

//! Identitas produk. Literal di sini wajib sama dengan `src/shared/identity.ts`;
//! notice kepemilikan tidak boleh diubah atau dihapus.

pub const PRODUCT_NAME: &str = "Velanawa";
pub const EXECUTABLE_NAME: &str = "velanawa";
pub const OWNER_NAME: &str = "Xavier";
pub const LICENSE_ID: &str = "VLNW-XVR-20261214";

pub const COPYRIGHT_NOTICE: &str =
    "© 2026 Velanawa · Dibuat oleh Xavier · MIT License · VLNW-XVR-20261214";

pub const OWNER_NOTICE: &str = "© Velanawa · Dibuat oleh Xavier";

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn notice_wajib_utuh() {
        assert!(COPYRIGHT_NOTICE.contains("Dibuat oleh Xavier"));
        assert!(COPYRIGHT_NOTICE.ends_with(LICENSE_ID));
        assert!(OWNER_NOTICE.starts_with('©'));
    }
}
