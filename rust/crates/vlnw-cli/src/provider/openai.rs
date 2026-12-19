// © 2026 Velanawa · Dibuat oleh Xavier · MIT License · VLNW-XVR-20261214

//! Adapter OpenAI-compatible Chat Completions.
//!
//! Paritas dengan `src/provider/adapters/openai.ts`: body, header, akumulasi
//! tool call per `index`, dan urutan event harus sama. Perbedaannya hanya
//! transport (reqwest) — bentuk protokol tidak berubah.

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
use crate::provider::{parse_arguments, Calls, Event, Request, Role, StopReason, ToolSpec};

impl AdapterContext {
    fn openai_request(&self, url: reqwest::Url, method: Method) -> HttpRequest {
        let mut request = HttpRequest::new(url, method, self.policy, self.timeout_ms);
        request.headers = self.openai_headers();
        request.max_response_bytes = self.max_response_bytes;
        request
    }
}

/// Membangun body Chat Completions yang setara dengan versi Node.
pub fn build_body(request: &Request, stream: bool) -> Value {
    let mut messages: Vec<Value> = Vec::new();

    if let Some(system) = &request.system {
        if !system.trim().is_empty() {
            messages.push(json!({ "role": "system", "content": system }));
        }
    }

    for message in &request.messages {
        match message.role {
            Role::Tool => messages.push(json!({
                "role": "tool",
                "tool_call_id": message.tool_call_id.clone().unwrap_or_default(),
                "content": message.content,
            })),
            Role::Assistant if !message.tool_calls.is_empty() => messages.push(json!({
                "role": "assistant",
                "content": message.content,
                "tool_calls": message
                    .tool_calls
                    .iter()
                    .map(|call| json!({
                        "id": call.id,
                        "type": "function",
                        "function": { "name": call.name, "arguments": call.arguments },
                    }))
                    .collect::<Vec<_>>(),
            })),
            role => messages.push(json!({ "role": role.as_str(), "content": message.content })),
        }
    }

    let mut body = json!({ "model": request.model, "messages": messages, "stream": stream });
    if stream {
        body["stream_options"] = json!({ "include_usage": true });
    }

    if !request.tools.is_empty() {
        body["tools"] = Value::Array(tools_payload(&request.tools));
    }

    if let Some(max_tokens) = request.max_tokens {
        body["max_tokens"] = json!(max_tokens);
    }

    if let Some(temperature) = request.temperature {
        body["temperature"] = json!(temperature);
    }

    body
}

fn tools_payload(tools: &[ToolSpec]) -> Vec<Value> {
    tools
        .iter()
        .map(|tool| {
            json!({
                "type": "function",
                "function": {
                    "name": tool.name,
                    "description": tool.description,
                    "parameters": tool.input_schema,
                },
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
    let input = as_u64(usage.get("prompt_tokens")).or_else(|| as_u64(usage.get("input_tokens")));
    let output =
        as_u64(usage.get("completion_tokens")).or_else(|| as_u64(usage.get("output_tokens")));

    if input.is_none() && output.is_none() {
        return None;
    }

    Some(Event::Usage {
        input_tokens: input,
        output_tokens: output,
    })
}

fn malformed(context: &str, detail: &str) -> ProviderError {
    ProviderError::new(
        Category::MalformedResponse,
        format!("Respons bukan JSON valid ({context}): {detail}"),
    )
}

/// Satu permintaan streaming ke endpoint Chat Completions.
pub async fn stream(
    request: &Request,
    context: &AdapterContext,
    on_event: &mut dyn FnMut(Event),
) -> Result<(), ProviderError> {
    let mut redactor = Redactor::new();
    redactor.add_secret(&context.api_key);

    let wants_stream = request.stream;
    let url = join_endpoint(&context.base_url, "chat/completions")?;
    let mut http = context.openai_request(url, Method::POST);
    http.body = Some(build_body(request, wants_stream).to_string());
    http.max_response_bytes = context.max_response_bytes;

    let response = request_http(http).await?;
    let response = ensure_ok(response, &redactor).await?;

    if wants_stream && is_event_stream(response.headers()) {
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
        .map_err(|error| malformed("chat.completions", &error.to_string()))?;
    let Some(payload) = payload.as_object() else {
        return Err(ProviderError::new(
            Category::MalformedResponse,
            "Respons Chat Completions tidak berbentuk objek.",
        ));
    };

    on_event(Event::MessageStart {
        model: as_str(payload.get("model"))
            .unwrap_or(&request.model)
            .to_string(),
    });

    let choice = as_array(payload.get("choices"))
        .first()
        .and_then(|value| value.as_object());
    let message = as_record(choice.and_then(|choice| choice.get("message")));

    if let Some(content) = as_str(message.and_then(|message| message.get("content"))) {
        if !content.is_empty() {
            on_event(Event::TextDelta {
                text: content.to_string(),
            });
        }
    }

    for (index, raw) in as_array(message.and_then(|message| message.get("tool_calls")))
        .iter()
        .enumerate()
    {
        let call = match raw.as_object() {
            Some(call) => call,
            None => continue,
        };
        let function = as_record(call.get("function"));
        let id = as_str(call.get("id"))
            .map(str::to_string)
            .unwrap_or_else(|| format!("tool_{index}"));
        let name = as_str(function.and_then(|function| function.get("name")))
            .unwrap_or("unknown")
            .to_string();
        let arguments = as_str(function.and_then(|function| function.get("arguments")))
            .unwrap_or("")
            .to_string();

        on_event(Event::ToolCallStart {
            id: id.clone(),
            name: name.clone(),
        });
        on_event(Event::ToolCallEnd {
            parsed_arguments: parse_arguments(&arguments),
            id,
            name,
            arguments,
        });
    }

    if let Some(event) = usage_event(payload.get("usage")) {
        on_event(event);
    }

    on_event(Event::MessageEnd {
        stop_reason: StopReason::parse(
            as_str(choice.and_then(|choice| choice.get("finish_reason"))).unwrap_or(""),
        ),
    });
    Ok(())
}

async fn stream_sse(
    response: reqwest::Response,
    request: &Request,
    max_bytes: usize,
    on_event: &mut dyn FnMut(Event),
) -> Result<(), ProviderError> {
    let mut calls = Calls::default();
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
            // Sebagian server tidak mengirim baris kosong penutup; sisa data
            // tetap harus menghasilkan event, sama seperti versi Node.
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

        for event in events {
            if event.data == "[DONE]" {
                finished = true;
                break;
            }

            let Ok(payload) = serde_json::from_str::<Value>(&event.data) else {
                continue;
            };
            let Some(payload) = payload.as_object() else {
                continue;
            };

            let choice = as_array(payload.get("choices"))
                .first()
                .and_then(|v| v.as_object());
            let delta = as_record(choice.and_then(|choice| choice.get("delta")));

            if let Some(content) = as_str(delta.and_then(|delta| delta.get("content"))) {
                if !content.is_empty() {
                    on_event(Event::TextDelta {
                        text: content.to_string(),
                    });
                }
            }

            for raw in as_array(delta.and_then(|delta| delta.get("tool_calls"))) {
                let Some(call) = raw.as_object() else {
                    continue;
                };
                let index = as_u64(call.get("index")).unwrap_or(0);
                let function = as_record(call.get("function"));
                let id = as_str(call.get("id"))
                    .map(str::to_string)
                    .unwrap_or_else(|| format!("tool_{index}"));
                let name = as_str(function.and_then(|function| function.get("name")))
                    .unwrap_or("unknown")
                    .to_string();
                let delta_arguments =
                    as_str(function.and_then(|function| function.get("arguments"))).unwrap_or("");

                if calls.touch(index, &id, &name) {
                    on_event(Event::ToolCallStart {
                        id: id.clone(),
                        name: name.clone(),
                    });
                }

                if !delta_arguments.is_empty() {
                    if let Some(accumulator) = calls.get(index) {
                        accumulator.arguments.push_str(delta_arguments);
                    }
                    on_event(Event::ToolCallDelta {
                        id,
                        arguments_delta: delta_arguments.to_string(),
                    });
                }
            }

            if let Some(finish) = as_str(choice.and_then(|choice| choice.get("finish_reason"))) {
                stop_reason = Some(StopReason::parse(finish));
                finished = true;
            }

            if let Some(event) = usage_event(payload.get("usage")) {
                on_event(event);
            }
        }

        if finished || finishing {
            break;
        }
    }

    if !finished {
        return Err(ProviderError::new(
            Category::StreamInterrupted,
            "Stream berakhir tanpa penanda selesai.",
        ));
    }

    let had_calls = !calls.is_empty();
    for event in calls.finish() {
        if let Event::ToolCallEnd {
            name,
            parsed_arguments: None,
            ..
        } = &event
        {
            // Argumen rusak tetap dilaporkan, tetapi tidak boleh dieksekusi.
            on_event(Event::ProviderError {
                category: Category::MalformedToolCall,
                message: format!(
                    "Argumen tool {name} bukan JSON valid dan tidak boleh dijalankan."
                ),
                retryable: false,
            });
        }
        on_event(event);
    }

    on_event(Event::MessageEnd {
        stop_reason: stop_reason.unwrap_or(if had_calls {
            StopReason::ToolCalls
        } else {
            StopReason::Stop
        }),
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
    let response = request_http(context.openai_request(url, Method::GET)).await?;

    if matches!(response.status().as_u16(), 404 | 405 | 501) {
        return Ok(None);
    }

    let response = ensure_ok(response, &redactor).await?;
    let text = read_limited_text(response, DEFAULT_MAX_BYTES).await?;
    let payload: Value =
        serde_json::from_str(&text).map_err(|error| malformed("models", &error.to_string()))?;

    let data = as_array(payload.as_object().and_then(|payload| payload.get("data")));
    Ok(Some(parse_model_list(data)))
}

/// Entri `{id, display_name}` → model; label hanya bila endpoint menyediakannya.
fn parse_model_list(data: &[Value]) -> Vec<crate::config::ModelConfig> {
    data.iter()
        .filter_map(|entry| entry.as_object())
        .filter_map(|entry| {
            let id = as_str(entry.get("id"))?;
            if id.is_empty() {
                return None;
            }
            Some(crate::config::ModelConfig {
                id: id.to_string(),
                label: as_str(entry.get("display_name")).map(str::to_string),
                context_window: None,
                max_output_tokens: None,
                capabilities: None,
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use super::*;
    use crate::provider::url_policy::UrlPolicyOptions;
    use crate::provider::Message;

    fn sample_request() -> Request {
        Request::new("model-a", vec![Message::user("halo")])
    }

    #[test]
    fn body_memuat_stream_options_saat_streaming() {
        let body = build_body(&sample_request(), true);
        assert_eq!(body["stream"], json!(true));
        assert_eq!(body["stream_options"]["include_usage"], json!(true));
    }

    #[test]
    fn body_tanpa_stream_tidak_memuat_stream_options() {
        let body = build_body(&sample_request(), false);
        assert!(body.get("stream_options").is_none());
    }

    #[test]
    fn system_masuk_sebagai_pesan_pertama() {
        let mut request = sample_request();
        request.system = Some("aturan".into());
        let body = build_body(&request, false);
        assert_eq!(body["messages"][0]["role"], json!("system"));
        assert_eq!(body["messages"][0]["content"], json!("aturan"));
    }

    #[test]
    fn pesan_tool_memakai_tool_call_id() {
        let request = Request::new(
            "m",
            vec![Message {
                role: Role::Tool,
                content: "hasil".into(),
                tool_call_id: Some("call_1".into()),
                tool_calls: Vec::new(),
            }],
        );
        let body = build_body(&request, false);
        assert_eq!(body["messages"][0]["tool_call_id"], json!("call_1"));
        assert_eq!(body["messages"][0]["role"], json!("tool"));
    }

    #[test]
    fn assistant_dengan_tool_calls_memakai_format_function() {
        let request = Request::new(
            "m",
            vec![Message {
                role: Role::Assistant,
                content: String::new(),
                tool_call_id: None,
                tool_calls: vec![crate::provider::ToolCall {
                    id: "call_1".into(),
                    name: "read_file".into(),
                    arguments: "{\"path\":\"a\"}".into(),
                }],
            }],
        );
        let body = build_body(&request, false);
        assert_eq!(
            body["messages"][0]["tool_calls"][0]["type"],
            json!("function")
        );
        assert_eq!(
            body["messages"][0]["tool_calls"][0]["function"]["name"],
            json!("read_file")
        );
    }

    #[test]
    fn header_kustom_tidak_boleh_menimpa_auth() {
        let mut headers = BTreeMap::new();
        headers.insert("Authorization".to_string(), "Bearer palsu".to_string());
        headers.insert("X-Judul".to_string(), "uji".to_string());
        let context = AdapterContext {
            base_url: "https://contoh.com/v1".into(),
            api_key: "kunci-asli".into(),
            headers,
            timeout_ms: 1000,
            policy: UrlPolicyOptions::default(),
            max_response_bytes: DEFAULT_MAX_BYTES,
        };

        let built = context.openai_headers();
        assert_eq!(
            built.get("authorization").map(String::as_str),
            Some("Bearer kunci-asli")
        );
        assert_eq!(built.get("x-judul").map(String::as_str), Some("uji"));
    }

    #[test]
    fn body_single_response_dibaca_utuh() {
        let payload = json!({
            "model": "model-a",
            "choices": [{
                "message": { "content": "halo", "tool_calls": [{
                    "id": "call_1",
                    "function": { "name": "read_file", "arguments": "{\"path\":\"a\"}" }
                }] },
                "finish_reason": "tool_calls"
            }],
            "usage": { "prompt_tokens": 3, "completion_tokens": 4 }
        })
        .to_string();

        let mut events = Vec::new();
        stream_single(&payload, &sample_request(), &mut |event| events.push(event)).unwrap();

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
                ..
            }
        ));
        assert!(matches!(
            events[5],
            Event::MessageEnd {
                stop_reason: StopReason::ToolCalls
            }
        ));
    }

    #[test]
    fn model_list_hanya_mengambil_id_valid() {
        let data = vec![
            json!({ "id": "a" }),
            json!({ "display_name": "tanpa id" }),
            json!({ "id": "" }),
            json!({ "id": "b" }),
        ];
        let models = parse_model_list(&data);
        let ids: Vec<&str> = models.iter().map(|model| model.id.as_str()).collect();
        assert_eq!(ids, vec!["a", "b"]);
    }
}
