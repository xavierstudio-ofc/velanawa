// © 2026 Velanawa · Dibuat oleh Xavier · MIT License · VLNW-XVR-20261214

//! Error provider dengan kategori stabil.
//!
//! Paritas dengan `src/provider/errors.ts`. Kategori menentukan boleh-tidaknya
//! fallback: hanya `network`, `timeout`, `rate_limited`, dan `server_error`
//! yang aman diulang; auth dan validasi tidak pernah.

use crate::errors::VelanawaError;

/// `Cancelled`/`Unsupported` dipakai saat user membatalkan atau protokol tidak
/// mendukung fitur tertentu (F3/F6).
#[allow(dead_code)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Category {
    Network,
    Tls,
    Timeout,
    Cancelled,
    BadRequest,
    Authentication,
    Forbidden,
    NotFound,
    PayloadTooLarge,
    RateLimited,
    ServerError,
    MalformedResponse,
    StreamInterrupted,
    ResponseTooLarge,
    Unsupported,
    MalformedToolCall,
    SecretUnavailable,
    InvalidConfiguration,
}

impl Category {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Network => "network",
            Self::Tls => "tls",
            Self::Timeout => "timeout",
            Self::Cancelled => "cancelled",
            Self::BadRequest => "bad_request",
            Self::Authentication => "authentication",
            Self::Forbidden => "forbidden",
            Self::NotFound => "not_found",
            Self::PayloadTooLarge => "payload_too_large",
            Self::RateLimited => "rate_limited",
            Self::ServerError => "server_error",
            Self::MalformedResponse => "malformed_response",
            Self::StreamInterrupted => "stream_interrupted",
            Self::ResponseTooLarge => "response_too_large",
            Self::Unsupported => "unsupported",
            Self::MalformedToolCall => "malformed_tool_call",
            Self::SecretUnavailable => "secret_unavailable",
            Self::InvalidConfiguration => "invalid_configuration",
        }
    }

    /// Pesan manusia; sengaja tetap sama dengan versi Node.
    pub fn describe(self) -> &'static str {
        match self {
            Self::Network => "Gagal terhubung ke endpoint (DNS/jaringan).",
            Self::Tls => "TLS gagal; periksa sertifikat endpoint.",
            Self::Timeout => "Permintaan melewati batas waktu.",
            Self::Cancelled => "Permintaan dibatalkan.",
            Self::BadRequest => "Permintaan ditolak endpoint (400).",
            Self::Authentication => "Autentikasi gagal; periksa referensi secret.",
            Self::Forbidden => "Akses ditolak endpoint (403).",
            Self::NotFound => "Endpoint atau model tidak ditemukan (404).",
            Self::PayloadTooLarge => "Payload terlalu besar untuk endpoint (413).",
            Self::RateLimited => "Rate limit tercapai (429).",
            Self::ServerError => "Endpoint mengalami error server (5xx).",
            Self::MalformedResponse => "Respons endpoint tidak sesuai protokol.",
            Self::StreamInterrupted => "Stream terputus sebelum selesai.",
            Self::ResponseTooLarge => "Respons melebihi batas ukuran yang diizinkan.",
            Self::Unsupported => "Fitur tidak didukung endpoint ini.",
            Self::MalformedToolCall => "Tool call dari model rusak dan tidak boleh dijalankan.",
            Self::SecretUnavailable => "Referensi secret tidak dapat diselesaikan.",
            Self::InvalidConfiguration => "Konfigurasi provider tidak valid.",
        }
    }

    /// Hanya kategori ini yang boleh memicu fallback (dipakai routing F3).
    #[allow(dead_code)]
    pub fn retryable(self) -> bool {
        matches!(
            self,
            Self::Network | Self::Timeout | Self::RateLimited | Self::ServerError
        )
    }

    fn code(self) -> &'static str {
        match self {
            Self::Network => "ERR_PROVIDER_NETWORK",
            Self::Tls => "ERR_PROVIDER_TLS",
            Self::Timeout => "ERR_PROVIDER_TIMEOUT",
            Self::Cancelled => "ERR_PROVIDER_CANCELLED",
            Self::BadRequest => "ERR_PROVIDER_BAD_REQUEST",
            Self::Authentication => "ERR_PROVIDER_AUTHENTICATION",
            Self::Forbidden => "ERR_PROVIDER_FORBIDDEN",
            Self::NotFound => "ERR_PROVIDER_NOT_FOUND",
            Self::PayloadTooLarge => "ERR_PROVIDER_PAYLOAD_TOO_LARGE",
            Self::RateLimited => "ERR_PROVIDER_RATE_LIMITED",
            Self::ServerError => "ERR_PROVIDER_SERVER_ERROR",
            Self::MalformedResponse => "ERR_PROVIDER_MALFORMED_RESPONSE",
            Self::StreamInterrupted => "ERR_PROVIDER_STREAM_INTERRUPTED",
            Self::ResponseTooLarge => "ERR_PROVIDER_RESPONSE_TOO_LARGE",
            Self::Unsupported => "ERR_PROVIDER_UNSUPPORTED",
            Self::MalformedToolCall => "ERR_PROVIDER_MALFORMED_TOOL_CALL",
            Self::SecretUnavailable => "ERR_PROVIDER_SECRET_MISSING",
            Self::InvalidConfiguration => "ERR_PROVIDER_CONFIG_INVALID",
        }
    }
}

#[derive(Debug, Clone)]
pub struct ProviderError {
    pub category: Category,
    pub message: String,
    /// Status HTTP; dibaca agent loop untuk cooldown 429 (F3).
    #[allow(dead_code)]
    pub status: Option<u16>,
}

impl ProviderError {
    pub fn new(category: Category, message: impl Into<String>) -> Self {
        Self {
            category,
            message: message.into(),
            status: None,
        }
    }

    pub fn with_status(category: Category, status: u16, message: impl Into<String>) -> Self {
        Self {
            category,
            message: message.into(),
            status: Some(status),
        }
    }

    /// Satu baris siap tampil: `<kategori>: <pesan>`.
    #[allow(dead_code)]
    pub fn display(&self) -> String {
        format!("{}: {}", self.category.as_str(), self.message)
    }

    pub fn into_velanawa(self) -> VelanawaError {
        VelanawaError::new(self.category.code(), self.message)
    }
}

impl std::fmt::Display for ProviderError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(formatter, "{}: {}", self.category.as_str(), self.message)
    }
}

impl std::error::Error for ProviderError {}

impl From<ProviderError> for VelanawaError {
    fn from(error: ProviderError) -> Self {
        Self::new(error.category.code(), error.message)
    }
}

/// Memetakan status HTTP ke kategori; dipakai kedua adapter.
pub fn classify_status(status: u16) -> Category {
    match status {
        400 | 422 => Category::BadRequest,
        401 => Category::Authentication,
        403 => Category::Forbidden,
        404 => Category::NotFound,
        413 => Category::PayloadTooLarge,
        429 => Category::RateLimited,
        status if status >= 500 => Category::ServerError,
        300..=399 => Category::BadRequest,
        _ => Category::BadRequest,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hanya_kategori_sementara_yang_retryable() {
        assert!(Category::Network.retryable());
        assert!(Category::RateLimited.retryable());
        assert!(Category::ServerError.retryable());
        assert!(!Category::Authentication.retryable());
        assert!(!Category::BadRequest.retryable());
        assert!(!Category::Cancelled.retryable());
    }

    #[test]
    fn status_dipetakan_ke_kategori() {
        assert_eq!(classify_status(401), Category::Authentication);
        assert_eq!(classify_status(429), Category::RateLimited);
        assert_eq!(classify_status(503), Category::ServerError);
        assert_eq!(classify_status(418), Category::BadRequest);
    }
}
