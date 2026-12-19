// © 2026 Velanawa · Dibuat oleh Xavier · MIT License · VLNW-XVR-20261214

//! Model `config.json` dan validasinya.
//!
//! Paritas dengan `src/provider/schema.ts`: bentuk JSON, nilai default, dan
//! pesan validasi harus cocok supaya file yang ditulis versi Node bisa dibaca
//! versi Rust dan sebaliknya. Field yang tidak dikenal ditolak (strict), karena
//! field baru yang hilang lebih berbahaya daripada error yang jelas.

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::errors::{Result, VelanawaError};
use crate::provider::url_policy::{validate_base_url, UrlPolicyOptions};

pub const CONFIG_SCHEMA_VERSION: u64 = 1;
pub const CONFIG_FILE_NAME: &str = "config.json";
pub const DEFAULT_RATE_LIMIT_COOLDOWN_MS: u64 = 30_000;

/// Header yang tidak boleh diatur pengguna karena membawa secret/protokol.
pub const RESERVED_HEADERS: [&str; 12] = [
    "authorization",
    "proxy-authorization",
    "x-api-key",
    "cookie",
    "host",
    "content-length",
    "connection",
    "transfer-encoding",
    "upgrade",
    "te",
    "trailer",
    "expect",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Protocol {
    #[serde(rename = "openai-chat")]
    OpenAiChat,
    #[serde(rename = "anthropic-messages")]
    AnthropicMessages,
}

impl Protocol {
    // Dipakai F2 (provider list/inspect); belum ada pemanggil di F1.
    #[allow(dead_code)]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::OpenAiChat => "openai-chat",
            Self::AnthropicMessages => "anthropic-messages",
        }
    }

    #[allow(dead_code)]
    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "openai-chat" => Some(Self::OpenAiChat),
            "anthropic-messages" => Some(Self::AnthropicMessages),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ModelConfig {
    pub id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub context_window: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_output_tokens: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub capabilities: Option<Vec<String>>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ProviderConfig {
    pub id: String,
    pub name: String,
    pub protocol: Protocol,
    pub base_url: String,
    /// Referensi secret (`env:NAMA`), atau kosong untuk endpoint tanpa auth.
    pub api_key_ref: String,
    #[serde(default)]
    pub headers: std::collections::BTreeMap<String, String>,
    pub timeout_ms: u64,
    #[serde(default)]
    pub models: Vec<ModelConfig>,
    #[serde(default = "default_true")]
    pub enabled: bool,
    #[serde(default)]
    pub allow_insecure_http: bool,
    #[serde(default)]
    pub allow_private_network: bool,
}

fn default_true() -> bool {
    true
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct DefaultModel {
    pub provider_id: String,
    pub model_id: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct FallbackEntry {
    pub provider_id: String,
    pub model_id: String,
    #[serde(default = "default_priority")]
    pub priority: u32,
}

fn default_priority() -> u32 {
    1
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct RoutingConfig {
    #[serde(default)]
    pub fallback: Vec<FallbackEntry>,
    #[serde(default = "default_cooldown")]
    pub rate_limit_cooldown_ms: u64,
}

fn default_cooldown() -> u64 {
    DEFAULT_RATE_LIMIT_COOLDOWN_MS
}

impl Default for RoutingConfig {
    fn default() -> Self {
        Self {
            fallback: Vec::new(),
            rate_limit_cooldown_ms: DEFAULT_RATE_LIMIT_COOLDOWN_MS,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct AppConfig {
    pub schema_version: u64,
    #[serde(default)]
    pub default_model: Option<DefaultModel>,
    #[serde(default)]
    pub providers: Vec<ProviderConfig>,
    #[serde(default)]
    pub routing: RoutingConfig,
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            schema_version: CONFIG_SCHEMA_VERSION,
            default_model: None,
            providers: Vec::new(),
            routing: RoutingConfig::default(),
        }
    }
}

fn issue(path: &str, message: impl std::fmt::Display) -> String {
    format!("{path}: {message}")
}

/// Teks tampilan tidak boleh membawa karakter kontrol/escape.
fn contains_control(text: &str) -> bool {
    text.chars()
        .any(|character| matches!(character, '\u{0}'..='\u{1f}' | '\u{7f}'..='\u{9f}'))
}

fn valid_provider_id(id: &str) -> bool {
    let mut characters = id.chars();
    match characters.next() {
        Some(first) if first.is_ascii_lowercase() || first.is_ascii_digit() => {}
        _ => return false,
    }

    id.len() <= 64
        && id.chars().all(|character| {
            character.is_ascii_lowercase()
                || character.is_ascii_digit()
                || character == '_'
                || character == '-'
        })
}

fn valid_env_name(name: &str) -> bool {
    let mut characters = name.chars();
    match characters.next() {
        Some(first) if first.is_ascii_alphabetic() || first == '_' => {}
        _ => return false,
    }

    characters.all(|character| character.is_ascii_alphanumeric() || character == '_')
}

fn valid_header_name(name: &str) -> bool {
    !name.is_empty()
        && name.chars().all(|character| {
            character.is_ascii_alphanumeric()
                || matches!(
                    character,
                    '!' | '#'
                        | '$'
                        | '%'
                        | '&'
                        | '\''
                        | '*'
                        | '+'
                        | '-'
                        | '.'
                        | '^'
                        | '_'
                        | '`'
                        | '|'
                        | '~'
                )
        })
}

fn validate_provider(base: &str, provider: &ProviderConfig) -> Vec<String> {
    let field = |key: &str| {
        if base.is_empty() {
            key.to_string()
        } else {
            format!("{base}.{key}")
        }
    };
    let mut issues = Vec::new();

    if !valid_provider_id(&provider.id) {
        issues.push(issue(
            &field("id"),
            "id provider harus huruf kecil, angka, - atau _",
        ));
    }

    if provider.name.is_empty() || provider.name.chars().count() > 120 {
        issues.push(issue(&field("name"), "nama provider wajib 1-120 karakter"));
    } else if contains_control(&provider.name) {
        issues.push(issue(
            &field("name"),
            "nama provider mengandung karakter kontrol",
        ));
    }

    if provider.base_url.is_empty() || provider.base_url.len() > 2048 {
        issues.push(issue(&field("baseUrl"), "baseUrl wajib 1-2048 karakter"));
    } else if let Err(error) = validate_base_url(
        &provider.base_url,
        UrlPolicyOptions {
            allow_insecure_http: provider.allow_insecure_http,
            allow_private_network: provider.allow_private_network,
        },
    ) {
        issues.push(issue(&field("baseUrl"), error.message));
    }

    let reference = provider.api_key_ref.trim();
    if !reference.is_empty() {
        match reference.strip_prefix("env:") {
            Some(name) if valid_env_name(name) => {}
            Some(name) => issues.push(issue(
                &field("apiKeyRef"),
                format!("Nama variabel pada referensi secret tidak valid: {name}."),
            )),
            None => issues.push(issue(
                &field("apiKeyRef"),
                "Referensi secret harus berformat env:NAMA_VARIABEL.",
            )),
        }
    }

    if !(1_000..=600_000).contains(&provider.timeout_ms) {
        issues.push(issue(&field("timeoutMs"), "di luar batas 1000-600000"));
    }

    for (name, value) in &provider.headers {
        if !valid_header_name(name) {
            issues.push(issue(
                &field(&format!("headers.{name}")),
                format!("nama header tidak valid: {name}"),
            ));
        }

        if RESERVED_HEADERS.contains(&name.to_ascii_lowercase().as_str()) {
            issues.push(issue(
                &field(&format!("headers.{name}")),
                format!("header {name} tidak boleh diatur; secret dikelola Velanawa"),
            ));
        }

        if value.contains('\r') || value.contains('\n') {
            issues.push(issue(
                &field(&format!("headers.{name}")),
                "nilai header tidak boleh berisi baris baru",
            ));
        }
    }

    for (model_index, model) in provider.models.iter().enumerate() {
        let model_base = field(&format!("models.{model_index}"));
        if model.id.is_empty() || model.id.chars().count() > 200 {
            issues.push(issue(
                &format!("{model_base}.id"),
                "model id wajib 1-200 karakter",
            ));
        } else if contains_control(&model.id) {
            issues.push(issue(
                &format!("{model_base}.id"),
                "model id mengandung karakter kontrol",
            ));
        }
    }

    issues
}

/// Validasi satu provider dengan path tanpa awalan `providers.N`.
///
/// Dipakai `Registry::add` supaya pesan error identik dengan versi Node
/// (`parseProviderConfig`); validasi file penuh tetap memakai [`validate`].
pub fn validate_provider_config(provider: &ProviderConfig) -> Vec<String> {
    validate_provider("", provider)
}

/// Daftar pesan validasi; kosong berarti konfigurasi sah.
pub fn validate(config: &AppConfig) -> Vec<String> {
    let mut issues = Vec::new();

    if config.schema_version != CONFIG_SCHEMA_VERSION {
        issues.push(issue(
            "schemaVersion",
            format!("harus {CONFIG_SCHEMA_VERSION}"),
        ));
    }

    for (index, provider) in config.providers.iter().enumerate() {
        issues.extend(validate_provider(&format!("providers.{index}"), provider));

        if config.providers[..index]
            .iter()
            .any(|other| other.id == provider.id)
        {
            issues.push(issue(
                &format!("providers.{index}.id"),
                format!("id provider duplikat: {}", provider.id),
            ));
        }

        for (model_index, model) in provider.models.iter().enumerate() {
            if provider.models[..model_index]
                .iter()
                .any(|other| other.id == model.id)
            {
                issues.push(issue(
                    &format!("providers.{index}.models.{model_index}.id"),
                    format!("model duplikat pada provider {}: {}", provider.id, model.id),
                ));
            }
        }
    }

    if let Some(default_model) = &config.default_model {
        if !config
            .providers
            .iter()
            .any(|provider| provider.id == default_model.provider_id)
        {
            issues.push(issue(
                "defaultModel.providerId",
                format!(
                    "defaultModel menunjuk provider yang tidak ada: {}",
                    default_model.provider_id
                ),
            ));
        }
    }

    for (index, entry) in config.routing.fallback.iter().enumerate() {
        let Some(provider) = config
            .providers
            .iter()
            .find(|candidate| candidate.id == entry.provider_id)
        else {
            issues.push(issue(
                &format!("routing.fallback.{index}.providerId"),
                format!(
                    "fallback menunjuk provider yang tidak ada: {}",
                    entry.provider_id
                ),
            ));
            continue;
        };

        if !provider.enabled {
            issues.push(issue(
                &format!("routing.fallback.{index}.providerId"),
                format!("fallback menunjuk provider nonaktif: {}", entry.provider_id),
            ));
        }

        if !provider
            .models
            .iter()
            .any(|model| model.id == entry.model_id)
        {
            issues.push(issue(
                &format!("routing.fallback.{index}.modelId"),
                format!(
                    "model tidak dikenal pada provider {}: {}",
                    entry.provider_id, entry.model_id
                ),
            ));
        }

        let key = format!("{}/{}", entry.provider_id, entry.model_id);
        if config.routing.fallback[..index]
            .iter()
            .any(|other| format!("{}/{}", other.provider_id, other.model_id) == key)
        {
            issues.push(issue(
                &format!("routing.fallback.{index}"),
                format!("fallback duplikat: {key}"),
            ));
        }
    }

    issues
}

/// Memvalidasi lalu mengubah JSON menjadi [`AppConfig`].
pub fn parse(value: Value) -> Result<AppConfig> {
    let config: AppConfig = serde_json::from_value(value).map_err(|error| {
        VelanawaError::new(
            "ERR_PROVIDER_CONFIG_INVALID",
            format!("Konfigurasi tidak valid: {error}"),
        )
    })?;

    let issues = validate(&config);
    if issues.is_empty() {
        return Ok(config);
    }

    Err(VelanawaError::new(
        "ERR_PROVIDER_CONFIG_INVALID",
        format!("Konfigurasi tidak valid: {}", issues.join("; ")),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_provider() -> ProviderConfig {
        ProviderConfig {
            id: "lokal".into(),
            name: "Lokal".into(),
            protocol: Protocol::OpenAiChat,
            base_url: "https://api.contoh.com/v1".into(),
            api_key_ref: "env:CONTOH_KEY".into(),
            headers: Default::default(),
            timeout_ms: 60_000,
            models: vec![ModelConfig {
                id: "model-a".into(),
                label: None,
                context_window: None,
                max_output_tokens: None,
                capabilities: None,
            }],
            enabled: true,
            allow_insecure_http: false,
            allow_private_network: false,
        }
    }

    #[test]
    fn default_config_sah() {
        assert!(validate(&AppConfig::default()).is_empty());
    }

    #[test]
    fn validasi_satu_provider_tanpa_awalan_indeks() {
        let mut provider = sample_provider();
        provider.base_url = "http://contoh.com/v1".into();

        // Sama seperti `parseProviderConfig` Node: path dimulai dari nama field.
        let issues = validate_provider_config(&provider);
        assert_eq!(issues.len(), 1);
        assert!(issues[0].starts_with("baseUrl: "), "{}", issues[0]);

        provider.headers.insert("Authorization".into(), "x".into());
        let issues = validate_provider_config(&provider);
        assert!(issues
            .iter()
            .any(|issue| issue.starts_with("headers.Authorization: ")));
    }

    #[test]
    fn round_trip_json_sama_bentuknya() {
        let config = AppConfig {
            providers: vec![sample_provider()],
            default_model: Some(DefaultModel {
                provider_id: "lokal".into(),
                model_id: "model-a".into(),
            }),
            ..AppConfig::default()
        };

        let text = serde_json::to_string_pretty(&config).unwrap();
        let back = parse(serde_json::from_str(&text).unwrap()).unwrap();
        assert_eq!(back, config);
        assert!(text.contains("\"schemaVersion\": 1"));
        assert!(text.contains("\"apiKeyRef\""));
    }

    #[test]
    fn field_tidak_dikenal_ditolak() {
        let value = serde_json::json!({
            "schemaVersion": 1,
            "defaultModel": null,
            "providers": [],
            "routing": { "fallback": [], "rateLimitCooldownMs": 30000 },
            "extra": true
        });
        assert!(parse(value).is_err());
    }

    #[test]
    fn header_reserved_ditolak() {
        let mut provider = sample_provider();
        provider
            .headers
            .insert("Authorization".into(), "Bearer x".into());
        let config = AppConfig {
            providers: vec![provider],
            ..AppConfig::default()
        };
        let issues = validate(&config);
        assert!(issues
            .iter()
            .any(|issue| issue.contains("tidak boleh diatur")));
    }

    #[test]
    fn secret_plaintext_ditolak() {
        let mut provider = sample_provider();
        provider.api_key_ref = "sk-rahasia".into();
        let config = AppConfig {
            providers: vec![provider],
            ..AppConfig::default()
        };
        assert!(!validate(&config).is_empty());
    }

    #[test]
    fn fallback_menunjuk_model_tak_dikenal_ditolak() {
        let config = AppConfig {
            providers: vec![sample_provider()],
            routing: RoutingConfig {
                fallback: vec![FallbackEntry {
                    provider_id: "lokal".into(),
                    model_id: "tidak-ada".into(),
                    priority: 1,
                }],
                rate_limit_cooldown_ms: DEFAULT_RATE_LIMIT_COOLDOWN_MS,
            },
            ..AppConfig::default()
        };
        let issues = validate(&config);
        assert!(issues
            .iter()
            .any(|issue| issue.contains("model tidak dikenal")));
    }
}
