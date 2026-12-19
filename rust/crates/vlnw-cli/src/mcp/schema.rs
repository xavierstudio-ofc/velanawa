// © 2026 Velanawa · Dibuat oleh Xavier · MIT License · VLNW-XVR-20261214

//! Validasi `mcp.json`.
//!
//! Paritas dengan `src/mcp/schema.ts`: field tak dikenal ditolak, nilai env
//! wajib referensi `env:NAMA`, dan nama server tidak boleh memuat karakter
//! kontrol.

use serde_json::{Map, Value};

use crate::mcp::{McpConfig, McpError, McpPermission, McpServerConfig, McpTransport};

pub const MCP_MAX_SERVERS: usize = 32;
pub const MCP_MAX_ARGS: usize = 64;
pub const MCP_MAX_ARG_LENGTH: usize = 2_048;
pub const MCP_MAX_ENV_ENTRIES: usize = 32;
pub const MCP_MIN_TIMEOUT_MS: u64 = 1_000;
pub const MCP_MAX_TIMEOUT_MS: u64 = 600_000;

const SERVER_FIELDS: [&str; 13] = [
    "id",
    "name",
    "transport",
    "command",
    "args",
    "env",
    "url",
    "headers",
    "allowInsecureHttp",
    "allowPrivateNetwork",
    "permission",
    "enabled",
    "timeoutMs",
];

fn invalid(message: impl Into<String>) -> McpError {
    McpError::new("ERR_MCP_CONFIG_INVALID", message)
}

fn valid_server_id(id: &str) -> bool {
    let bytes = id.as_bytes();
    if bytes.is_empty() || bytes.len() > 32 {
        return false;
    }
    if !(bytes[0].is_ascii_lowercase() || bytes[0].is_ascii_digit()) {
        return false;
    }
    bytes[1..].iter().all(|byte| {
        byte.is_ascii_lowercase() || byte.is_ascii_digit() || *byte == b'-' || *byte == b'_'
    })
}

fn valid_env_name(name: &str) -> bool {
    let mut bytes = name.bytes();
    match bytes.next() {
        Some(first) if first.is_ascii_alphabetic() || first == b'_' => {}
        _ => return false,
    }
    bytes.all(|byte| byte.is_ascii_alphanumeric() || byte == b'_')
}

/// Karakter kontrol C0/C1 dilarang pada teks tampilan.
fn has_control(text: &str) -> bool {
    text.chars().any(|character| {
        let code = character as u32;
        code < 0x20 || (0x7f..=0x9f).contains(&code)
    })
}

fn text_field(object: &Map<String, Value>, key: &str) -> Option<String> {
    object.get(key).and_then(Value::as_str).map(str::to_string)
}

/// Memvalidasi satu entri server MCP.
pub fn parse_server(input: &Value) -> Result<McpServerConfig, McpError> {
    let Some(object) = input.as_object() else {
        return Err(invalid(
            "Konfigurasi server MCP tidak valid: (root): harus objek",
        ));
    };

    for key in object.keys() {
        if !SERVER_FIELDS.contains(&key.as_str()) {
            return Err(invalid(format!(
                "Konfigurasi server MCP tidak valid: {key}: field tidak dikenal"
            )));
        }
    }

    let id = text_field(object, "id").unwrap_or_default();
    if !valid_server_id(&id) {
        return Err(invalid(
            "Konfigurasi server MCP tidak valid: id: id server harus huruf kecil, angka, - atau _ (maksimal 32 karakter)",
        ));
    }

    let name = text_field(object, "name").unwrap_or_default();
    if name.is_empty() || name.chars().count() > 120 {
        return Err(invalid(
            "Konfigurasi server MCP tidak valid: name: nama server 1..120 karakter",
        ));
    }
    if has_control(&name) {
        return Err(invalid(
            "Konfigurasi server MCP tidak valid: name: nama server mengandung karakter kontrol",
        ));
    }

    let transport = match text_field(object, "transport").as_deref() {
        Some("stdio") => McpTransport::Stdio,
        Some("sse") => McpTransport::Sse,
        Some("streamable-http") | Some("http") => McpTransport::StreamableHttp,
        Some(other) => {
            return Err(invalid(format!(
                "Konfigurasi server MCP tidak valid: transport: transport \"{other}\" tidak didukung (gunakan stdio, sse, atau streamable-http)"
            )))
        }
        None => {
            return Err(invalid(
                "Konfigurasi server MCP tidak valid: transport: wajib ada",
            ))
        }
    };

    let command = text_field(object, "command").unwrap_or_default();
    if transport == McpTransport::Stdio {
        if command.trim().is_empty() || command.chars().count() > 1_024 {
            return Err(invalid(
                "Konfigurasi server MCP tidak valid: command: command wajib diisi untuk transport stdio",
            ));
        }
        if has_control(&command) {
            return Err(invalid(
                "Konfigurasi server MCP tidak valid: command: command mengandung karakter kontrol",
            ));
        }
    }

    let url = text_field(object, "url").filter(|value| !value.trim().is_empty());
    let allow_insecure_http = object
        .get("allowInsecureHttp")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let allow_private_network = object
        .get("allowPrivateNetwork")
        .and_then(Value::as_bool)
        .unwrap_or(false);

    if transport != McpTransport::Stdio {
        let Some(ref raw_url) = url else {
            return Err(invalid(
                "Konfigurasi server MCP tidak valid: url: url wajib diisi untuk transport sse/streamable-http",
            ));
        };
        crate::provider::url_policy::validate_base_url(
            raw_url,
            crate::provider::url_policy::UrlPolicyOptions {
                allow_insecure_http,
                allow_private_network,
            },
        )
        .map_err(|error| {
            invalid(format!(
                "Konfigurasi server MCP tidak valid: url: {}",
                error.message
            ))
        })?;
    }

    let mut headers = std::collections::BTreeMap::new();
    if let Some(raw) = object.get("headers") {
        let Some(map) = raw.as_object() else {
            return Err(invalid(
                "Konfigurasi server MCP tidak valid: headers: harus objek",
            ));
        };
        if map.len() > MCP_MAX_ENV_ENTRIES {
            return Err(invalid(format!(
                "Konfigurasi server MCP tidak valid: headers: melebihi {MCP_MAX_ENV_ENTRIES} entri"
            )));
        }
        for (key, value) in map {
            let Some(text) = value.as_str() else {
                return Err(invalid(format!(
                    "Konfigurasi server MCP tidak valid: headers.{key}: nilai harus string"
                )));
            };
            let reference = text.strip_prefix("env:").unwrap_or("");
            if !valid_env_name(reference) {
                return Err(invalid(format!(
                    "Konfigurasi server MCP tidak valid: headers.{key}: nilai header wajib referensi env:NAMA_VARIABEL (secret plaintext ditolak)"
                )));
            }
            headers.insert(key.clone(), text.to_string());
        }
    }

    let mut args = Vec::new();
    if let Some(raw) = object.get("args") {
        let Some(list) = raw.as_array() else {
            return Err(invalid(
                "Konfigurasi server MCP tidak valid: args: harus array",
            ));
        };
        if list.len() > MCP_MAX_ARGS {
            return Err(invalid(format!(
                "Konfigurasi server MCP tidak valid: args: args melebihi {MCP_MAX_ARGS} entri"
            )));
        }
        for entry in list {
            let Some(text) = entry.as_str() else {
                return Err(invalid(
                    "Konfigurasi server MCP tidak valid: args: argumen harus string",
                ));
            };
            if text.chars().count() > MCP_MAX_ARG_LENGTH {
                return Err(invalid(format!(
                    "Konfigurasi server MCP tidak valid: args: argumen melebihi {MCP_MAX_ARG_LENGTH} karakter"
                )));
            }
            if text.contains('\u{0}') {
                return Err(invalid(
                    "Konfigurasi server MCP tidak valid: args: argumen mengandung karakter NUL",
                ));
            }
            args.push(text.to_string());
        }
    }

    let mut env = std::collections::BTreeMap::new();
    if let Some(raw) = object.get("env") {
        let Some(map) = raw.as_object() else {
            return Err(invalid(
                "Konfigurasi server MCP tidak valid: env: harus objek",
            ));
        };
        if map.len() > MCP_MAX_ENV_ENTRIES {
            return Err(invalid(format!(
                "Konfigurasi server MCP tidak valid: env: env melebihi {MCP_MAX_ENV_ENTRIES} entri"
            )));
        }
        for (key, value) in map {
            if !valid_env_name(key) || key.chars().count() > 128 {
                return Err(invalid(format!(
                    "Konfigurasi server MCP tidak valid: env.{key}: nama variabel env tidak valid"
                )));
            }
            let Some(text) = value.as_str() else {
                return Err(invalid(format!(
                    "Konfigurasi server MCP tidak valid: env.{key}: nilai harus string"
                )));
            };
            if text.is_empty() || text.chars().count() > 256 {
                return Err(invalid(format!(
                    "Konfigurasi server MCP tidak valid: env.{key}: nilai 1..256 karakter"
                )));
            }
            let reference = text.strip_prefix("env:").unwrap_or("");
            if !valid_env_name(reference) {
                return Err(invalid(format!(
                    "Konfigurasi server MCP tidak valid: env.{key}: nilai env harus referensi env:NAMA_VARIABEL (secret plaintext ditolak)"
                )));
            }
            env.insert(key.clone(), text.to_string());
        }
    }

    let permission = match text_field(object, "permission").as_deref() {
        None | Some("ask") => McpPermission::Ask,
        Some("deny") => McpPermission::Deny,
        Some(other) => {
            return Err(invalid(format!(
                "Konfigurasi server MCP tidak valid: permission: \"{other}\" tidak didukung"
            )))
        }
    };

    let enabled = match object.get("enabled") {
        None => false,
        Some(Value::Bool(value)) => *value,
        Some(_) => {
            return Err(invalid(
                "Konfigurasi server MCP tidak valid: enabled: harus boolean",
            ))
        }
    };

    let timeout_ms = match object.get("timeoutMs") {
        None => crate::mcp::DEFAULT_MCP_TIMEOUT_MS,
        Some(value) => {
            let Some(number) = value.as_u64() else {
                return Err(invalid(
                    "Konfigurasi server MCP tidak valid: timeoutMs: harus integer",
                ));
            };
            if !(MCP_MIN_TIMEOUT_MS..=MCP_MAX_TIMEOUT_MS).contains(&number) {
                return Err(invalid(format!(
                    "Konfigurasi server MCP tidak valid: timeoutMs: {MCP_MIN_TIMEOUT_MS}..{MCP_MAX_TIMEOUT_MS}"
                )));
            }
            number
        }
    };

    Ok(McpServerConfig {
        id,
        name,
        transport,
        command,
        args,
        env,
        url,
        headers,
        allow_insecure_http,
        allow_private_network,
        permission,
        enabled,
        timeout_ms,
    })
}

/// Memvalidasi seluruh `mcp.json`.
pub fn parse_config(input: &Value) -> Result<McpConfig, McpError> {
    let Some(object) = input.as_object() else {
        return Err(invalid("Konfigurasi MCP tidak valid: (root): harus objek"));
    };

    for key in object.keys() {
        if key != "schemaVersion" && key != "servers" {
            return Err(invalid(format!(
                "Konfigurasi MCP tidak valid: {key}: field tidak dikenal"
            )));
        }
    }

    match object.get("schemaVersion") {
        Some(Value::Number(number)) if number.as_u64() == Some(1) => {}
        _ => {
            return Err(invalid(
                "Konfigurasi MCP tidak valid: schemaVersion: harus 1",
            ))
        }
    }

    let mut servers = Vec::new();
    if let Some(raw) = object.get("servers") {
        let Some(list) = raw.as_array() else {
            return Err(invalid("Konfigurasi MCP tidak valid: servers: harus array"));
        };
        if list.len() > MCP_MAX_SERVERS {
            return Err(invalid(format!(
                "Konfigurasi MCP tidak valid: servers: melebihi {MCP_MAX_SERVERS} server"
            )));
        }

        for (index, entry) in list.iter().enumerate() {
            let server = parse_server(entry).map_err(|error| {
                invalid(error.message.replacen(
                    "Konfigurasi server MCP tidak valid: ",
                    &format!("Konfigurasi MCP tidak valid: servers.{index}."),
                    1,
                ))
            })?;
            if servers
                .iter()
                .any(|existing: &McpServerConfig| existing.id == server.id)
            {
                return Err(invalid(format!(
                    "Konfigurasi MCP tidak valid: servers.{index}.id: id server duplikat: {}",
                    server.id
                )));
            }
            servers.push(server);
        }
    }

    Ok(McpConfig {
        schema_version: 1,
        servers,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn server(id: &str) -> Value {
        json!({
            "id": id,
            "name": "Contoh",
            "transport": "stdio",
            "command": "node",
            "args": ["server.js"],
        })
    }

    #[test]
    fn default_diisi_dari_nilai_aman() {
        let parsed = parse_server(&server("contoh")).unwrap();
        assert_eq!(parsed.permission, McpPermission::Ask);
        assert!(!parsed.enabled);
        assert_eq!(parsed.timeout_ms, 30_000);
        assert_eq!(parsed.args, vec!["server.js"]);
        assert!(parsed.env.is_empty());
    }

    #[test]
    fn field_tak_dikenal_ditolak() {
        let mut input = server("contoh");
        input["tambahan"] = json!(1);
        assert!(parse_server(&input).is_err());
    }

    #[test]
    fn id_server_divalidasi() {
        assert!(parse_server(&server("Contoh")).is_err());
        assert!(parse_server(&server("")).is_err());
        assert!(parse_server(&server(&"a".repeat(33))).is_err());
        assert!(parse_server(&server("ok_1-x")).is_ok());
    }

    #[test]
    fn env_wajib_referensi() {
        let mut input = server("contoh");
        input["env"] = json!({ "TOKEN": "plaintext" });
        let error = parse_server(&input).unwrap_err();
        assert!(
            error.message.contains("env:NAMA_VARIABEL"),
            "{}",
            error.message
        );

        input["env"] = json!({ "TOKEN": "env:CONTOH_TOKEN" });
        assert!(parse_server(&input).is_ok());
    }

    #[test]
    fn timeout_dan_permission_dibatasi() {
        let mut input = server("contoh");
        input["timeoutMs"] = json!(10);
        assert!(parse_server(&input).is_err());

        input["timeoutMs"] = json!(30_000);
        input["permission"] = json!("allow");
        assert!(parse_server(&input).is_err());
    }

    #[test]
    fn config_menolak_duplikat_dan_schema_lain() {
        let config = json!({
            "schemaVersion": 1,
            "servers": [server("a"), server("a")],
        });
        let error = parse_config(&config).unwrap_err();
        assert!(error.message.contains("duplikat"), "{}", error.message);

        let wrong = json!({ "schemaVersion": 2, "servers": [] });
        assert!(parse_config(&wrong).is_err());

        let empty = json!({ "schemaVersion": 1 });
        assert!(parse_config(&empty).unwrap().servers.is_empty());
    }
}
