// © 2026 Velanawa · Dibuat oleh Xavier · MIT License · VLNW-XVR-20261214

//! Error CLI dengan kode stabil.
//!
//! Kode (`ERR_*`) dipakai skrip dan `--json`; pesan dipakai manusia. Keduanya
//! tidak boleh berubah tanpa alasan, karena pengguna sudah memeriksanya.

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VelanawaError {
    pub code: &'static str,
    pub message: String,
}

impl VelanawaError {
    pub fn new(code: &'static str, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
        }
    }
}

impl std::fmt::Display for VelanawaError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(formatter, "{}", self.message)
    }
}

impl std::error::Error for VelanawaError {}

pub type Result<T> = std::result::Result<T, VelanawaError>;
