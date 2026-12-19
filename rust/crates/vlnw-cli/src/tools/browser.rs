// © 2026 Velanawa · Dibuat oleh Xavier · MIT License · VLNW-XVR-20261214

//! Tool `fetch_url`: browser internal berbasis HTTP, bukan browser grafis.
//!
//! Paritas dengan `src/tools/browser.ts`: hanya HTTPS (HTTP loopback hanya
//! bila diizinkan policy), IP private/metadata ditolak, redirect lintas origin
//! ditolak, body dibatasi, dan HTML diubah menjadi teks.
//!
//! `ponytail:` tanpa render JavaScript dan tanpa cookie. Tambahkan saat ada
//! halaman yang memang membutuhkannya (butuh engine browser, bukan HTTP).

use serde_json::json;

use reqwest::Method;

use crate::agent::tools::{ToolDefinition, ToolOutcome};
use crate::agent::types::ToolPermission;
use crate::provider::http::{read_limited_text, request_http, HttpRequest};
use crate::provider::redact::truncate;
use crate::provider::url_policy::UrlPolicyOptions;
use crate::terminal::sanitize;

#[derive(Debug, Clone, Copy)]
pub struct BrowserLimits {
    pub max_bytes: usize,
    pub default_timeout_ms: u64,
    pub max_timeout_ms: u64,
}

impl Default for BrowserLimits {
    fn default() -> Self {
        Self {
            max_bytes: 512 * 1024,
            default_timeout_ms: 20_000,
            max_timeout_ms: 60_000,
        }
    }
}

/// Membersihkan HTML menjadi teks biasa.
///
/// Urutannya penting: `script`/`style` dibuang lebih dulu agar isinya tidak
/// ikut menjadi teks.
pub fn strip_html(html: &str) -> String {
    use regex::Regex;
    use std::sync::OnceLock;

    static PATTERNS: OnceLock<Vec<Regex>> = OnceLock::new();
    let patterns = PATTERNS.get_or_init(|| {
        vec![
            Regex::new(r"(?is)<script\b[^>]*>.*?</script>").expect("valid"),
            Regex::new(r"(?is)<style\b[^>]*>.*?</style>").expect("valid"),
            Regex::new(r"(?s)<[^>]+>").expect("valid"),
            Regex::new(r"[ \t]+").expect("valid"),
            Regex::new(r"\n{3,}").expect("valid"),
        ]
    });

    let mut text = patterns[0].replace_all(html, " ").to_string();
    text = patterns[1].replace_all(&text, " ").to_string();
    text = patterns[2].replace_all(&text, " ").to_string();

    for (from, to) in [
        ("&nbsp;", " "),
        ("&amp;", "&"),
        ("&lt;", "<"),
        ("&gt;", ">"),
        ("&quot;", "\""),
        ("&#39;", "'"),
    ] {
        text = text.replace(from, to);
    }

    let text = patterns[3].replace_all(&text, " ").to_string();
    patterns[4].replace_all(&text, "\n\n").trim().to_string()
}

fn to_text(content_type: &str, body: &str) -> String {
    let lower = content_type.to_ascii_lowercase();
    if lower.contains("html") || lower.contains("xml") {
        strip_html(body)
    } else {
        body.to_string()
    }
}

fn failure(message: impl Into<String>) -> ToolOutcome {
    ToolOutcome {
        output: message.into(),
        is_error: true,
    }
}

/// Membuat tool `fetch_url`.
pub fn create_browser_tools(limits: BrowserLimits) -> Vec<ToolDefinition> {
    vec![ToolDefinition::new(
        "fetch_url",
        "Mengambil halaman atau endpoint HTTPS dan mengembalikan teksnya (HTML diubah jadi teks). Permission network; setiap panggilan memerlukan persetujuan pengguna. Hanya HTTPS.",
        json!({
            "type": "object",
            "properties": {
                "url": {
                    "type": "string",
                    "description": "URL absolut yang akan dibuka (https://...).",
                },
                "timeoutMs": {
                    "type": "integer",
                    "minimum": 1000,
                    "maximum": limits.max_timeout_ms,
                    "description": format!("Batas waktu dalam milidetik (default {}).", limits.default_timeout_ms),
                },
            },
            "required": ["url"],
            "additionalProperties": false,
        }),
        ToolPermission::Network,
        move |input, _context| Box::pin(async move { run_fetch(&limits, &input).await }),
    )
    .with_timeout(limits.max_timeout_ms)]
}

async fn run_fetch(
    limits: &BrowserLimits,
    input: &serde_json::Value,
) -> Result<ToolOutcome, String> {
    let Some(url_text) = input.get("url").and_then(serde_json::Value::as_str) else {
        return Ok(failure("Field \"url\" wajib diisi."));
    };

    if url_text.trim().is_empty() {
        return Ok(failure("Field \"url\" wajib diisi."));
    }

    let Ok(url) = reqwest::Url::parse(url_text.trim()) else {
        return Ok(failure(format!(
            "URL tidak valid: {}",
            truncate(&sanitize(url_text), 120)
        )));
    };

    let timeout_ms = input
        .get("timeoutMs")
        .and_then(serde_json::Value::as_f64)
        .map(|value| (value.trunc() as i64).clamp(1_000, limits.max_timeout_ms as i64) as u64)
        .unwrap_or(limits.default_timeout_ms);

    let mut request = HttpRequest::new(
        url.clone(),
        Method::GET,
        UrlPolicyOptions::default(),
        timeout_ms,
    );
    request.max_response_bytes = limits.max_bytes;
    request.headers.insert(
        "accept".to_string(),
        "text/html,text/plain,application/json;q=0.9,*/*;q=0.5".to_string(),
    );
    request
        .headers
        .insert("accept-encoding".to_string(), "identity".to_string());
    request
        .headers
        .insert("user-agent".to_string(), "Velanawa/fetch_url".to_string());

    let response = match request_http(request).await {
        Ok(response) => response,
        Err(error) => {
            return Ok(failure(format!(
                "Gagal membuka {url}: {}",
                sanitize(&error.message)
            )))
        }
    };

    let status = response.status().as_u16();
    let content_type = response
        .headers()
        .get(reqwest::header::CONTENT_TYPE)
        .and_then(|value| value.to_str().ok())
        .unwrap_or("")
        .to_string();

    let body = match read_limited_text(response, limits.max_bytes).await {
        Ok(body) => body,
        Err(error) => {
            return Ok(failure(format!(
                "Gagal membuka {url}: {}",
                sanitize(&error.message)
            )))
        }
    };

    let text = to_text(&content_type, &body);

    Ok(ToolOutcome {
        output: truncate(
            &format!("{status} {url}\n\n{}", sanitize(&text)),
            limits.max_bytes,
        ),
        is_error: false,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strip_html_membuang_script_dan_tag() {
        let html = "<html><head><style>a{}</style><script>var x = 1;</script></head>\
                    <body><h1>Judul</h1><p>Halo &amp; dunia</p></body></html>";

        let text = strip_html(html);

        assert_eq!(text, "Judul Halo & dunia");
        assert!(!text.contains("var x"));
        assert!(!text.contains("a{}"));
    }

    #[test]
    fn strip_html_mempertahankan_paragraf_baru() {
        let text = strip_html("<p>satu</p><p>dua</p>");
        assert_eq!(text, "satu dua");
    }

    #[test]
    fn to_text_hanya_membersihkan_html_dan_xml() {
        assert_eq!(to_text("text/html; charset=utf-8", "<b>x</b>"), "x");
        assert_eq!(to_text("application/xml", "<a>x</a>"), "x");
        assert_eq!(to_text("text/plain", "<b>x</b>"), "<b>x</b>");
    }
}
