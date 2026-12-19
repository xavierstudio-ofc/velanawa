// © 2026 Velanawa · Dibuat oleh Xavier · MIT License · VLNW-XVR-20261214

//! Validasi URL endpoint provider.
//!
//! Paritas dengan `src/provider/url-policy.ts`: HTTPS saja, kecuali loopback
//! dengan `--allow-insecure-http`; IP private hanya boleh bila
//! `--allow-private-network`; alamat metadata cloud tidak pernah boleh.
//!
//! Berbeda dari versi Node yang hanya memeriksa IP literal, di sini hasil
//! resolusi DNS **juga** diperiksa dan alamatnya di-pin ke koneksi (lihat
//! `http.rs`) sehingga DNS rebinding tidak membuka celah.

use url::Url;

use crate::provider::errors::{Category, ProviderError};

#[derive(Debug, Clone, Copy, Default)]
pub struct UrlPolicyOptions {
    pub allow_insecure_http: bool,
    pub allow_private_network: bool,
}

fn invalid(message: impl Into<String>) -> ProviderError {
    ProviderError::new(Category::InvalidConfiguration, message)
}

fn strip_brackets(host: &str) -> &str {
    host.trim_start_matches('[').trim_end_matches(']')
}

/// Apakah host menunjuk ke loopback (`localhost`, `127.0.0.0/8`, `::1`).
pub fn is_loopback_host(hostname: &str) -> bool {
    let host = strip_brackets(hostname).to_ascii_lowercase();

    if host == "localhost" || host == "localhost.localdomain" || host.ends_with(".localhost") {
        return true;
    }

    match host.parse::<std::net::IpAddr>() {
        Ok(std::net::IpAddr::V4(v4)) => v4.is_loopback(),
        Ok(std::net::IpAddr::V6(v6)) => v6.is_loopback(),
        Err(_) => false,
    }
}

fn ipv4_is_private(address: std::net::Ipv4Addr) -> bool {
    let [first, second, third, _] = address.octets();

    // Loopback, private, link-local, CGNAT, dokumentasi, benchmark, multicast.
    first == 0
        || first == 10
        || first == 127
        || (first == 169 && second == 254)
        || (first == 172 && (16..=31).contains(&second))
        || (first == 192 && second == 168)
        || (first == 100 && (64..=127).contains(&second))
        || (first == 192 && second == 0 && (third == 0 || third == 2))
        || (first == 198 && (second == 18 || second == 19))
        || (first == 198 && second == 51 && third == 100)
        || (first == 203 && second == 0 && third == 113)
        || first >= 224
}

/// Alamat private/link-local yang tidak boleh dihubungi secara default.
pub fn is_private_address(address: &str) -> bool {
    match strip_brackets(address).parse::<std::net::IpAddr>() {
        Ok(std::net::IpAddr::V4(v4)) => ipv4_is_private(v4),
        Ok(std::net::IpAddr::V6(v6)) => {
            v6.is_loopback()
                || v6.is_unspecified()
                // Unique local fc00::/7 dan link-local fe80::/10.
                || (v6.segments()[0] & 0xfe00) == 0xfc00
                || (v6.segments()[0] & 0xffc0) == 0xfe80
                // IPv4-mapped (::ffff:a.b.c.d) harus dinilai sebagai IPv4.
                || v6
                    .to_ipv4_mapped()
                    .is_some_and(ipv4_is_private)
        }
        Err(_) => false,
    }
}

/// Alamat metadata cloud yang tidak pernah diizinkan.
pub fn is_metadata_address(address: &str) -> bool {
    matches!(
        strip_brackets(address),
        "169.254.169.254" | "169.254.170.2" | "100.100.100.200" | "fd00:ec2::254"
    )
}

fn enforce_transport(url: &Url, options: UrlPolicyOptions) -> Result<(), ProviderError> {
    match url.scheme() {
        "https" => Ok(()),
        "http" => {
            if !options.allow_insecure_http {
                return Err(invalid(
                    "HTTP tidak diizinkan; gunakan HTTPS atau aktifkan allowInsecureHttp.",
                ));
            }

            if !is_loopback_host(url.host_str().unwrap_or_default()) {
                return Err(invalid("HTTP hanya diizinkan untuk localhost/loopback."));
            }

            Ok(())
        }
        other => Err(invalid(format!(
            "Skema URL harus https (atau http untuk loopback): {other}:"
        ))),
    }
}

/// Memeriksa IP literal pada URL. Metadata cloud selalu ditolak, termasuk saat
/// `allow_private_network` aktif.
pub fn assert_host_allowed(hostname: &str, options: UrlPolicyOptions) -> Result<(), ProviderError> {
    let host = strip_brackets(hostname);

    if is_metadata_address(host) {
        return Err(ProviderError::new(
            Category::InvalidConfiguration,
            "Alamat metadata cloud diblokir.",
        ));
    }

    if host.parse::<std::net::IpAddr>().is_err() || options.allow_private_network {
        return Ok(());
    }

    if is_private_address(host) && !is_loopback_host(host) {
        return Err(ProviderError::new(
            Category::InvalidConfiguration,
            "IP private diblokir; aktifkan allowPrivateNetwork bila disengaja.",
        ));
    }

    Ok(())
}

/// Memvalidasi `baseUrl` provider; URL tanpa trailing slash.
pub fn validate_base_url(raw: &str, options: UrlPolicyOptions) -> Result<Url, ProviderError> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(invalid("baseUrl tidak boleh kosong."));
    }

    // Jangan menggemakan URL mentah: bisa saja berisi credential pengguna.
    let mut url = Url::parse(trimmed).map_err(|_| invalid("URL tidak valid."))?;

    if !url.username().is_empty() || url.password().is_some() {
        return Err(invalid("baseUrl tidak boleh berisi username/password."));
    }

    if url.query().is_some() || url.fragment().is_some() {
        return Err(invalid("baseUrl tidak boleh berisi query atau fragment."));
    }

    enforce_transport(&url, options)?;
    assert_host_allowed(url.host_str().unwrap_or_default(), options)?;

    let path = url.path().trim_end_matches('/').to_string();
    url.set_path(if path.is_empty() { "/" } else { &path });
    Ok(url)
}

/// Validasi URL redirect; query boleh, credential tidak.
pub fn validate_redirect_url(raw: &str, options: UrlPolicyOptions) -> Result<Url, ProviderError> {
    let url = Url::parse(raw).map_err(|_| invalid("URL tidak valid."))?;

    if !url.username().is_empty() || url.password().is_some() {
        return Err(ProviderError::new(
            Category::BadRequest,
            "Redirect berisi credential di URL dan ditolak.",
        ));
    }

    if is_metadata_address(url.host_str().unwrap_or_default()) {
        return Err(ProviderError::new(
            Category::BadRequest,
            "Redirect ke alamat metadata cloud diblokir.",
        ));
    }

    enforce_transport(&url, options)
        .map_err(|error| ProviderError::new(Category::BadRequest, error.message))?;

    let host = strip_brackets(url.host_str().unwrap_or_default());
    if host.parse::<std::net::IpAddr>().is_ok()
        && is_private_address(host)
        && !is_loopback_host(host)
        && !options.allow_private_network
    {
        return Err(ProviderError::new(
            Category::BadRequest,
            "Redirect ke alamat private ditolak.",
        ));
    }

    Ok(url)
}

/// Memeriksa hasil resolusi DNS agar hostname tidak berujung ke jaringan privat.
///
/// Metadata cloud diperiksa lebih dulu: `allow_private_network` tidak boleh
/// membuka akses ke endpoint metadata.
pub fn assert_addresses_allowed(
    hostname: &str,
    addresses: &[std::net::IpAddr],
    options: UrlPolicyOptions,
) -> Result<(), ProviderError> {
    for address in addresses {
        if is_metadata_address(&address.to_string()) {
            return Err(ProviderError::new(
                Category::InvalidConfiguration,
                "Host mengarah ke alamat metadata cloud dan diblokir.",
            ));
        }
    }

    if options.allow_private_network || is_loopback_host(hostname) {
        return Ok(());
    }

    for address in addresses {
        if is_private_address(&address.to_string()) {
            return Err(ProviderError::new(
                Category::InvalidConfiguration,
                format!("Host {hostname} mengarah ke alamat private ({address}) dan diblokir."),
            ));
        }
    }

    Ok(())
}

/// Menggabungkan baseUrl dengan path endpoint.
pub fn join_endpoint(base_url: &str, path: &str) -> Result<Url, ProviderError> {
    let base = base_url.trim_end_matches('/');
    let suffix = path.trim_start_matches('/');
    Url::parse(&format!("{base}/{suffix}")).map_err(|_| invalid("URL endpoint tidak valid."))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn policy() -> UrlPolicyOptions {
        UrlPolicyOptions::default()
    }

    fn insecure() -> UrlPolicyOptions {
        UrlPolicyOptions {
            allow_insecure_http: true,
            allow_private_network: false,
        }
    }

    #[test]
    fn https_publik_diterima() {
        assert!(validate_base_url("https://api.openai.com/v1", policy()).is_ok());
    }

    #[test]
    fn http_publik_ditolak() {
        assert!(validate_base_url("http://api.openai.com/v1", policy()).is_err());
    }

    #[test]
    fn http_loopback_perlu_flag() {
        assert!(validate_base_url("http://localhost:20128/v1", policy()).is_err());
        assert!(validate_base_url("http://localhost:20128/v1", insecure()).is_ok());
        assert!(validate_base_url("http://127.0.0.1:8080/v1", insecure()).is_ok());
    }

    #[test]
    fn http_loopback_tidak_boleh_host_lain() {
        let allowed = UrlPolicyOptions {
            allow_insecure_http: true,
            allow_private_network: true,
        };
        assert!(validate_base_url("http://192.168.1.5:8080/v1", allowed).is_err());
    }

    #[test]
    fn jaringan_private_perlu_flag() {
        assert!(validate_base_url("https://10.0.0.5/v1", policy()).is_err());
        let allowed = UrlPolicyOptions {
            allow_insecure_http: false,
            allow_private_network: true,
        };
        assert!(validate_base_url("https://10.0.0.5/v1", allowed).is_ok());
    }

    #[test]
    fn metadata_cloud_selalu_ditolak() {
        let allowed = UrlPolicyOptions {
            allow_insecure_http: true,
            allow_private_network: true,
        };
        for url in [
            "https://169.254.169.254/latest",
            "https://100.100.100.200/v1",
        ] {
            assert!(
                validate_base_url(url, allowed).is_err(),
                "{url} harus ditolak"
            );
        }
    }

    #[test]
    fn protokol_lain_ditolak() {
        assert!(validate_base_url("ftp://contoh.com/v1", policy()).is_err());
        assert!(validate_base_url("contoh.com/v1", policy()).is_err());
    }

    #[test]
    fn credential_di_url_ditolak() {
        assert!(validate_base_url("https://user:pass@api.openai.com/v1", policy()).is_err());
    }

    #[test]
    fn query_dan_fragment_ditolak() {
        assert!(validate_base_url("https://api.openai.com/v1?x=1", policy()).is_err());
        assert!(validate_base_url("https://api.openai.com/v1#x", policy()).is_err());
    }

    #[test]
    fn join_endpoint_membersihkan_slash() {
        let url = join_endpoint("https://api.contoh.com/v1/", "/chat/completions").unwrap();
        assert_eq!(url.as_str(), "https://api.contoh.com/v1/chat/completions");
    }

    #[test]
    fn dns_ke_private_diblokir() {
        let address: std::net::IpAddr = "10.1.2.3".parse().unwrap();
        assert!(assert_addresses_allowed("contoh.com", &[address], policy()).is_err());
        assert!(assert_addresses_allowed(
            "contoh.com",
            &[address],
            UrlPolicyOptions {
                allow_insecure_http: false,
                allow_private_network: true
            }
        )
        .is_ok());
    }

    #[test]
    fn dns_ke_metadata_selalu_diblokir() {
        let address: std::net::IpAddr = "169.254.169.254".parse().unwrap();
        let allowed = UrlPolicyOptions {
            allow_insecure_http: true,
            allow_private_network: true,
        };
        assert!(assert_addresses_allowed("contoh.com", &[address], allowed).is_err());
    }
}
