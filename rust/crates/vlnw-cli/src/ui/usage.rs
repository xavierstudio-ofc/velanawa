// © 2026 Velanawa · Dibuat oleh Xavier · MIT License · VLNW-XVR-20261214

//! Tampilan penggunaan token.
//!
//! Angka hanya ditampilkan bila provider benar-benar mengirim `usage`; tidak
//! ada estimasi yang diklaim sebagai angka nyata (paritas `src/cli/ui/usage.ts`).

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct UsageSummary {
    pub input_tokens: Option<u64>,
    pub output_tokens: Option<u64>,
}

/// Format satu baris "usage" yang jujur tentang sumber angkanya.
pub fn format_usage(usage: Option<UsageSummary>) -> String {
    match usage {
        None => "usage tidak dilaporkan provider".to_string(),
        Some(usage) => format!(
            "usage {} masuk / {} keluar (dari provider)",
            usage
                .input_tokens
                .map(|value| value.to_string())
                .unwrap_or_else(|| "?".to_string()),
            usage
                .output_tokens
                .map(|value| value.to_string())
                .unwrap_or_else(|| "?".to_string())
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tanpa_usage_dinyatakan_jujur() {
        assert_eq!(format_usage(None), "usage tidak dilaporkan provider");
    }

    #[test]
    fn angka_hilang_menjadi_tanya() {
        let usage = UsageSummary {
            input_tokens: Some(10),
            output_tokens: None,
        };
        assert_eq!(
            format_usage(Some(usage)),
            "usage 10 masuk / ? keluar (dari provider)"
        );
    }
}
