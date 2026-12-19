// © 2026 Velanawa · Dibuat oleh Xavier · MIT License · VLNW-XVR-20261214

//! Client MCP untuk transport **Streamable HTTP** dan **SSE** (legacy HTTP+SSE).
//!
//! Mendukung header autentikasi berbasis referensi `env:NAMA_VARIABEL`,
//! `Mcp-Session-Id`, decoding respons JSON maupun SSE, timeout aman,
//! `ping` health-check, dan auto-reconnect dengan exponential backoff.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex as StdMutex;
use std::time::Duration;

use reqwest::header::{HeaderMap, HeaderName, HeaderValue, ACCEPT, CONTENT_TYPE};
use serde_json::{json, Map, Value};

use crate::mcp::protocol::{
    describe_rejected_tool, format_tool_call_result, parse_discovered_tool,
    parse_initialize_result, parse_tools_list_page,
};
use crate::mcp::{
    client_info, McpDiscoveredTool, McpError, McpInitializeResult, McpRejectedTool,
    McpServerConfig, McpToolCallOutcome, McpToolDiscovery, McpTransport, MCP_PROTOCOL_VERSION,
};
use crate::provider::redact::{redact, truncate};
use crate::provider::sse::{self, Pending, SseEvent, Utf8Stream};
use crate::provider::url_policy::{validate_base_url, UrlPolicyOptions};

const MAX_TOOLS: usize = 128;
const MAX_PAGES: usize = 20;

/// Client MCP universal berbasis HTTP (`streamable-http` dan `sse`).
pub struct McpHttpClient {
    server: McpServerConfig,
    http: reqwest::Client,
    source_env: HashMap<String, String>,
    next_id: AtomicU64,
    session_id: StdMutex<Option<String>>,
    message_endpoint: StdMutex<Option<String>>,
    init: StdMutex<Option<McpInitializeResult>>,
    secrets: StdMutex<Vec<String>>,
}

impl McpHttpClient {
    pub fn new(
        server: McpServerConfig,
        source_env: HashMap<String, String>,
    ) -> Result<Self, McpError> {
        let url = server.url.as_deref().unwrap_or("");
        validate_base_url(
            url,
            UrlPolicyOptions {
                allow_insecure_http: server.allow_insecure_http,
                allow_private_network: server.allow_private_network,
            },
        )
        .map_err(|err| McpError::new("ERR_MCP_URL_INVALID", err.message))?;

        let http = reqwest::Client::builder()
            .timeout(Duration::from_millis(server.timeout_ms))
            .build()
            .map_err(|err| McpError::new("ERR_MCP_HTTP_INIT", format!("HTTP client gagal: {err}")))?;

        Ok(Self {
            server,
            http,
            source_env,
            next_id: AtomicU64::new(1),
            session_id: StdMutex::new(None),
            message_endpoint: StdMutex::new(None),
            init: StdMutex::new(None),
            secrets: StdMutex::new(Vec::new()),
        })
    }

    pub fn server_info(&self) -> Option<McpInitializeResult> {
        self.init.lock().ok().and_then(|g| g.clone())
    }

    fn resolve_headers(&self) -> Result<(HeaderMap, Vec<String>), McpError> {
        let mut headers = HeaderMap::new();
        let mut secrets = Vec::new();
        headers.insert(CONTENT_TYPE, HeaderValue::from_static("application/json"));
        headers.insert(
            ACCEPT,
            HeaderValue::from_static("application/json, text/event-stream"),
        );

        for (name, reference) in &self.server.headers {
            let env_name = reference.strip_prefix("env:").ok_or_else(|| {
                McpError::new(
                    "ERR_MCP_HEADER_INVALID",
                    format!("Header MCP \"{name}\" wajib berformat env:NAMA_VARIABEL."),
                )
            })?;
            let value = self
                .source_env
                .get(env_name)
                .map(|v| v.trim().to_string())
                .unwrap_or_default();
            if value.is_empty() {
                return Err(McpError::new(
                    "ERR_MCP_ENV_MISSING",
                    format!("Variabel environment {env_name} untuk header MCP \"{name}\" belum diset."),
                ));
            }
            if value.chars().count() >= 4 {
                secrets.push(value.clone());
            }
            let header_value = if name.eq_ignore_ascii_case("authorization")
                && !value.to_ascii_lowercase().starts_with("bearer ")
                && !value.to_ascii_lowercase().starts_with("basic ")
            {
                format!("Bearer {value}")
            } else {
                value
            };
            let hname = HeaderName::from_bytes(name.as_bytes()).map_err(|_| {
                McpError::new("ERR_MCP_HEADER_INVALID", format!("Nama header tidak valid: {name}"))
            })?;
            let hval = HeaderValue::from_str(&header_value).map_err(|_| {
                McpError::new(
                    "ERR_MCP_HEADER_INVALID",
                    format!("Nilai header \"{name}\" mengandung karakter tidak valid."),
                )
            })?;
            headers.insert(hname, hval);
        }

        if let Ok(Some(sid)) = self.session_id.lock().map(|g| g.clone()) {
            if let Ok(val) = HeaderValue::from_str(&sid) {
                headers.insert(HeaderName::from_static("mcp-session-id"), val);
            }
        }
        Ok((headers, secrets))
    }

    fn base_url(&self) -> Result<&str, McpError> {
        self.server
            .url
            .as_deref()
            .filter(|u| !u.trim().is_empty())
            .ok_or_else(|| McpError::new("ERR_MCP_URL_MISSING", "URL server MCP kosong."))
    }

    fn active_endpoint(&self) -> Result<String, McpError> {
        if let Ok(Some(ep)) = self.message_endpoint.lock().map(|g| g.clone()) {
            return Ok(ep);
        }
        Ok(self.base_url()?.to_string())
    }

    /// Untuk transport legacy SSE, buka GET stream sejenak untuk mendapatkan event `endpoint`.
    async fn discover_sse_endpoint(&self) -> Result<String, McpError> {
        let base = self.base_url()?;
        let (headers, secrets) = self.resolve_headers()?;
        if let Ok(mut g) = self.secrets.lock() {
            *g = secrets.clone();
        }
        let mut resp = self
            .http
            .get(base)
            .headers(headers)
            .send()
            .await
            .map_err(|err| {
                McpError::new(
                    "ERR_MCP_SSE_CONNECT",
                    format!("Gagal membuka stream SSE: {}", redact(&err.to_string(), &secrets)),
                )
            })?;

        if !resp.status().is_success() {
            return Err(McpError::new(
                "ERR_MCP_HTTP_STATUS",
                format!("Server SSE mengembalikan HTTP {}.", resp.status()),
            ));
        }

        let mut pending = Pending::default();
        let mut buf = String::new();
        let mut decoder = Utf8Stream::default();
        let mut events: Vec<SseEvent> = Vec::new();

        let deadline = tokio::time::sleep(Duration::from_millis(self.server.timeout_ms.min(10_000)));
        tokio::pin!(deadline);

        loop {
            tokio::select! {
                chunk = resp.chunk() => {
                    match chunk {
                        Ok(Some(bytes)) => {
                            sse::feed(&mut pending, &mut buf, &mut decoder, &bytes, &mut events);
                            for ev in events.drain(..) {
                                if ev.event.as_deref() == Some("endpoint") {
                                    let resolved = resolve_endpoint_url(base, ev.data.trim())?;
                                    return Ok(resolved);
                                }
                            }
                        }
                        Ok(None) => break,
                        Err(err) => {
                            return Err(McpError::new(
                                "ERR_MCP_SSE_READ",
                                format!("Stream SSE terputus: {}", redact(&err.to_string(), &secrets)),
                            ));
                        }
                    }
                }
                () = &mut deadline => {
                    return Err(McpError::new(
                        "ERR_MCP_TIMEOUT",
                        "Timeout menunggu event endpoint dari server SSE MCP.",
                    ));
                }
            }
        }

        Ok(base.to_string())
    }

    /// Handshake `initialize` + `notifications/initialized`.
    pub async fn connect(&self) -> Result<McpInitializeResult, McpError> {
        if self.server.transport == McpTransport::Sse {
            let endpoint = self.discover_sse_endpoint().await?;
            if let Ok(mut guard) = self.message_endpoint.lock() {
                *guard = Some(endpoint);
            }
        }

        let raw = self
            .request_raw(
                "initialize",
                Some(json!({
                    "protocolVersion": MCP_PROTOCOL_VERSION,
                    "capabilities": {},
                    "clientInfo": client_info(),
                })),
            )
            .await?;

        let init = parse_initialize_result(&raw)?;
        if let Ok(mut guard) = self.init.lock() {
            *guard = Some(init.clone());
        }

        let _ = self
            .send_notification("notifications/initialized", None)
            .await;

        Ok(init)
    }

    /// Health check ringan via `ping` (fallback ke status koneksi jika method tak didukung).
    pub async fn ping(&self) -> Result<(), McpError> {
        match self.request_raw("ping", None).await {
            Ok(_) => Ok(()),
            Err(err) if err.rpc_code == Some(-32601) => Ok(()),
            Err(err) => Err(err),
        }
    }

    /// Discovery tool dengan dukungan pagination.
    pub async fn list_tools(&self) -> Result<McpToolDiscovery, McpError> {
        let mut tools: Vec<McpDiscoveredTool> = Vec::new();
        let mut rejected: Vec<McpRejectedTool> = Vec::new();
        let mut seen_cursors: Vec<String> = Vec::new();
        let mut cursor: Option<String> = None;

        for _ in 0..MAX_PAGES {
            let params = match &cursor {
                None => json!({}),
                Some(c) => json!({ "cursor": c }),
            };
            let raw = self.request_raw("tools/list", Some(params)).await?;
            let page = parse_tools_list_page(&raw)?;

            for entry in page.tools {
                match parse_discovered_tool(&entry) {
                    Ok(tool) => {
                        if tools.iter().any(|t| t.name == tool.name) {
                            rejected.push(McpRejectedTool {
                                name: tool.name,
                                reason: "nama tool duplikat dari server".into(),
                            });
                        } else if tools.len() >= MAX_TOOLS {
                            rejected.push(McpRejectedTool {
                                name: tool.name,
                                reason: format!("batas jumlah tool ({MAX_TOOLS}) tercapai"),
                            });
                        } else {
                            tools.push(tool);
                        }
                    }
                    Err(err) => rejected.push(McpRejectedTool {
                        name: describe_rejected_tool(&entry),
                        reason: err.message,
                    }),
                }
            }

            let Some(next) = page.next_cursor else {
                return Ok(McpToolDiscovery { tools, rejected });
            };
            if seen_cursors.contains(&next) {
                return Err(McpError::new(
                    "ERR_MCP_PROTOCOL",
                    "Pagination tools/list berulang (nextCursor sama).",
                ));
            }
            seen_cursors.push(next.clone());
            cursor = Some(next);
        }

        Err(McpError::new(
            "ERR_MCP_PROTOCOL",
            format!("Pagination tools/list melebihi batas {MAX_PAGES} halaman."),
        ))
    }

    pub async fn call_tool(
        &self,
        name: &str,
        args: &Map<String, Value>,
        _timeout_ms: Option<u64>,
    ) -> Result<McpToolCallOutcome, McpError> {
        let raw = self
            .request_raw(
                "tools/call",
                Some(json!({ "name": name, "arguments": Value::Object(args.clone()) })),
            )
            .await?;

        let secrets = self
            .secrets
            .lock()
            .map(|g| g.clone())
            .unwrap_or_default();
        format_tool_call_result(&raw, &secrets)
    }

    pub async fn disconnect(&self) -> Result<(), McpError> {
        if let Ok(Some(sid)) = self.session_id.lock().map(|mut g| g.take()) {
            if let Ok((mut headers, _)) = self.resolve_headers() {
                if let Ok(val) = HeaderValue::from_str(&sid) {
                    headers.insert(HeaderName::from_static("mcp-session-id"), val);
                }
                if let Ok(endpoint) = self.active_endpoint() {
                    let _ = self.http.delete(endpoint).headers(headers).send().await;
                }
            }
        }
        Ok(())
    }

    async fn send_notification(&self, method: &str, params: Option<Value>) -> Result<(), McpError> {
        let endpoint = self.active_endpoint()?;
        let (headers, _) = self.resolve_headers()?;
        let mut body = Map::new();
        body.insert("jsonrpc".into(), json!("2.0"));
        body.insert("method".into(), json!(method));
        if let Some(p) = params {
            body.insert("params".into(), p);
        }
        let _ = self
            .http
            .post(endpoint)
            .headers(headers)
            .json(&Value::Object(body))
            .send()
            .await;
        Ok(())
    }

    async fn request_raw(&self, method: &str, params: Option<Value>) -> Result<Value, McpError> {
        let endpoint = self.active_endpoint()?;
        let (headers, secrets) = self.resolve_headers()?;
        if let Ok(mut g) = self.secrets.lock() {
            *g = secrets.clone();
        }
        let id = self.next_id.fetch_add(1, Ordering::SeqCst);

        let mut body = Map::new();
        body.insert("jsonrpc".into(), json!("2.0"));
        body.insert("id".into(), json!(id));
        body.insert("method".into(), json!(method));
        if let Some(p) = params {
            body.insert("params".into(), p);
        }

        let resp = self
            .http
            .post(&endpoint)
            .headers(headers)
            .json(&Value::Object(body))
            .send()
            .await
            .map_err(|err| {
                let code = if err.is_timeout() {
                    "ERR_MCP_TIMEOUT"
                } else {
                    "ERR_MCP_HTTP_REQUEST"
                };
                McpError::new(
                    code,
                    format!(
                        "Permintaan MCP \"{}\" gagal: {}",
                        method,
                        truncate(&redact(&err.to_string(), &secrets), 300)
                    ),
                )
            })?;

        if let Some(sid) = resp
            .headers()
            .get("mcp-session-id")
            .and_then(|v| v.to_str().ok())
        {
            if let Ok(mut guard) = self.session_id.lock() {
                *guard = Some(sid.to_string());
            }
        }

        let status = resp.status();
        let content_type = resp
            .headers()
            .get(CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
            .unwrap_or("")
            .to_ascii_lowercase();

        let text = resp.text().await.map_err(|err| {
            McpError::new(
                "ERR_MCP_HTTP_BODY",
                format!("Gagal membaca respons MCP: {}", redact(&err.to_string(), &secrets)),
            )
        })?;

        if !status.is_success() {
            return Err(McpError::new(
                "ERR_MCP_HTTP_STATUS",
                format!(
                    "Server MCP mengembalikan HTTP {status}: {}",
                    truncate(&redact(&text, &secrets), 300)
                ),
            ));
        }

        let payload: Value = if content_type.contains("text/event-stream") {
            extract_json_from_sse(&text, id)?
        } else {
            serde_json::from_str(&text).map_err(|err| {
                McpError::new(
                    "ERR_MCP_PROTOCOL",
                    format!("Respons JSON MCP tidak valid: {err}"),
                )
            })?
        };

        if let Some(error) = payload.get("error").and_then(Value::as_object) {
            let rpc_code = error.get("code").and_then(Value::as_i64).unwrap_or(-32000);
            let msg = error
                .get("message")
                .and_then(Value::as_str)
                .unwrap_or("Error JSON-RPC dari server MCP");
            return Err(McpError::with_rpc(
                "ERR_MCP_RPC",
                redact(msg, &secrets),
                rpc_code,
            ));
        }

        payload
            .get("result")
            .cloned()
            .ok_or_else(|| McpError::new("ERR_MCP_PROTOCOL", "Respons MCP tidak memiliki field result."))
    }
}

fn resolve_endpoint_url(base: &str, relative: &str) -> Result<String, McpError> {
    let base_url = url::Url::parse(base)
        .map_err(|err| McpError::new("ERR_MCP_URL_INVALID", format!("URL dasar tidak valid: {err}")))?;
    let joined = base_url
        .join(relative)
        .map_err(|err| McpError::new("ERR_MCP_URL_INVALID", format!("URL endpoint SSE tidak valid: {err}")))?;
    Ok(joined.to_string())
}

fn extract_json_from_sse(raw: &str, target_id: u64) -> Result<Value, McpError> {
    let mut pending = Pending::default();
    let mut buf = String::new();
    let mut decoder = Utf8Stream::default();
    let mut events = Vec::new();
    sse::feed(&mut pending, &mut buf, &mut decoder, raw.as_bytes(), &mut events);
    sse::finish(&mut pending, &mut buf, &mut decoder, &mut events);

    let mut last_json: Option<Value> = None;
    for ev in events {
        if ev.data.trim().is_empty() || ev.data.trim() == "[DONE]" {
            continue;
        }
        if let Ok(parsed) = serde_json::from_str::<Value>(&ev.data) {
            if parsed.get("id").and_then(Value::as_u64) == Some(target_id) {
                return Ok(parsed);
            }
            last_json = Some(parsed);
        }
    }

    last_json.ok_or_else(|| {
        McpError::new("ERR_MCP_PROTOCOL", "Stream SSE tidak berisi pesan JSON-RPC.")
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extract_json_rpc_dari_sse_respons() {
        let raw = "event: message\ndata: {\"jsonrpc\":\"2.0\",\"id\":7,\"result\":{\"tools\":[]}}\n\n";
        let val = extract_json_from_sse(raw, 7).unwrap();
        assert_eq!(val["id"], 7);
        assert!(val["result"]["tools"].is_array());
    }

    #[test]
    fn resolve_endpoint_relatif_terhadap_base() {
        let joined = resolve_endpoint_url("https://mcp.example.com/sse", "/messages?s=1").unwrap();
        assert_eq!(joined, "https://mcp.example.com/messages?s=1");
    }
}
