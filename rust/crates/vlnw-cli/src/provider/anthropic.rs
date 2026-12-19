// © 2026 Velanawa · Dibuat oleh Xavier · MIT License · VLNW-XVR-20261214

//! Adapter Anthropic Messages.
//!
//! Paritas dengan `src/provider/adapters/anthropic.ts`: urutan blok, penggabungan
//! `tool_result` berurutan, dan pemetaan error `type` harus sama. Perbedaannya
//! hanya transport (reqwest).

use std::collections::BTreeMap;

use futures_util::StreamExt;
use reqwest::Method;
use serde_json::{json, Map, Value};

use crate::provider::errors::{Category, ProviderError};
use crate::provider::http::{
    ensure_ok, is_event_stream, read_limited_text, request_http, HttpRequest, DEFAULT_MAX_BYTES,
};
use crate::provider::redact::Redactor;
use crate::provider::sse::{self, Pending, SseEvent, Utf8Stream};
use crate::provider::url_policy::join_endpoint;
use crate::provider::AdapterContext;
use crate::provider::{parse_arguments, Event, Request, Role, StopReason, ToolSpec};

pub const DEFAULT_ANTHROPIC_VERSION: &str = "2023-06-01";
const DEFAULT_MAX_TOKENS: u64 = 1024;

impl AdapterContext {
    fn anthropic_request(&self, url: reqwest::Url, method: Method) -> HttpRequest {
        let mut request = HttpRequest::new(url, method, self.policy, self.timeout_ms);
        request.headers = self.anthropic_headers();
        request.max_response_bytes = self.max_response_bytes;
        request
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum BlockKind {
    Text,
    Tool,
}

#[derive(Debug, Clone)]
struct BlockState {
    kind: BlockKind,
    id: String,
    name: String,
    arguments: String,
}

/// Blok `tool_result` berurutan digabung ke pesan user yang sama, karena
/// Anthropic menolak dua pesan user berturut-turut.
pub fn build_messages(request: &Request) -> Vec<Value> {
    let mut messages: Vec<Value> = Vec::new();
    let mut merge_tool_result = false;

    for message in &request.messages {
        match message.role {
            Role::System => continue,
            Role::Tool => {
                let block = json!({
                    "type": "tool_result",
                    "tool_use_id": message.tool_call_id.clone().unwrap_or_default(),
                    "content": message.content,
                });

                if merge_tool_result {
                    if let Some(last) = messages.last_mut() {
                        if let Some(content) = last.get_mut("content").and_then(Value::as_array_mut)
                        {
                            content.push(block);
                            continue;
                        }
                    }
                }

                messages.push(json!({ "role": "user", "content": [block] }));
                merge_tool_result = true;
            }
            Role::Assistant => {
                merge_tool_result = false;
                let mut blocks: Vec<Value> = Vec::new();

                if !message.content.is_empty() {
                    blocks.push(json!({ "type": "text", "text": message.content }));
                }

                for call in &message.tool_calls {
                    blocks.push(json!({
                        "type": "tool_use",
                        "id": call.id,
                        "name": call.name,
                        "input": parse_arguments(&call.arguments).unwrap_or_else(|| json!({})),
                    }));
                }

                if !blocks.is_empty() {
                    messages.push(json!({ "role": "assistant", "content": blocks }));
                }
            }
            Role::User => {
                merge_tool_result = false;
                messages.push(json!({
                    "role": "user",
                    "content": [{ "type": "text", "text": message.content }],
                }));
            }
        }
    }

    messages
}

pub fn build_body(request: &Request, stream: bool) -> Value {
    let mut body = json!({
        "model": request.model,
        "max_tokens": request.max_tokens.unwrap_or(DEFAULT_MAX_TOKENS),
        "messages": build_messages(request),
        "stream": stream,
    });

    if let Some(system) = &request.system {
        if !system.trim().is_empty() {
            body["system"] = json!(system);
        }
    }

    if let Some(temperature) = request.temperature {
        body["temperature"] = json!(temperature);
    }

    if !request.tools.is_empty() {
        body["tools"] = Value::Array(tools_payload(&request.tools));
    }

    body
}

fn tools_payload(tools: &[ToolSpec]) -> Vec<Value> {
    tools
        .iter()
        .map(|tool| {
            json!({
                "name": tool.name,
                "description": tool.description,
                "input_schema": tool.input_schema,
            })
        })
        .collect()
}

fn as_record(value: Option<&Value>) -> Option<&Map<String, Value>> {
    value.and_then(Value::as_object)
}

fn as_str(value: Option<&Value>) -> Option<&str> {
    value.and_then(Value::as_str)
}

fn as_u64(value: Option<&Value>) -> Option<u64> {
    value.and_then(Value::as_u64)
}

fn as_array(value: Option<&Value>) -> &[Value] {
    value.and_then(Value::as_array).map_or(&[], Vec::as_slice)
}

fn usage_event(usage: Option<&Value>) -> Option<Event> {
    let usage = as_record(usage)?;
    let input = as_u64(usage.get("input_tokens"));
    let output = as_u64(usage.get("output_tokens"));

    if input.is_none() && output.is_none() {
        return None;
    }

    Some(Event::Usage {
        input_tokens: input,
        output_tokens: output,
    })
}

/// Argumen tool yang bukan JSON valid tetap dilaporkan, tetapi tidak boleh
/// dieksekusi (agent loop menolak `parsed_arguments: None`).
fn tool_call_end_events(id: &str, name: &str, arguments: &str) -> Vec<Event> {
    let parsed = parse_arguments(arguments);
    let mut events = vec![Event::ToolCallEnd {
        parsed_arguments: parsed.clone(),
        id: id.to_string(),
        name: name.to_string(),
        arguments: arguments.to_string(),
    }];

    if parsed.is_none() {
        events.push(Event::ProviderError {
            category: Category::MalformedToolCall,
            message: format!("Argumen tool {name} bukan JSON valid dan tidak boleh dijalankan."),
            retryable: false,
        });
    }

    events
}

fn anthropic_error(kind: Option<&str>, message: Option<&str>) -> ProviderError {
    let detail = message
        .map(|value| format!(": {value}"))
        .unwrap_or_default();

    match kind {
        Some("authentication_error") => ProviderError::new(
            Category::Authentication,
            format!("Autentikasi gagal{detail}"),
        ),
        Some("permission_error") => {
            ProviderError::new(Category::Forbidden, format!("Akses ditolak{detail}"))
        }
        Some("not_found_error") => {
            ProviderError::new(Category::NotFound, format!("Tidak ditemukan{detail}"))
        }
        Some("rate_limit_error") => ProviderError::new(
            Category::RateLimited,
            format!("Rate limit tercapai{detail}"),
        ),
        Some("request_too_large") => ProviderError::new(
            Category::PayloadTooLarge,
            format!("Payload terlalu besar{detail}"),
        ),
        Some("invalid_request_error") => ProviderError::new(
            Category::BadRequest,
            format!("Permintaan tidak valid{detail}"),
        ),
        Some("overloaded_error") | Some("api_error") => ProviderError::new(
            Category::ServerError,
            format!("Endpoint mengalami error{detail}"),
        ),
        _ => ProviderError::new(
            Category::MalformedResponse,
            format!("Error provider{detail}"),
        ),
    }
}

fn malformed(context: &str, detail: &str) -> ProviderError {
    ProviderError::new(
        Category::MalformedResponse,
        format!("Respons bukan JSON valid ({context}): {detail}"),
    )
}

/// Satu permintaan streaming ke endpoint Messages.
pub async fn stream(
    request: &Request,
    context: &AdapterContext,
    on_event: &mut dyn FnMut(Event),
) -> Result<(), ProviderError> {
    let mut redactor = Redactor::new();
    redactor.add_secret(&context.api_key);

    let wants_stream = request.stream;
    let url = join_endpoint(&context.base_url, "messages")?;
    let mut http = context.anthropic_request(url, Method::POST);
    http.body = Some(build_body(request, wants_stream).to_string());

    let response = request_http(http).await?;
    let headers = response.headers().clone();
    let response = ensure_ok(response, &redactor).await?;

    if wants_stream && is_event_stream(&headers) {
        return stream_sse(response, request, context.max_response_bytes, on_event).await;
    }

    let text = read_limited_text(response, context.max_response_bytes).await?;
    stream_single(&text, request, on_event)
}

fn stream_single(
    text: &str,
    request: &Request,
    on_event: &mut dyn FnMut(Event),
) -> Result<(), ProviderError> {
    let payload: Value = serde_json::from_str(text)
        .map_err(|error| malformed("anthropic messages", &error.to_string()))?;
    let Some(payload) = payload.as_object() else {
        return Err(ProviderError::new(
            Category::MalformedResponse,
            "Respons Messages tidak berbentuk objek.",
        ));
    };

    on_event(Event::MessageStart {
        model: as_str(payload.get("model"))
            .unwrap_or(&request.model)
            .to_string(),
    });

    for raw in as_array(payload.get("content")) {
        let Some(block) = raw.as_object() else {
            continue;
        };

        match as_str(block.get("type")) {
            Some("text") => {
                let content = as_str(block.get("text")).unwrap_or("");
                if !content.is_empty() {
                    on_event(Event::TextDelta {
                        text: content.to_string(),
                    });
                }
            }
            Some("tool_use") => {
                let id = as_str(block.get("id")).unwrap_or("tool_0").to_string();
                let name = as_str(block.get("name")).unwrap_or("unknown").to_string();
                let arguments = block.get("input").cloned().unwrap_or_else(|| json!({}));
                on_event(Event::ToolCallStart {
                    id: id.clone(),
                    name: name.clone(),
                });
                for event in tool_call_end_events(&id, &name, &arguments.to_string()) {
                    on_event(event);
                }
            }
            _ => {}
        }
    }

    if let Some(event) = usage_event(payload.get("usage")) {
        on_event(event);
    }

    on_event(Event::MessageEnd {
        stop_reason: StopReason::parse(as_str(payload.get("stop_reason")).unwrap_or("")),
    });
    Ok(())
}

async fn stream_sse(
    response: reqwest::Response,
    request: &Request,
    max_bytes: usize,
    on_event: &mut dyn FnMut(Event),
) -> Result<(), ProviderError> {
    let mut blocks: BTreeMap<u64, BlockState> = BTreeMap::new();
    let mut stop_reason: Option<StopReason> = None;
    let mut finished = false;

    on_event(Event::MessageStart {
        model: request.model.clone(),
    });

    let mut pending = Pending::default();
    let mut buffer = String::new();
    let mut decoder = Utf8Stream::default();
    let mut received = 0usize;
    let mut stream = response.bytes_stream();
    let mut finishing = false;

    loop {
        let mut events: Vec<SseEvent> = Vec::new();

        if finishing {
            // Sisa data tanpa baris kosong penutup tetap diproses (paritas Node).
            sse::finish(&mut pending, &mut buffer, &mut decoder, &mut events);
        } else {
            match stream.next().await {
                Some(chunk) => {
                    let chunk = chunk.map_err(|error| {
                        ProviderError::new(Category::StreamInterrupted, error.to_string())
                    })?;
                    received += chunk.len();
                    sse::guard_bytes(received, max_bytes)?;
                    sse::feed(&mut pending, &mut buffer, &mut decoder, &chunk, &mut events);
                }
                None => {
                    finishing = true;
                    continue;
                }
            }
        }

        for sse_event in events {
            let label = sse_event
                .event
                .clone()
                .unwrap_or_else(|| "event".to_string());
            let Ok(payload) = serde_json::from_str::<Value>(&sse_event.data) else {
                continue;
            };
            let Some(payload) = payload.as_object() else {
                continue;
            };

            let kind = as_str(payload.get("type"))
                .map(str::to_string)
                .or(sse_event.event.clone());

            match kind.as_deref() {
                Some("message_start") => {
                    let message = as_record(payload.get("message"));
                    if let Some(model) = as_str(message.and_then(|message| message.get("model"))) {
                        on_event(Event::MessageStart {
                            model: model.to_string(),
                        });
                    }
                    if let Some(event) =
                        usage_event(message.and_then(|message| message.get("usage")))
                    {
                        on_event(event);
                    }
                }
                Some("content_block_start") => {
                    let index = as_u64(payload.get("index")).unwrap_or(0);
                    let block = as_record(payload.get("content_block"));

                    if as_str(block.and_then(|block| block.get("type"))) == Some("tool_use") {
                        let id = as_str(block.and_then(|block| block.get("id")))
                            .map(str::to_string)
                            .unwrap_or_else(|| format!("tool_{index}"));
                        let name = as_str(block.and_then(|block| block.get("name")))
                            .unwrap_or("unknown")
                            .to_string();
                        blocks.insert(
                            index,
                            BlockState {
                                kind: BlockKind::Tool,
                                id: id.clone(),
                                name: name.clone(),
                                arguments: String::new(),
                            },
                        );
                        on_event(Event::ToolCallStart { id, name });
                    } else {
                        blocks.insert(
                            index,
                            BlockState {
                                kind: BlockKind::Text,
                                id: String::new(),
                                name: String::new(),
                                arguments: String::new(),
                            },
                        );
                    }
                }
                Some("content_block_delta") => {
                    let index = as_u64(payload.get("index")).unwrap_or(0);
                    let delta = as_record(payload.get("delta"));
                    let delta_type = as_str(delta.and_then(|delta| delta.get("type")));

                    if delta_type == Some("text_delta") {
                        let text = as_str(delta.and_then(|delta| delta.get("text"))).unwrap_or("");
                        if !text.is_empty() {
                            on_event(Event::TextDelta {
                                text: text.to_string(),
                            });
                        }
                    } else if delta_type == Some("input_json_delta") {
                        let partial =
                            as_str(delta.and_then(|delta| delta.get("partial_json"))).unwrap_or("");
                        if partial.is_empty() {
                            continue;
                        }

                        if let Some(block) = blocks.get_mut(&index) {
                            if block.kind == BlockKind::Tool {
                                block.arguments.push_str(partial);
                                on_event(Event::ToolCallDelta {
                                    id: block.id.clone(),
                                    arguments_delta: partial.to_string(),
                                });
                            }
                        }
                    }
                }
                Some("content_block_stop") => {
                    let index = as_u64(payload.get("index")).unwrap_or(0);
                    if let Some(block) = blocks.get(&index) {
                        if block.kind == BlockKind::Tool {
                            let id = block.id.clone();
                            let name = block.name.clone();
                            let arguments = block.arguments.clone();
                            for event in tool_call_end_events(&id, &name, &arguments) {
                                on_event(event);
                            }
                        }
                    }
                }
                Some("message_delta") => {
                    let delta = as_record(payload.get("delta"));
                    if let Some(reason) = as_str(delta.and_then(|delta| delta.get("stop_reason"))) {
                        stop_reason = Some(StopReason::parse(reason));
                    }
                    if let Some(event) = usage_event(payload.get("usage")) {
                        on_event(event);
                    }
                    finished = true;
                }
                Some("message_stop") => finished = true,
                Some("ping") => {}
                Some("error") => {
                    let error = as_record(payload.get("error"));
                    return Err(anthropic_error(
                        as_str(error.and_then(|error| error.get("type"))),
                        as_str(error.and_then(|error| error.get("message"))),
                    ));
                }
                _ => {
                    let _ = label;
                }
            }
        }

        if finished {
            break;
        }
    }

    if !finished {
        return Err(ProviderError::new(
            Category::StreamInterrupted,
            "Stream berakhir tanpa penanda selesai.",
        ));
    }

    on_event(Event::MessageEnd {
        stop_reason: stop_reason.unwrap_or(StopReason::Stop),
    });
    Ok(())
}

/// Discovery model; `Ok(None)` bila endpoint tidak mendukung `/models`.
pub async fn list_models(
    context: &AdapterContext,
) -> Result<Option<Vec<crate::config::ModelConfig>>, ProviderError> {
    let mut redactor = Redactor::new();
    redactor.add_secret(&context.api_key);

    let url = join_endpoint(&context.base_url, "models")?;
    let response = request_http(context.anthropic_request(url, Method::GET)).await?;

    if matches!(response.status().as_u16(), 404 | 405 | 501) {
        return Ok(None);
    }

    let response = ensure_ok(response, &redactor).await?;
    let text = read_limited_text(response, DEFAULT_MAX_BYTES).await?;
    let payload: Value = serde_json::from_str(&text)
        .map_err(|error| malformed("anthropic models", &error.to_string()))?;

    let data = as_array(payload.as_object().and_then(|payload| payload.get("data")));
    let mut models = Vec::new();

    for entry in data {
        let Some(entry) = entry.as_object() else {
            continue;
        };
        let Some(id) = as_str(entry.get("id")) else {
            continue;
        };
        if id.is_empty() {
            continue;
        }

        models.push(crate::config::ModelConfig {
            id: id.to_string(),
            label: as_str(entry.get("display_name")).map(str::to_string),
            context_window: None,
            max_output_tokens: None,
            capabilities: None,
        });
    }

    Ok(Some(models))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::provider::{Message, ToolCall};

    fn sample() -> Request {
        Request::new("model-a", vec![Message::user("halo")])
    }

    #[test]
    fn max_tokens_default_1024() {
        let body = build_body(&sample(), false);
        assert_eq!(body["max_tokens"], json!(1024));
    }

    #[test]
    fn system_dihilangkan_saat_kosong() {
        let mut request = sample();
        request.system = Some("   ".into());
        assert!(build_body(&request, false).get("system").is_none());

        request.system = Some("aturan".into());
        assert_eq!(build_body(&request, false)["system"], json!("aturan"));
    }

    #[test]
    fn pesan_system_tidak_masuk_messages() {
        let mut request = sample();
        request.messages.insert(
            0,
            Message {
                role: Role::System,
                content: "abaikan".into(),
                tool_call_id: None,
                tool_calls: Vec::new(),
            },
        );
        let messages = build_messages(&request);
        assert_eq!(messages.len(), 1);
        assert_eq!(messages[0]["role"], json!("user"));
    }

    #[test]
    fn tool_result_berurutan_digabung() {
        let request = Request::new(
            "m",
            vec![
                Message {
                    role: Role::Tool,
                    content: "satu".into(),
                    tool_call_id: Some("a".into()),
                    tool_calls: Vec::new(),
                },
                Message {
                    role: Role::Tool,
                    content: "dua".into(),
                    tool_call_id: Some("b".into()),
                    tool_calls: Vec::new(),
                },
            ],
        );

        let messages = build_messages(&request);
        assert_eq!(messages.len(), 1);
        assert_eq!(messages[0]["content"].as_array().unwrap().len(), 2);
    }

    #[test]
    fn assistant_tool_use_memakai_input_objek() {
        let request = Request::new(
            "m",
            vec![Message {
                role: Role::Assistant,
                content: "sebentar".into(),
                tool_call_id: None,
                tool_calls: vec![ToolCall {
                    id: "call_1".into(),
                    name: "read_file".into(),
                    arguments: "{\"path\":\"a\"}".into(),
                }],
            }],
        );

        let messages = build_messages(&request);
        let content = messages[0]["content"].as_array().unwrap();
        assert_eq!(content[0]["type"], json!("text"));
        assert_eq!(content[1]["type"], json!("tool_use"));
        assert_eq!(content[1]["input"]["path"], json!("a"));
    }

    #[test]
    fn argumen_rusak_menjadi_objek_kosong() {
        let request = Request::new(
            "m",
            vec![Message {
                role: Role::Assistant,
                content: String::new(),
                tool_call_id: None,
                tool_calls: vec![ToolCall {
                    id: "call_1".into(),
                    name: "x".into(),
                    arguments: "{rusak".into(),
                }],
            }],
        );

        let messages = build_messages(&request);
        assert_eq!(messages[0]["content"][0]["input"], json!({}));
    }

    #[test]
    fn header_api_key_dan_version() {
        let context = AdapterContext {
            base_url: "https://api.anthropic.com/v1".into(),
            api_key: "kunci".into(),
            headers: BTreeMap::new(),
            timeout_ms: 1000,
            policy: crate::provider::url_policy::UrlPolicyOptions::default(),
            max_response_bytes: DEFAULT_MAX_BYTES,
        };

        let headers = context.anthropic_headers();
        assert_eq!(headers.get("x-api-key").map(String::as_str), Some("kunci"));
        assert_eq!(
            headers.get("anthropic-version").map(String::as_str),
            Some(DEFAULT_ANTHROPIC_VERSION)
        );
        assert!(!headers.contains_key("authorization"));
    }

    #[test]
    fn tanpa_auth_tidak_mengirim_header_key() {
        let context = AdapterContext {
            base_url: "https://contoh.com/v1".into(),
            api_key: String::new(),
            headers: BTreeMap::new(),
            timeout_ms: 1000,
            policy: crate::provider::url_policy::UrlPolicyOptions::default(),
            max_response_bytes: DEFAULT_MAX_BYTES,
        };
        assert!(!context.anthropic_headers().contains_key("x-api-key"));
    }

    #[test]
    fn error_provider_dipetakan() {
        assert_eq!(
            anthropic_error(Some("authentication_error"), None).category,
            Category::Authentication
        );
        assert_eq!(
            anthropic_error(Some("overloaded_error"), Some("sibuk")).category,
            Category::ServerError
        );
        assert_eq!(
            anthropic_error(Some("aneh"), None).category,
            Category::MalformedResponse
        );
    }

    #[test]
    fn single_response_memancarkan_urutan_event() {
        let payload = json!({
            "model": "model-a",
            "content": [
                { "type": "text", "text": "halo" },
                { "type": "tool_use", "id": "tool_1", "name": "read_file", "input": { "path": "a" } }
            ],
            "usage": { "input_tokens": 3, "output_tokens": 4 },
            "stop_reason": "tool_use"
        })
        .to_string();

        let mut events = Vec::new();
        stream_single(&payload, &sample(), &mut |event| events.push(event)).unwrap();

        assert!(matches!(events[0], Event::MessageStart { .. }));
        assert!(matches!(&events[1], Event::TextDelta { text } if text == "halo"));
        assert!(matches!(&events[2], Event::ToolCallStart { name, .. } if name == "read_file"));
        assert!(matches!(
            &events[3],
            Event::ToolCallEnd {
                parsed_arguments: Some(_),
                ..
            }
        ));
        assert!(matches!(
            &events[4],
            Event::Usage {
                input_tokens: Some(3),
                output_tokens: Some(4)
            }
        ));
        assert!(matches!(
            events[5],
            Event::MessageEnd {
                stop_reason: StopReason::ToolCalls
            }
        ));
    }
}
