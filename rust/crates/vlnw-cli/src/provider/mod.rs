// © 2026 Velanawa · Dibuat oleh Xavier · MIT License · VLNW-XVR-20261214

//! Tipe permintaan/event yang dinormalisasi lintas protokol.
//!
//! Paritas dengan `src/provider/types.ts`: bentuk JSON body, nama event, dan
//! alasan berhenti harus sama supaya agent loop yang diporting nanti tidak
//! perlu tahu protokol mana yang dipakai.

use std::collections::BTreeMap;

use serde_json::Value;

pub mod anthropic;
pub mod errors;
pub mod http;
pub mod openai;
pub mod presets;
pub mod redact;
pub mod registry;
pub mod secret;
pub mod sse;
pub mod url_policy;

use crate::config::ProviderConfig;
use crate::provider::errors::ProviderError;
use crate::provider::http::DEFAULT_MAX_BYTES;
use crate::provider::secret::resolve_secret;
use crate::provider::url_policy::UrlPolicyOptions;

/// Konteks adapter: endpoint, secret yang sudah di-resolve, dan kebijakan URL.
///
/// Secret dibaca dari environment saat konteks dibuat, lalu hanya hidup di
/// memori proses ini.
#[derive(Debug, Clone)]
pub struct AdapterContext {
    pub base_url: String,
    pub api_key: String,
    pub headers: BTreeMap<String, String>,
    pub timeout_ms: u64,
    pub policy: UrlPolicyOptions,
    pub max_response_bytes: usize,
}

impl AdapterContext {
    pub fn from_provider(provider: &ProviderConfig) -> Result<Self, ProviderError> {
        Ok(Self {
            base_url: provider.base_url.clone(),
            api_key: resolve_secret(&provider.api_key_ref, |name| std::env::var(name).ok())?,
            headers: provider.headers.clone(),
            timeout_ms: provider.timeout_ms,
            policy: UrlPolicyOptions {
                allow_insecure_http: provider.allow_insecure_http,
                allow_private_network: provider.allow_private_network,
            },
            max_response_bytes: DEFAULT_MAX_BYTES,
        })
    }

    /// Header untuk protokol OpenAI-compatible.
    ///
    /// Header kustom tidak pernah boleh menimpa auth Velanawa.
    pub fn openai_headers(&self) -> BTreeMap<String, String> {
        let mut headers = BTreeMap::new();
        headers.insert("content-type".into(), "application/json".into());
        headers.insert("accept".into(), "application/json".into());

        if !self.api_key.is_empty() {
            headers.insert("authorization".into(), format!("Bearer {}", self.api_key));
        }

        self.custom_headers(
            &mut headers,
            &["authorization", "x-api-key", "anthropic-version"],
        );
        headers
    }

    /// Header untuk protokol Anthropic Messages; `x-api-key`, bukan Bearer.
    pub fn anthropic_headers(&self) -> BTreeMap<String, String> {
        let mut headers = BTreeMap::new();
        headers.insert("content-type".into(), "application/json".into());
        headers.insert("accept".into(), "application/json".into());
        headers.insert(
            "anthropic-version".into(),
            anthropic::DEFAULT_ANTHROPIC_VERSION.into(),
        );

        self.custom_headers(
            &mut headers,
            &["authorization", "x-api-key", "anthropic-version"],
        );

        if !self.api_key.is_empty() {
            headers.insert("x-api-key".into(), self.api_key.clone());
        }

        headers
    }

    fn custom_headers(&self, headers: &mut BTreeMap<String, String>, reserved: &[&str]) {
        for (name, value) in &self.headers {
            let lower = name.to_ascii_lowercase();
            if reserved.contains(&lower.as_str()) {
                continue;
            }
            headers.insert(lower, value.clone());
        }
    }
}

/// Adapter yang dipilih dari `Protocol` pada provider.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Adapter {
    OpenAi,
    Anthropic,
}

impl Adapter {
    pub fn for_protocol(protocol: crate::config::Protocol) -> Self {
        match protocol {
            crate::config::Protocol::OpenAiChat => Self::OpenAi,
            crate::config::Protocol::AnthropicMessages => Self::Anthropic,
        }
    }
}

/// `System`/`Assistant`/`Tool` baru dipakai agent loop (F3).
#[allow(dead_code)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Role {
    System,
    User,
    Assistant,
    Tool,
}

impl Role {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::System => "system",
            Self::User => "user",
            Self::Assistant => "assistant",
            Self::Tool => "tool",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToolCall {
    pub id: String,
    pub name: String,
    /// Argumen JSON mentah dari provider.
    pub arguments: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Message {
    pub role: Role,
    pub content: String,
    pub tool_call_id: Option<String>,
    pub tool_calls: Vec<ToolCall>,
}

impl Message {
    pub fn user(content: impl Into<String>) -> Self {
        Self {
            role: Role::User,
            content: content.into(),
            tool_call_id: None,
            tool_calls: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToolSpec {
    pub name: String,
    pub description: String,
    pub input_schema: Value,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Request {
    pub model: String,
    pub system: Option<String>,
    pub messages: Vec<Message>,
    pub tools: Vec<ToolSpec>,
    pub max_tokens: Option<u64>,
    pub temperature: Option<f64>,
    /// Default `true`; `false` memakai respons JSON tunggal.
    pub stream: bool,
}

impl Request {
    pub fn new(model: impl Into<String>, messages: Vec<Message>) -> Self {
        Self {
            model: model.into(),
            system: None,
            messages,
            tools: Vec::new(),
            max_tokens: None,
            temperature: None,
            stream: true,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StopReason {
    Stop,
    Length,
    ToolCalls,
    ContentFilter,
    Unknown,
}

impl StopReason {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Stop => "stop",
            Self::Length => "length",
            Self::ToolCalls => "tool_calls",
            Self::ContentFilter => "content_filter",
            Self::Unknown => "unknown",
        }
    }

    /// Pemetaan lintas protokol; nilai tak dikenal menjadi `unknown`.
    pub fn parse(reason: &str) -> Self {
        match reason {
            "stop" | "end_turn" | "stop_sequence" | "pause_turn" => Self::Stop,
            "length" | "max_tokens" => Self::Length,
            "tool_calls" | "tool_use" => Self::ToolCalls,
            "content_filter" | "refusal" => Self::ContentFilter,
            _ => Self::Unknown,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum Event {
    MessageStart {
        model: String,
    },
    TextDelta {
        text: String,
    },
    ToolCallStart {
        id: String,
        name: String,
    },
    ToolCallDelta {
        id: String,
        arguments_delta: String,
    },
    ToolCallEnd {
        id: String,
        name: String,
        arguments: String,
        /// `None` bila argumen bukan JSON objek; runtime wajib menolak eksekusi.
        parsed_arguments: Option<Value>,
    },
    Usage {
        input_tokens: Option<u64>,
        output_tokens: Option<u64>,
    },
    /// Kesalahan yang harus terlihat oleh agent loop, bukan menghentikan stream.
    /// Saat ini hanya argumen tool yang rusak (`malformed_tool_call`).
    ProviderError {
        category: crate::provider::errors::Category,
        message: String,
        retryable: bool,
    },
    MessageEnd {
        stop_reason: StopReason,
    },
}

/// Akumulator tool call per indeks (dipakai kedua protokol).
#[derive(Debug, Default)]
pub struct Calls {
    entries: BTreeMap<u64, ToolCall>,
}

impl Calls {
    /// Mengembalikan `true` bila tool call baru (perlu event `start`).
    pub fn touch(&mut self, index: u64, id: &str, name: &str) -> bool {
        if self.entries.contains_key(&index) {
            return false;
        }

        self.entries.insert(
            index,
            ToolCall {
                id: id.to_string(),
                name: name.to_string(),
                arguments: String::new(),
            },
        );
        true
    }

    pub fn get(&mut self, index: u64) -> Option<&mut ToolCall> {
        self.entries.get_mut(&index)
    }

    pub fn finish(self) -> Vec<Event> {
        self.entries
            .into_values()
            .map(|call| Event::ToolCallEnd {
                parsed_arguments: parse_arguments(&call.arguments),
                id: call.id,
                name: call.name,
                arguments: call.arguments,
            })
            .collect()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
}

/// Argumen tool: kosong berarti `{}`; bukan objek berarti `None`.
pub fn parse_arguments(raw: &str) -> Option<Value> {
    if raw.trim().is_empty() {
        return Some(Value::Object(Default::default()));
    }

    match serde_json::from_str::<Value>(raw) {
        Ok(value @ Value::Object(_)) => Some(value),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn stop_reason_lintas_protokol() {
        assert_eq!(StopReason::parse("end_turn"), StopReason::Stop);
        assert_eq!(StopReason::parse("max_tokens"), StopReason::Length);
        assert_eq!(StopReason::parse("tool_use"), StopReason::ToolCalls);
        assert_eq!(StopReason::parse("aneh"), StopReason::Unknown);
    }

    #[test]
    fn argumen_kosong_berarti_objek_kosong() {
        assert_eq!(parse_arguments("  "), Some(json!({})));
    }

    #[test]
    fn argumen_bukan_objek_ditolak() {
        assert_eq!(parse_arguments("[1,2]"), None);
        assert_eq!(parse_arguments("{rusak"), None);
    }

    #[test]
    fn akumulator_menyelesaikan_tool_call() {
        let mut calls = Calls::default();
        assert!(calls.touch(0, "call_1", "read_file"));
        assert!(!calls.touch(0, "call_1", "read_file"));
        if let Some(call) = calls.get(0) {
            call.arguments.push_str("{\"path\":\"a\"}");
        }

        match calls.finish().pop() {
            Some(Event::ToolCallEnd {
                name,
                parsed_arguments,
                ..
            }) => {
                assert_eq!(name, "read_file");
                assert_eq!(parsed_arguments, Some(json!({ "path": "a" })));
            }
            other => panic!("event tak terduga: {other:?}"),
        }
    }
}
