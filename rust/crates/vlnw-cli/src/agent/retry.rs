// © 2026 Velanawa · Dibuat oleh Xavier · MIT License · VLNW-XVR-20261214

//! Retry terbatas untuk operasi tanpa efek samping.
//!
//! Paritas dengan `src/agent/retry.ts`: hanya error `retryable` yang diulang,
//! dengan backoff eksponensial dibatasi 5 detik. Agent loop hanya memakai ini
//! untuk request provider sebelum ada event yang diteruskan.

use std::time::Duration;

use tokio::sync::watch;

use crate::provider::errors::{Category, ProviderError};

pub const MAX_BACKOFF_MS: u64 = 5_000;

/// Backoff eksponensial sederhana dengan batas atas.
pub fn backoff_delay(attempt: u32, base_delay_ms: u64) -> u64 {
    let exponent = attempt.saturating_sub(1).min(20);
    (base_delay_ms.saturating_mul(1u64 << exponent)).min(MAX_BACKOFF_MS)
}

/// Jeda yang bisa dibatalkan.
///
/// Mengembalikan `None` bila dibatalkan (pemanggil memperlakukan sebagai
/// `cancelled`, sama seperti versi Node).
pub async fn delay(ms: u64, cancelled: &mut watch::Receiver<bool>) -> Option<()> {
    if *cancelled.borrow() {
        return None;
    }

    if ms == 0 {
        return Some(());
    }

    tokio::select! {
        result = tokio::time::sleep(Duration::from_millis(ms)) => {
            let _ = result;
            Some(())
        }
        _ = cancelled.changed() => None,
    }
}

/// Kategori yang aman diulang tanpa risiko efek samping ganda.
pub fn should_retry(error: &ProviderError) -> bool {
    matches!(
        error.category,
        Category::Network | Category::Timeout | Category::RateLimited | Category::ServerError
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn backoff_berlipat_dan_dibatasi() {
        assert_eq!(backoff_delay(1, 250), 250);
        assert_eq!(backoff_delay(2, 250), 500);
        assert_eq!(backoff_delay(3, 250), 1_000);
        assert_eq!(backoff_delay(10, 250), MAX_BACKOFF_MS);
    }

    #[tokio::test]
    async fn delay_selesai_normal() {
        let (_tx, mut rx) = watch::channel(false);
        assert_eq!(delay(1, &mut rx).await, Some(()));
    }

    #[tokio::test]
    async fn delay_berhenti_saat_dibatalkan() {
        let (tx, mut rx) = watch::channel(false);
        tx.send(true).unwrap();
        assert_eq!(delay(10_000, &mut rx).await, None);
    }

    #[test]
    fn hanya_kategori_sementara_yang_diulang() {
        let network = ProviderError::new(Category::Network, "x");
        let auth = ProviderError::new(Category::Authentication, "x");
        assert!(should_retry(&network));
        assert!(!should_retry(&auth));
    }
}
