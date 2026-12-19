// © 2026 Velanawa · Dibuat oleh Xavier · MIT License · VLNW-XVR-20261214

//! Permintaan HTTP dengan timeout, batas redirect, dan DNS yang di-pin.
//!
//! Paritas dengan `src/provider/http.ts`. Perbedaan implementasi: alamat hasil
//! resolusi DNS diperiksa lalu **dipin** ke koneksi lewat `ClientBuilder::resolve`,
//! sehingga pemeriksaan dan koneksi memakai alamat yang sama (anti DNS rebinding).

use std::collections::BTreeMap;
use std::net::{IpAddr, SocketAddr};
use std::time::Duration;

use reqwest::redirect::Policy;
use reqwest::{Client, Method, Response, Url};

use crate::provider::errors::{classify_status, Category, ProviderError};
use crate::provider::redact::{truncate, Redactor};
use crate::provider::url_policy::{
    assert_addresses_allowed, validate_redirect_url, UrlPolicyOptions,
};
use crate::terminal::sanitize;

pub const DEFAULT_MAX_BYTES: usize = 5 * 1024 * 1024;
pub const DEFAULT_MAX_REDIRECTS: u32 = 3;

#[derive(Debug, Clone)]
pub struct HttpRequest {
    pub url: Url,
    pub method: Method,
    pub headers: BTreeMap<String, String>,
    pub body: Option<String>,
    pub timeout_ms: u64,
    pub max_response_bytes: usize,
    pub policy: UrlPolicyOptions,
    pub max_redirects: u32,
}

impl HttpRequest {
    pub fn new(url: Url, method: Method, policy: UrlPolicyOptions, timeout_ms: u64) -> Self {
        Self {
            url,
            method,
            headers: BTreeMap::new(),
            body: None,
            timeout_ms,
            max_response_bytes: DEFAULT_MAX_BYTES,
            policy,
            max_redirects: DEFAULT_MAX_REDIRECTS,
        }
    }
}

fn is_redirect(status: u16) -> bool {
    matches!(status, 301 | 302 | 303 | 307 | 308)
}

/// Memetakan kegagalan transport ke kategori stabil.
fn transport_error(error: reqwest::Error) -> ProviderError {
    if error.is_timeout() {
        return ProviderError::new(Category::Timeout, Category::Timeout.describe());
    }

    if error.is_builder() {
        return ProviderError::new(
            Category::InvalidConfiguration,
            "Permintaan HTTP tidak valid.",
        );
    }

    if error.is_redirect() {
        return ProviderError::new(Category::BadRequest, "Terlalu banyak redirect.");
    }

    if error.is_request() {
        return ProviderError::new(Category::Network, Category::Network.describe());
    }

    // Sisa: kegagalan koneksi/TLS/DNS. Reqwest tidak membedakan TLS secara
    // stabil lintas backend, jadi pesannya ikut dicantumkan (sudah di-redact
    // oleh pemanggil bila relevan).
    let message = error.to_string().to_ascii_lowercase();
    if message.contains("certificate") || message.contains("tls") || message.contains("ssl") {
        return ProviderError::new(Category::Tls, Category::Tls.describe());
    }

    ProviderError::new(Category::Network, Category::Network.describe())
}

/// Menyiapkan klien dengan alamat DNS yang sudah divalidasi dan dipin.
async fn build_client(request: &HttpRequest) -> Result<Client, ProviderError> {
    let host = request
        .url
        .host_str()
        .ok_or_else(|| ProviderError::new(Category::InvalidConfiguration, "URL tanpa host."))?
        .to_string();

    let mut builder = Client::builder()
        .redirect(Policy::none())
        .timeout(Duration::from_millis(request.timeout_ms))
        // Koneksi baru per permintaan: tidak ada socket reuse lintas origin.
        .connect_timeout(Duration::from_millis(request.timeout_ms))
        .user_agent(concat!("velanawa/", env!("CARGO_PKG_VERSION")));

    if let Ok(address) = host.parse::<IpAddr>() {
        assert_addresses_allowed(&host, &[address], request.policy)?;
        return builder.build().map_err(|error| {
            ProviderError::new(Category::InvalidConfiguration, error.to_string())
        });
    }

    let port = request.url.port_or_known_default().unwrap_or(443);
    let resolved: Vec<SocketAddr> = tokio::net::lookup_host((host.as_str(), port))
        .await
        .map_err(|_| ProviderError::new(Category::Network, Category::Network.describe()))?
        .collect();

    if resolved.is_empty() {
        return Err(ProviderError::new(
            Category::Network,
            "DNS tidak mengembalikan alamat.",
        ));
    }

    let addresses: Vec<IpAddr> = resolved.iter().map(SocketAddr::ip).collect();
    assert_addresses_allowed(&host, &addresses, request.policy)?;

    // Pin setiap alamat yang sudah lolos pemeriksaan.
    for address in &resolved {
        builder = builder.resolve(&host, *address);
    }

    builder
        .build()
        .map_err(|error| ProviderError::new(Category::InvalidConfiguration, error.to_string()))
}

/// Permintaan HTTP dengan redirect yang divalidasi per lompatan.
pub async fn request_http(request: HttpRequest) -> Result<Response, ProviderError> {
    let client = build_client(&request).await?;

    let mut url = request.url.clone();
    let mut method = request.method.clone();
    let mut body = request.body.clone();

    for redirect_count in 0..=request.max_redirects {
        let mut builder = client.request(method.clone(), url.clone());
        for (name, value) in &request.headers {
            builder = builder.header(name, value);
        }
        if let Some(payload) = &body {
            builder = builder.body(payload.clone());
        }

        let response = builder.send().await.map_err(transport_error)?;
        let status = response.status().as_u16();

        if !is_redirect(status) {
            return Ok(response);
        }

        let location = response
            .headers()
            .get(reqwest::header::LOCATION)
            .and_then(|value| value.to_str().ok())
            .ok_or_else(|| {
                ProviderError::new(Category::BadRequest, "Redirect tanpa header Location.")
            })?;

        if redirect_count >= request.max_redirects {
            return Err(ProviderError::new(
                Category::BadRequest,
                "Terlalu banyak redirect.",
            ));
        }

        let next = url.join(location).map_err(|_| {
            ProviderError::new(Category::BadRequest, "Redirect ke URL tidak valid.")
        })?;
        let next = validate_redirect_url(next.as_str(), request.policy)?;

        // Redirect lintas origin ditolak seluruhnya (bukan hanya membuang header
        // otorisasi) karena header kustom bisa saja berisi credential.
        if next.origin() != url.origin() {
            return Err(ProviderError::new(
                Category::BadRequest,
                "Redirect lintas origin ditolak demi keamanan credential.",
            ));
        }

        if status == 303 || (method == Method::POST && matches!(status, 301 | 302)) {
            method = Method::GET;
            body = None;
        }

        url = next;
    }

    Err(ProviderError::new(
        Category::BadRequest,
        "Terlalu banyak redirect.",
    ))
}

/// Membaca body dengan batas ukuran; dipakai untuk JSON dan body error.
pub async fn read_limited_text(
    response: Response,
    max_bytes: usize,
) -> Result<String, ProviderError> {
    let bytes = response
        .bytes()
        .await
        .map_err(|error| ProviderError::new(Category::StreamInterrupted, error.to_string()))?;

    if bytes.len() > max_bytes {
        return Err(ProviderError::new(
            Category::ResponseTooLarge,
            "Respons melebihi batas ukuran.",
        ));
    }

    Ok(String::from_utf8_lossy(&bytes).to_string())
}

/// Ringkasan body error yang sudah dipotong, disanitasi, dan di-redact.
pub async fn read_error_body(response: Response, redactor: &Redactor) -> String {
    let text = match read_limited_text(response, 16 * 1024).await {
        Ok(text) => text,
        Err(_) => return String::new(),
    };

    truncate(&sanitize(&redactor.redact(text.trim())), 400)
}

/// Error HTTP non-2xx dengan kategori, status, dan body yang aman.
pub async fn status_error(response: Response, redactor: &Redactor) -> ProviderError {
    let status = response.status().as_u16();
    let category = classify_status(status);
    let body = read_error_body(response, redactor).await;
    let message = format!(
        "{} (HTTP {status}){}",
        category.describe(),
        if body.is_empty() {
            String::new()
        } else {
            format!(": {body}")
        }
    );

    ProviderError::with_status(category, status, message)
}

/// Melempar error untuk respons non-2xx; selain itu mengembalikan respons.
pub async fn ensure_ok(response: Response, redactor: &Redactor) -> Result<Response, ProviderError> {
    if response.status().is_success() {
        return Ok(response);
    }

    Err(status_error(response, redactor).await)
}

/// Apakah content-type menandakan SSE.
pub fn is_event_stream(headers: &reqwest::header::HeaderMap) -> bool {
    headers
        .get(reqwest::header::CONTENT_TYPE)
        .and_then(|value| value.to_str().ok())
        .is_some_and(|value| value.to_ascii_lowercase().contains("text/event-stream"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn redirect_status_dikenali() {
        assert!(is_redirect(301));
        assert!(is_redirect(307));
        assert!(!is_redirect(200));
        assert!(!is_redirect(400));
    }

    #[test]
    fn content_type_sse_dikenali() {
        let mut headers = reqwest::header::HeaderMap::new();
        headers.insert(
            reqwest::header::CONTENT_TYPE,
            "text/event-stream; charset=utf-8".parse().unwrap(),
        );
        assert!(is_event_stream(&headers));

        let mut json = reqwest::header::HeaderMap::new();
        json.insert(
            reqwest::header::CONTENT_TYPE,
            "application/json".parse().unwrap(),
        );
        assert!(!is_event_stream(&json));
    }
}
