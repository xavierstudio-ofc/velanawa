// © 2026 Velanawa · Dibuat oleh Xavier · MIT License · VLNW-XVR-20261214

//! Referensi secret: hanya nama variabel, tidak pernah nilainya.
//!
//! Paritas dengan `src/provider/secret.ts`. Nilai secret dibaca dari
//! environment tepat saat dipakai, tidak pernah ditulis ke config, session,
//! atau log.

use crate::provider::errors::{Category, ProviderError};

pub const SECRET_REF_PREFIX: &str = "env:";

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SecretRef {
    Env(String),
    None,
}

fn valid_env_name(name: &str) -> bool {
    let mut characters = name.chars();
    match characters.next() {
        Some(first) if first.is_ascii_alphabetic() || first == '_' => {}
        _ => return false,
    }

    characters.all(|character| character.is_ascii_alphanumeric() || character == '_')
}

pub fn parse_secret_ref(reference: &str) -> Result<SecretRef, ProviderError> {
    if reference.trim().is_empty() {
        return Ok(SecretRef::None);
    }

    let Some(name) = reference.strip_prefix(SECRET_REF_PREFIX) else {
        return Err(ProviderError::new(
            Category::InvalidConfiguration,
            format!("Referensi secret harus berformat {SECRET_REF_PREFIX}NAMA_VARIABEL."),
        ));
    };

    if !valid_env_name(name) {
        return Err(ProviderError::new(
            Category::InvalidConfiguration,
            format!(
                "Nama variabel pada referensi secret tidak valid: {}.",
                if name.is_empty() { "(kosong)" } else { name }
            ),
        ));
    }

    Ok(SecretRef::Env(name.to_string()))
}

/// Mengambil nilai secret dari environment pada saat dipakai.
pub fn resolve_secret(
    reference: &str,
    lookup: impl Fn(&str) -> Option<String>,
) -> Result<String, ProviderError> {
    let parsed = parse_secret_ref(reference)?;
    let name = match parsed {
        SecretRef::None => return Ok(String::new()),
        SecretRef::Env(name) => name,
    };

    let value = lookup(&name).unwrap_or_default();
    let trimmed = value.trim();
    if trimmed.is_empty() {
        return Err(ProviderError::new(
            Category::SecretUnavailable,
            format!("Secret tidak tersedia: variabel {name} belum diset."),
        ));
    }

    // Secret dipakai langsung sebagai header; CRLF akan menjadi header injection.
    if trimmed.contains('\r') || trimmed.contains('\n') {
        return Err(ProviderError::new(
            Category::InvalidConfiguration,
            format!("Nilai secret {name} mengandung baris baru dan ditolak."),
        ));
    }

    Ok(trimmed.to_string())
}

/// Membuat referensi secret untuk nama variabel yang sudah valid.
pub fn env_secret_ref(name: &str) -> Result<String, ProviderError> {
    if !valid_env_name(name) {
        return Err(ProviderError::new(
            Category::InvalidConfiguration,
            format!("Nama variabel lingkungan tidak valid: {name}"),
        ));
    }

    Ok(format!("{SECRET_REF_PREFIX}{name}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    fn env(pairs: &[(&str, &str)]) -> HashMap<String, String> {
        pairs
            .iter()
            .map(|(key, value)| ((*key).to_string(), (*value).to_string()))
            .collect()
    }

    #[test]
    fn referensi_kosong_berarti_tanpa_auth() {
        assert_eq!(parse_secret_ref("").unwrap(), SecretRef::None);
        assert_eq!(parse_secret_ref("   ").unwrap(), SecretRef::None);
    }

    #[test]
    fn plaintext_ditolak() {
        assert!(parse_secret_ref("sk-rahasia").is_err());
    }

    #[test]
    fn nama_variabel_tidak_valid_ditolak() {
        assert!(parse_secret_ref("env:1abc").is_err());
        assert!(parse_secret_ref("env:").is_err());
        assert!(parse_secret_ref("env:A-B").is_err());
    }

    #[test]
    fn secret_dibaca_dari_environment() {
        let map = env(&[("KUNCI", " nilai ")]);
        let value = resolve_secret("env:KUNCI", |name| map.get(name).cloned()).unwrap();
        assert_eq!(value, "nilai");
    }

    #[test]
    fn secret_hilang_dilaporkan() {
        let error = resolve_secret("env:TIDAK_ADA", |_| None).unwrap_err();
        assert_eq!(error.category, Category::SecretUnavailable);
    }

    #[test]
    fn secret_dengan_baris_baru_ditolak() {
        let error = resolve_secret("env:KUNCI", |_| Some("a\r\nb".into())).unwrap_err();
        assert_eq!(error.category, Category::InvalidConfiguration);
    }

    #[test]
    fn env_secret_ref_memvalidasi_nama() {
        assert_eq!(
            env_secret_ref("OPENAI_API_KEY").unwrap(),
            "env:OPENAI_API_KEY"
        );
        assert!(env_secret_ref("9salah").is_err());
    }
}
