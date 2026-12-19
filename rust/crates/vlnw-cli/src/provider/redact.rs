// © 2026 Velanawa · Dibuat oleh Xavier · MIT License · VLNW-XVR-20261214

//! Redaksi secret sebelum teks keluar ke layar atau log.
//!
//! Paritas dengan `src/provider/redact.ts`. Redaksi berbasis pola tetap
//! diperlukan karena nilai secret bisa bocor di body respons server yang tidak
//! pernah kita lihat lebih dulu.

use std::sync::OnceLock;

use regex::Regex;

pub const REDACTION_PLACEHOLDER: &str = "[REDACTED]";

struct Patterns {
    /// Pola dengan satu grup prefix yang dipertahankan.
    keyed: Vec<Regex>,
    /// Pola yang diganti seluruhnya.
    whole: Vec<Regex>,
}

fn patterns() -> &'static Patterns {
    static PATTERNS: OnceLock<Patterns> = OnceLock::new();
    PATTERNS.get_or_init(|| Patterns {
        keyed: vec![
            // ("api_key": "..."), authorization: ..., access_token=...
            Regex::new(r#"(?i)("?(?:api[_-]?key|authorization|x-api-key|access[_-]?token|secret)"?\s*[:=]\s*"?)([^"\s,}]+)"#)
                .expect("pola redaksi valid"),
        ],
        whole: vec![
            Regex::new(r"\b(?:sk|pk|rk|sk-ant|sk-proj)-[A-Za-z0-9_-]{8,}\b").expect("valid"),
            Regex::new(r"\b(?:ghp|gho|ghu|ghs|ghr|glpat|npm|pypi|xox[abp])[-_][A-Za-z0-9_-]{8,}\b")
                .expect("valid"),
            Regex::new(r"\b(?:AKIA|ASIA|AIza)[A-Za-z0-9_-]{10,}\b").expect("valid"),
            Regex::new(r"(?i)\bBearer\s+[A-Za-z0-9._~+/=-]{4,}").expect("valid"),
            Regex::new(r"\beyJ[A-Za-z0-9_-]{8,}\.[A-Za-z0-9_-]{4,}\.[A-Za-z0-9_-]{4,}\b")
                .expect("valid"),
            Regex::new(r"-----BEGIN [A-Z ]*PRIVATE KEY-----[\s\S]*?-----END [A-Z ]*PRIVATE KEY-----")
                .expect("valid"),
            Regex::new(r"(?i)\b[a-z][a-z0-9+.-]*://[^/\s:@]+:[^/\s@]+@").expect("valid"),
        ],
    })
}

/// Menghapus secret yang diketahui maupun yang berbentuk umum dari teks.
pub fn redact(text: &str, secrets: &[String]) -> String {
    let mut output = text.to_string();

    for secret in secrets {
        if secret.len() >= 4 {
            output = output.replace(secret.as_str(), REDACTION_PLACEHOLDER);
        }
    }

    let patterns = patterns();
    for pattern in &patterns.keyed {
        output = pattern
            .replace_all(&output, |captures: &regex::Captures<'_>| {
                format!(
                    "{}{REDACTION_PLACEHOLDER}",
                    captures.get(1).map_or("", |group| group.as_str())
                )
            })
            .to_string();
    }

    for pattern in &patterns.whole {
        output = pattern
            .replace_all(&output, REDACTION_PLACEHOLDER)
            .to_string();
    }

    output
}

/// Memotong teks agar error tidak membawa payload besar.
pub fn truncate(text: &str, max_length: usize) -> String {
    if text.chars().count() <= max_length {
        return text.to_string();
    }

    let mut cut: String = text.chars().take(max_length).collect();
    cut.push_str("… (dipotong)");
    cut
}

/// Redactor dengan daftar secret yang diketahui, dipakai berulang per request.
#[derive(Debug, Default, Clone)]
pub struct Redactor {
    secrets: Vec<String>,
}

impl Redactor {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn add_secret(&mut self, secret: &str) {
        if secret.len() >= 4 && !self.secrets.iter().any(|known| known == secret) {
            self.secrets.push(secret.to_string());
        }
    }

    pub fn redact(&self, text: &str) -> String {
        redact(text, &self.secrets)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn secret_dikenal_diganti() {
        let secrets = vec!["rahasia-panjang".to_string()];
        assert_eq!(
            redact("nilai: rahasia-panjang!", &secrets),
            "nilai: [REDACTED]!"
        );
    }

    #[test]
    fn pola_token_umum_diganti() {
        assert!(redact("token sk-abcdefghij123456", &[]).contains(REDACTION_PLACEHOLDER));
        assert!(redact("Authorization: Bearer abcdef123456", &[]).contains(REDACTION_PLACEHOLDER));
        assert!(redact("https://user:pass@contoh.com/v1", &[]).contains(REDACTION_PLACEHOLDER));
    }

    #[test]
    fn teks_biasa_tidak_diubah() {
        assert_eq!(redact("halo dunia", &[]), "halo dunia");
    }

    #[test]
    fn truncate_menandai_potongan() {
        assert_eq!(truncate("abc", 5), "abc");
        assert!(truncate("abcdefgh", 3).ends_with("(dipotong)"));
    }

    #[test]
    fn redactor_mengabaikan_secret_pendek() {
        let mut redactor = Redactor::new();
        redactor.add_secret("ab");
        assert_eq!(redactor.redact("ab"), "ab");
    }
}
