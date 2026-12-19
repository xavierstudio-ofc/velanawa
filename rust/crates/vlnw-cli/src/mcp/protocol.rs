// Â© 2026 Velanawa Â· Dibuat oleh Xavier Â· MIT License Â· VLNW-XVR-20261214

//! Validasi protokol MCP \`2025-06-18\` dan sanitasi data dari server.
//!
//! Paritas dengan \`src/mcp/protocol.ts\`. Semua payload server adalah data
//! tidak tepercaya: bentuk respons divalidasi ketat, schema tool dibatasi ke
//! subset JSON Schema yang dipakai Velanawa, dan teks dibersihkan.

use serde_json::{json, Map, Value};

use crate::mcp::{
    McpDiscoveredTool, McpError, McpInitializeResult, McpServerInfo, McpToolCallOutcome,
    MCP_PROTOCOL_VERSION,
};
use crate::provider::redact::{redact, truncate};
use crate::terminal::sanitize;

pub const MAX_SCHEMA_DEPTH: usize = 16;
pub const MAX_SCHEMA_NODES: usize = 512;
pub const MAX_SCHEMA_PROPERTIES: usize = 128;
pub const MAX_SCHEMA_CHARS: usize = 32_768;
pub const MAX_ENUM_VALUES: usize = 64;
pub const MAX_TOOLS_PER_PAGE: usize = 256;
pub const MAX_CONTENT_ITEMS: usize = 256;
pub const MAX_OUTPUT_CHARS: usize = 262_144;

const SCHEMA_TYPES: [&str; 7] = [
    "object", "array", "string", "number", "integer", "boolean", "null",
];
const DANGEROUS_KEYS: [&str; 3] = ["__proto__", "constructor", "prototype"];

pub fn is_record(value: &Value) -> bool {
    value.is_object()
}

fn clean_text(value: &str, max_length: usize) -> String {
    truncate(sanitize(value).trim(), max_length)
}

fn protocol_error(reason: &str) -> McpError {
    McpError::new(
        "ERR_MCP_PROTOCOL",
        format!("Pesan MCP tidak valid: {reason}."),
    )
}

fn schema_error(reason: &str) -> McpError {
    McpError::new(
        "ERR_MCP_TOOL_SCHEMA_INVALID",
        format!("inputSchema tool MCP tidak valid: {reason}."),
    )
}

/// Memvalidasi hasil \`initialize\` dan versi protokol yang dipilih server.
pub fn parse_initialize_result(raw: &Value) -> Result<McpInitializeResult, McpError> {
    let Some(object) = raw.as_object() else {
        return Err(protocol_error("hasil initialize harus objek"));
    };

    let Some(protocol_version) = object.get("protocolVersion").and_then(Value::as_str) else {
        return Err(protocol_error("protocolVersion tidak ada"));
    };
    if protocol_version.is_empty() {
        return Err(protocol_error("protocolVersion tidak ada"));
    }
    if protocol_version != MCP_PROTOCOL_VERSION {
        return Err(McpError::new(
            "ERR_MCP_VERSION_UNSUPPORTED",
            format!(
                "Server memilih protokol MCP \"{}\" yang tidak didukung; Velanawa hanya mendukung {MCP_PROTOCOL_VERSION}.",
                sanitize(protocol_version)
            ),
        ));
    }

    let Some(capabilities) = object.get("capabilities").filter(|value| is_record(value)) else {
        return Err(protocol_error("capabilities harus objek"));
    };

    let Some(info) = object.get("serverInfo").and_then(Value::as_object) else {
        return Err(protocol_error("serverInfo harus objek"));
    };

    let Some(name) = info.get("name").and_then(Value::as_str) else {
        return Err(protocol_error("serverInfo.name tidak valid"));
    };
    if name.trim().is_empty() {
        return Err(protocol_error("serverInfo.name tidak valid"));
    }

    let Some(version) = info.get("version").and_then(Value::as_str) else {
        return Err(protocol_error("serverInfo.version tidak valid"));
    };
    if version.is_empty() {
        return Err(protocol_error("serverInfo.version tidak valid"));
    }

    let title = match info.get("title") {
        None => None,
        Some(Value::String(text)) => Some(clean_text(text, 200)),
        Some(_) => return Err(protocol_error("serverInfo.title harus string")),
    };

    let instructions = match object.get("instructions") {
        None => None,
        Some(Value::String(text)) => Some(clean_text(text, 4_000)),
        Some(_) => return Err(protocol_error("instructions harus string")),
    };

    Ok(McpInitializeResult {
        protocol_version: protocol_version.to_string(),
        capabilities: capabilities.clone(),
        server_info: McpServerInfo {
            name: clean_text(name, 200),
            title,
            version: clean_text(version, 100),
        },
        instructions,
    })
}

/// Apakah server menyatakan capability \`tools\` pada hasil initialize.
pub fn server_supports_tools(init: &McpInitializeResult) -> bool {
    init.capabilities
        .as_object()
        .and_then(|object| object.get("tools"))
        .is_some_and(is_record)
}

#[derive(Debug, Clone)]
pub struct McpToolsListPage {
    pub tools: Vec<Value>,
    pub next_cursor: Option<String>,
}

/// Memvalidasi bentuk halaman \`tools/list\`; tiap tool divalidasi terpisah.
pub fn parse_tools_list_page(raw: &Value) -> Result<McpToolsListPage, McpError> {
    let Some(object) = raw.as_object() else {
        return Err(protocol_error("hasil tools/list harus objek"));
    };

    let Some(tools) = object.get("tools").and_then(Value::as_array) else {
        return Err(protocol_error(
            "hasil tools/list tidak memiliki array tools",
        ));
    };
    if tools.len() > MAX_TOOLS_PER_PAGE {
        return Err(protocol_error(&format!(
            "jumlah tool per halaman melebihi {MAX_TOOLS_PER_PAGE}"
        )));
    }

    let next_cursor = match object.get("nextCursor") {
        None => None,
        Some(Value::String(text)) => {
            if text.is_empty() || text.chars().count() > 1_024 {
                return Err(protocol_error("nextCursor tidak valid"));
            }
            Some(text.clone())
        }
        Some(_) => return Err(protocol_error("nextCursor tidak valid")),
    };

    Ok(McpToolsListPage {
        tools: tools.clone(),
        next_cursor,
    })
}

const MAX_REQUIRED_LEN: usize = 128;

struct SchemaState {
    nodes: usize,
}

fn sanitize_type(raw: &Value) -> Result<Value, McpError> {
    match raw {
        Value::String(text) => {
            if !SCHEMA_TYPES.contains(&text.as_str()) {
                return Err(schema_error(&format!(
                    "tipe \"{}\" tidak didukung",
                    sanitize(text)
                )));
            }
            Ok(raw.clone())
        }
        Value::Array(entries) => {
            if entries.is_empty() || entries.len() > SCHEMA_TYPES.len() {
                return Err(schema_error("array type tidak valid"));
            }
            let mut seen: Vec<String> = Vec::new();
            for entry in entries {
                let Some(text) = entry.as_str() else {
                    return Err(schema_error("array type berisi tipe tidak valid/duplikat"));
                };
                if !SCHEMA_TYPES.contains(&text) || seen.iter().any(|known| known == text) {
                    return Err(schema_error("array type berisi tipe tidak valid/duplikat"));
                }
                seen.push(text.to_string());
            }
            Ok(raw.clone())
        }
        _ => Err(schema_error("type harus string atau array string")),
    }
}

fn sanitize_enum(raw: &Value) -> Result<Value, McpError> {
    let Some(entries) = raw.as_array() else {
        return Err(schema_error("enum harus array 1..64 nilai"));
    };
    if entries.is_empty() || entries.len() > MAX_ENUM_VALUES {
        return Err(schema_error("enum harus array 1..64 nilai"));
    }

    let mut values = Vec::with_capacity(entries.len());
    for entry in entries {
        match entry {
            Value::String(text) => {
                if has_terminal_control(text) {
                    return Err(schema_error("nilai enum mengandung karakter terlarang"));
                }
                values.push(entry.clone());
            }
            Value::Bool(_) | Value::Null => values.push(entry.clone()),
            Value::Number(number) => {
                let finite = number.as_f64().is_some_and(f64::is_finite);
                if !finite {
                    return Err(schema_error("nilai enum harus primitif JSON"));
                }
                values.push(entry.clone());
            }
            _ => return Err(schema_error("nilai enum harus primitif JSON")),
        }
    }

    Ok(Value::Array(values))
}

fn has_terminal_control(text: &str) -> bool {
    text.chars()
        .any(|character| character.is_control() || (0x7f..=0x9f).contains(&(character as u32)))
}

fn sanitize_schema_node(
    raw: &Value,
    depth: usize,
    state: &mut SchemaState,
) -> Result<Value, McpError> {
    if depth > MAX_SCHEMA_DEPTH {
        return Err(schema_error("kedalaman schema melebihi batas"));
    }
    let Some(object) = raw.as_object() else {
        return Err(schema_error("node schema harus objek"));
    };

    state.nodes += 1;
    if state.nodes > MAX_SCHEMA_NODES {
        return Err(schema_error("jumlah node schema melebihi batas"));
    }

    let mut out = Map::new();

    if let Some(description) = object.get("description").and_then(Value::as_str) {
        out.insert("description".into(), json!(clean_text(description, 500)));
    }
    if let Some(title) = object.get("title").and_then(Value::as_str) {
        out.insert("title".into(), json!(clean_text(title, 200)));
    }
    if let Some(kind) = object.get("type") {
        out.insert("type".into(), sanitize_type(kind)?);
    }
    if let Some(values) = object.get("enum") {
        out.insert("enum".into(), sanitize_enum(values)?);
    }

    if let Some(properties) = object.get("properties") {
        let Some(map) = properties.as_object() else {
            return Err(schema_error("properties harus objek"));
        };
        if map.len() > MAX_SCHEMA_PROPERTIES {
            return Err(schema_error(&format!(
                "jumlah properties melebihi {MAX_SCHEMA_PROPERTIES}"
            )));
        }
        let mut sanitized = Map::new();
        for (key, child) in map {
            if key.is_empty() || key.chars().count() > MAX_REQUIRED_LEN || has_terminal_control(key)
            {
                return Err(schema_error("nama properti tidak valid"));
            }
            if DANGEROUS_KEYS.contains(&key.as_str()) {
                return Err(schema_error(&format!("nama properti \"{key}\" ditolak")));
            }
            sanitized.insert(key.clone(), sanitize_schema_node(child, depth + 1, state)?);
        }
        out.insert("properties".into(), Value::Object(sanitized));
    }

    if let Some(required) = object.get("required") {
        let Some(entries) = required.as_array() else {
            return Err(schema_error("required harus array string"));
        };
        let mut names: Vec<Value> = Vec::new();
        let mut seen: Vec<&str> = Vec::new();
        for entry in entries {
            let Some(text) = entry.as_str() else {
                return Err(schema_error("entri required tidak valid"));
            };
            if text.is_empty() || text.chars().count() > MAX_REQUIRED_LEN {
                return Err(schema_error("entri required tidak valid"));
            }
            if has_terminal_control(text) || seen.contains(&text) {
                return Err(schema_error(
                    "entri required mengandung karakter terlarang atau duplikat",
                ));
            }
            seen.push(text);
            names.push(entry.clone());
        }
        out.insert("required".into(), Value::Array(names));
    }

    if let Some(additional) = object.get("additionalProperties") {
        let value = match additional {
            Value::Bool(_) => additional.clone(),
            Value::Object(_) => sanitize_schema_node(additional, depth + 1, state)?,
            _ => {
                return Err(schema_error(
                    "additionalProperties harus boolean atau schema",
                ))
            }
        };
        out.insert("additionalProperties".into(), value);
    }

    if let Some(items) = object.get("items") {
        out.insert(
            "items".into(),
            sanitize_schema_node(items, depth + 1, state)?,
        );
    }

    for key in ["minItems", "maxItems", "minLength", "maxLength"] {
        if let Some(value) = object.get(key) {
            let Some(number) = value.as_u64() else {
                return Err(schema_error(&format!("{key} harus integer 0..1000000")));
            };
            if number > 1_000_000 {
                return Err(schema_error(&format!("{key} harus integer 0..1000000")));
            }
            out.insert(key.into(), json!(number));
        }
    }

    for key in ["minimum", "maximum"] {
        if let Some(value) = object.get(key) {
            let Some(number) = value.as_f64() else {
                return Err(schema_error(&format!("{key} harus angka finite")));
            };
            if !number.is_finite() {
                return Err(schema_error(&format!("{key} harus angka finite")));
            }
            out.insert(key.into(), value.clone());
        }
    }

    // Keyword di luar subset sengaja dibuang: tidak ada regex server yang dijalankan lokal.
    Ok(Value::Object(out))
}

/// Memvalidasi dan menyalin \`inputSchema\` MCP ke subset JSON Schema Velanawa.
pub fn sanitize_tool_input_schema(raw: &Value) -> Result<Value, McpError> {
    let Some(object) = raw.as_object() else {
        return Err(schema_error("inputSchema harus objek JSON Schema"));
    };
    if object.get("type").and_then(Value::as_str) != Some("object") {
        return Err(schema_error("root inputSchema harus bertipe \"object\""));
    }

    let mut state = SchemaState { nodes: 0 };
    let sanitized = sanitize_schema_node(raw, 0, &mut state)?;

    let serialized = serde_json::to_string(&sanitized)
        .map_err(|_| schema_error("inputSchema tidak dapat diserialisasi"))?;
    if serialized.chars().count() > MAX_SCHEMA_CHARS {
        return Err(schema_error(&format!(
            "inputSchema melebihi {MAX_SCHEMA_CHARS} karakter"
        )));
    }

    Ok(sanitized)
}

/// SHA-256 minimal (hanya untuk nama tool yang dipotong).
// ponytail: satu fungsi hash, bukan crate baru; ganti ke crate sha2 bila butuh lebih.
fn sha256_hex(input: &[u8]) -> String {
    const K: [u32; 64] = [
        0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4,
        0xab1c5ed5, 0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe,
        0x9bdc06a7, 0xc19bf174, 0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f,
        0x4a7484aa, 0x5cb0a9dc, 0x76f988da, 0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7,
        0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967, 0x27b70a85, 0x2e1b2138, 0x4d2c6dfc,
        0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85, 0xa2bfe8a1, 0xa81a664b,
        0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070, 0x19a4c116,
        0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
        0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7,
        0xc67178f2,
    ];

    let mut message = input.to_vec();
    let bit_length = (input.len() as u64) * 8;
    message.push(0x80);
    while message.len() % 64 != 56 {
        message.push(0);
    }
    message.extend_from_slice(&bit_length.to_be_bytes());

    let mut hash: [u32; 8] = [
        0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab,
        0x5be0cd19,
    ];

    for chunk in message.chunks(64) {
        let mut schedule = [0u32; 64];
        for (index, word) in chunk.chunks(4).enumerate() {
            schedule[index] = u32::from_be_bytes([word[0], word[1], word[2], word[3]]);
        }
        for index in 16..64 {
            let s0 = schedule[index - 15].rotate_right(7)
                ^ schedule[index - 15].rotate_right(18)
                ^ (schedule[index - 15] >> 3);
            let s1 = schedule[index - 2].rotate_right(17)
                ^ schedule[index - 2].rotate_right(19)
                ^ (schedule[index - 2] >> 10);
            schedule[index] = schedule[index - 16]
                .wrapping_add(s0)
                .wrapping_add(schedule[index - 7])
                .wrapping_add(s1);
        }

        let mut work = hash;
        for index in 0..64 {
            let s1 = work[4].rotate_right(6) ^ work[4].rotate_right(11) ^ work[4].rotate_right(25);
            let choice = (work[4] & work[5]) ^ (!work[4] & work[6]);
            let temp1 = work[7]
                .wrapping_add(s1)
                .wrapping_add(choice)
                .wrapping_add(K[index])
                .wrapping_add(schedule[index]);
            let s0 = work[0].rotate_right(2) ^ work[0].rotate_right(13) ^ work[0].rotate_right(22);
            let majority = (work[0] & work[1]) ^ (work[0] & work[2]) ^ (work[1] & work[2]);
            let temp2 = s0.wrapping_add(majority);

            work[7] = work[6];
            work[6] = work[5];
            work[5] = work[4];
            work[4] = work[3].wrapping_add(temp1);
            work[3] = work[2];
            work[2] = work[1];
            work[1] = work[0];
            work[0] = temp1.wrapping_add(temp2);
        }

        for index in 0..8 {
            hash[index] = hash[index].wrapping_add(work[index]);
        }
    }

    hash.iter().map(|word| format!("{word:08x}")).collect()
}

fn slug(value: &str) -> String {
    let mut output = String::with_capacity(value.len());
    let mut last_was_separator = false;
    for character in value.to_lowercase().chars() {
        if character.is_ascii_lowercase() || character.is_ascii_digit() || character == '_' {
            output.push(character);
            last_was_separator = false;
        } else if !last_was_separator {
            output.push('_');
            last_was_separator = true;
        }
    }
    output.trim_matches('_').to_string()
}

/// Nama tool yang aman untuk registry Velanawa (`mcp_<server>_<tool>`).
pub fn mcp_tool_name(server_id: &str, tool_name: &str, force_hash: bool) -> String {
    let server_part = match slug(server_id) {
        part if part.is_empty() => "server".to_string(),
        part => part,
    };
    let tool_part = match slug(tool_name) {
        part if part.is_empty() => "tool".to_string(),
        part => part,
    };
    let base = format!("mcp_{server_part}_{tool_part}");

    if !force_hash && base.chars().count() <= 64 {
        return base;
    }

    let digest = sha256_hex(format!("{server_id}\u{0}{tool_name}").as_bytes());
    let short: String = digest.chars().take(8).collect();
    // 4 ("mcp_") + server + 1 ("_") + tool + 1 ("_") + 8 (hash) = 64 -> 50 untuk server+tool.
    let available: usize = 64 - 4 - 1 - 1 - 8;
    let server_short: String = server_part.chars().take(16).collect();
    let tool_room = available
        .saturating_sub(server_short.chars().count())
        .max(1);
    let tool_short: String = tool_part.chars().take(tool_room).collect();
    format!("mcp_{server_short}_{tool_short}_{short}")
}

fn valid_tool_name(name: &str) -> bool {
    let mut chars = name.chars();
    match chars.next() {
        Some(first) if first.is_ascii_alphanumeric() => {}
        _ => return false,
    }
    let rest: Vec<char> = chars.collect();
    rest.len() <= 127
        && rest
            .iter()
            .all(|character| character.is_ascii_alphanumeric() || "_.:-".contains(*character))
}

fn tool_name_from_raw(raw: &Value) -> String {
    match raw.as_object().and_then(|object| object.get("name")) {
        Some(Value::String(text)) if !text.trim().is_empty() => clean_text(text, 128),
        _ => "(tanpa nama)".to_string(),
    }
}

/// Memvalidasi satu tool hasil `tools/list` dan menyanasi schema-nya.
pub fn parse_discovered_tool(raw: &Value) -> Result<McpDiscoveredTool, McpError> {
    let Some(object) = raw.as_object() else {
        return Err(McpError::new(
            "ERR_MCP_TOOL_INVALID",
            "Definisi tool MCP harus berupa objek.",
        ));
    };

    let Some(name) = object.get("name").and_then(Value::as_str) else {
        return Err(McpError::new(
            "ERR_MCP_TOOL_INVALID",
            "Nama tool MCP tidak valid (huruf, angka, _, ., :, -, maksimal 128 karakter).",
        ));
    };
    if !valid_tool_name(name) {
        return Err(McpError::new(
            "ERR_MCP_TOOL_INVALID",
            "Nama tool MCP tidak valid (huruf, angka, _, ., :, -, maksimal 128 karakter).",
        ));
    }

    let description = match object.get("description") {
        None => String::new(),
        Some(Value::String(text)) => clean_text(text, 1_500),
        Some(_) => {
            return Err(McpError::new(
                "ERR_MCP_TOOL_INVALID",
                "Deskripsi tool MCP harus string.",
            ))
        }
    };

    let title = match object.get("title") {
        None => None,
        Some(Value::String(text)) => Some(clean_text(text, 200)),
        Some(_) => {
            return Err(McpError::new(
                "ERR_MCP_TOOL_INVALID",
                "Title tool MCP harus string.",
            ))
        }
    };

    let input_schema =
        sanitize_tool_input_schema(object.get("inputSchema").unwrap_or(&Value::Null))?;

    Ok(McpDiscoveredTool {
        name: name.to_string(),
        title,
        description,
        input_schema,
    })
}

/// Mengambil nama tool mentah untuk diagnostik penolakan.
pub fn describe_rejected_tool(raw: &Value) -> String {
    tool_name_from_raw(raw)
}

/// Mengubah hasil `tools/call` MCP menjadi teks aman untuk model.
///
/// Konten biner tidak pernah masuk konteks; hanya placeholder ringkas.
pub fn format_tool_call_result(
    raw: &Value,
    secrets: &[String],
) -> Result<McpToolCallOutcome, McpError> {
    let Some(object) = raw.as_object() else {
        return Err(protocol_error("hasil tools/call harus objek"));
    };

    let content = match object.get("content") {
        None => None,
        Some(Value::Array(items)) => Some(items),
        Some(_) => return Err(protocol_error("content harus array")),
    };
    if content.is_some_and(|items| items.len() > MAX_CONTENT_ITEMS) {
        return Err(protocol_error("content melebihi batas item"));
    }

    let is_error = match object.get("isError") {
        None => false,
        Some(Value::Bool(value)) => *value,
        Some(_) => return Err(protocol_error("isError harus boolean")),
    };

    let mut parts: Vec<String> = Vec::new();
    let mut has_text = false;

    for item in content.into_iter().flatten() {
        let Some(entry) = item.as_object() else {
            return Err(protocol_error("item konten tidak valid"));
        };
        let Some(kind) = entry.get("type").and_then(Value::as_str) else {
            return Err(protocol_error("item konten tidak valid"));
        };

        match kind {
            "text" => {
                let Some(text) = entry.get("text").and_then(Value::as_str) else {
                    return Err(protocol_error("text content tanpa field text"));
                };
                parts.push(text.to_string());
                has_text = true;
            }
            "image" | "audio" => {
                let mime = entry
                    .get("mimeType")
                    .and_then(Value::as_str)
                    .map_or("tidak diketahui".to_string(), |text| clean_text(text, 100));
                let bytes = entry
                    .get("data")
                    .and_then(Value::as_str)
                    .map_or(0, |data| (data.chars().count() * 3) / 4);
                parts.push(format!(
                    "[konten {kind} {mime}: {bytes} byte base64 tidak ditampilkan]"
                ));
            }
            "resource_link" => {
                let name = entry
                    .get("name")
                    .and_then(Value::as_str)
                    .map_or("(tanpa nama)".to_string(), |text| clean_text(text, 200));
                let uri = entry
                    .get("uri")
                    .and_then(Value::as_str)
                    .map_or("(tanpa uri)".to_string(), |text| clean_text(text, 500));
                parts.push(format!("[tautan resource: {name} <{uri}>]"));
            }
            "resource" => {
                let Some(resource) = entry.get("resource").filter(|value| is_record(value)) else {
                    return Err(protocol_error("resource tertanam tidak valid"));
                };
                if let Some(text) = resource.get("text").and_then(Value::as_str) {
                    parts.push(text.to_string());
                    has_text = true;
                } else {
                    let uri = resource
                        .get("uri")
                        .and_then(Value::as_str)
                        .map_or("(tanpa uri)".to_string(), |text| clean_text(text, 500));
                    let mime = resource
                        .get("mimeType")
                        .and_then(Value::as_str)
                        .map_or("tidak diketahui".to_string(), |text| clean_text(text, 100));
                    parts.push(format!("[resource tertanam {uri} ({mime}) tanpa teks]"));
                }
            }
            other => {
                parts.push(format!(
                    "[konten {} tidak didukung]",
                    clean_text(other, 100)
                ));
            }
        }
    }

    if !has_text {
        if let Some(structured) = object.get("structuredContent") {
            let serialized = serde_json::to_string(structured)
                .map_err(|_| protocol_error("structuredContent tidak dapat diserialisasi"))?;
            parts.push(serialized);
        }
    }

    let joined = parts.join("\n");
    let output = truncate(
        redact(sanitize(&joined).trim(), secrets).trim(),
        MAX_OUTPUT_CHARS,
    );
    Ok(McpToolCallOutcome { output, is_error })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn error_of<T: std::fmt::Debug>(result: Result<T, McpError>) -> McpError {
        result.expect_err("harus error")
    }

    #[test]
    fn sha256_cocok_vektor_standar() {
        assert_eq!(
            sha256_hex(b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        assert_eq!(
            sha256_hex(b""),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
    }

    #[test]
    fn nama_tool_dinormalisasi() {
        assert_eq!(
            mcp_tool_name("github", "list_repos", false),
            "mcp_github_list_repos"
        );
        assert_eq!(
            mcp_tool_name("Git Hub", "List Repos!", false),
            "mcp_git_hub_list_repos"
        );
        assert_eq!(mcp_tool_name("", "", false), "mcp_server_tool");
    }

    #[test]
    fn nama_tool_panjang_dipotong_dengan_hash() {
        let name = mcp_tool_name(&"s".repeat(30), &"t".repeat(60), false);
        assert!(name.chars().count() <= 64, "{name}");
        assert!(name.starts_with("mcp_"));
        assert_eq!(name.chars().filter(|c| *c == '_').count(), 3);

        let forced = mcp_tool_name("a", "b", true);
        assert_eq!(forced.chars().count(), "mcp_a_b_".len() + 8);
    }

    #[test]
    fn initialize_ditolak_bila_versi_lain() {
        let raw = json!({
            "protocolVersion": "2024-11-05",
            "capabilities": {},
            "serverInfo": { "name": "srv", "version": "1.0.0" },
        });
        let error = error_of(parse_initialize_result(&raw));
        assert_eq!(error.code, "ERR_MCP_VERSION_UNSUPPORTED");
    }

    #[test]
    fn initialize_membersihkan_teks_server() {
        let raw = json!({
            "protocolVersion": MCP_PROTOCOL_VERSION,
            "capabilities": { "tools": {} },
            "serverInfo": {
                "name": "  srv\u{1b}]0;pwn\u{7}  ",
                "version": "1.0.0",
                "title": "  Judul  ",
            },
            "instructions": " halo ",
        });
        let init = parse_initialize_result(&raw).unwrap();
        assert_eq!(init.server_info.name, "srv");
        assert_eq!(init.server_info.title.as_deref(), Some("Judul"));
        assert_eq!(init.instructions.as_deref(), Some("halo"));
        assert!(server_supports_tools(&init));
    }

    #[test]
    fn schema_keyword_berbahaya_dibuang() {
        let raw = json!({
            "type": "object",
            "properties": {
                "query": { "type": "string", "pattern": "^.*$", "description": "  cari  " },
            },
            "required": ["query"],
            "oneOf": [{ "type": "object" }],
        });
        let schema = sanitize_tool_input_schema(&raw).unwrap();
        assert!(schema.get("oneOf").is_none());
        let query = &schema["properties"]["query"];
        assert!(query.get("pattern").is_none());
        assert_eq!(query["description"], "cari");
        assert_eq!(schema["required"], json!(["query"]));
    }

    #[test]
    fn schema_menolak_prototype_dan_root_bukan_object() {
        let raw = json!({
            "type": "object",
            "properties": { "__proto__": { "type": "string" } },
        });
        assert_eq!(
            error_of(sanitize_tool_input_schema(&raw)).code,
            "ERR_MCP_TOOL_SCHEMA_INVALID"
        );

        let not_object = json!({ "type": "string" });
        assert_eq!(
            error_of(sanitize_tool_input_schema(&not_object)).code,
            "ERR_MCP_TOOL_SCHEMA_INVALID"
        );
    }

    #[test]
    fn schema_menolak_kedalaman_berlebih() {
        let mut node = json!({ "type": "string" });
        for _ in 0..20 {
            node = json!({ "type": "object", "properties": { "next": node } });
        }
        assert!(sanitize_tool_input_schema(&node).is_err());
    }

    #[test]
    fn tool_tidak_valid_ditolak_tapi_bisa_dideskripsikan() {
        let raw = json!({ "name": "nama tool", "inputSchema": { "type": "object" } });
        assert_eq!(
            error_of(parse_discovered_tool(&raw)).code,
            "ERR_MCP_TOOL_INVALID"
        );
        assert_eq!(describe_rejected_tool(&raw), "nama tool");
        assert_eq!(describe_rejected_tool(&json!({})), "(tanpa nama)");
    }

    #[test]
    fn hasil_call_menyembunyikan_biner_dan_meredaksi_secret() {
        let raw = json!({
            "content": [
                { "type": "text", "text": "token=sk-abcdefghijklmnop" },
                { "type": "image", "mimeType": "image/png", "data": "AAAA" },
                { "type": "resource_link", "name": "berkas", "uri": "file:///tmp/x" },
                { "type": "resource", "resource": { "uri": "file:///b", "mimeType": "video/mp4" } },
                { "type": "aneh" },
            ],
            "isError": true,
        });
        let outcome = format_tool_call_result(&raw, &[]).unwrap();
        assert!(outcome.is_error);
        assert!(outcome.output.contains("[REDACTED]"), "{}", outcome.output);
        assert!(outcome.output.contains("konten image image/png: 3 byte"));
        assert!(outcome
            .output
            .contains("[tautan resource: berkas <file:///tmp/x>]"));
        assert!(outcome
            .output
            .contains("[resource tertanam file:///b (video/mp4) tanpa teks]"));
        assert!(outcome.output.contains("[konten aneh tidak didukung]"));
    }

    #[test]
    fn hasil_call_tanpa_teks_memakai_structured_content() {
        let raw = json!({ "content": [], "structuredContent": { "ok": true } });
        let outcome = format_tool_call_result(&raw, &[]).unwrap();
        assert_eq!(outcome.output, "{\"ok\":true}");
    }
}
