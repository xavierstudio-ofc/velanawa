// © 2026 Velanawa · Dibuat oleh Xavier · MIT License · VLNW-XVR-20261214

//! Parsing dan validasi argumen tool call.
//!
//! Paritas dengan `src/agent/tool-call.ts`. Argumen adalah data tidak
//! tepercaya: hanya objek JSON yang diterima. Pattern regex sengaja tidak
//! didukung agar schema tidak bisa memicu ReDoS.

use serde_json::{Map, Value};

/// Batas kedalaman schema agar validasi tidak bisa dipakai untuk DoS.
const MAX_SCHEMA_DEPTH: usize = 32;

#[derive(Debug, PartialEq)]
pub enum ParsedArguments {
    Ok(Map<String, Value>),
    Err(&'static str),
}

/// String kosong dianggap objek kosong; array/primitif ditolak.
pub fn parse_tool_call_arguments(raw: &str) -> ParsedArguments {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return ParsedArguments::Ok(Map::new());
    }

    let Ok(parsed) = serde_json::from_str::<Value>(trimmed) else {
        return ParsedArguments::Err("argumen bukan JSON valid");
    };

    match parsed {
        Value::Object(map) => ParsedArguments::Ok(map),
        _ => ParsedArguments::Err("argumen harus berupa objek JSON"),
    }
}

fn canonical(value: &Value) -> String {
    serde_json::to_string(value).unwrap_or_else(|_| "null".into())
}

fn type_matches(value: &Value, expected: &str) -> bool {
    match expected {
        "object" => value.is_object(),
        "array" => value.is_array(),
        "string" => value.is_string(),
        "number" => value.is_number(),
        "integer" => value.as_i64().is_some() || value.as_u64().is_some(),
        "boolean" => value.is_boolean(),
        "null" => value.is_null(),
        _ => false,
    }
}

fn check_value(schema: &Value, value: &Value, path: &str, depth: usize, issues: &mut Vec<String>) {
    let Some(schema) = schema.as_object() else {
        return;
    };

    if depth > MAX_SCHEMA_DEPTH {
        issues.push(format!("{path}: schema terlalu dalam"));
        return;
    }

    if let Some(Value::String(kind)) = schema.get("type") {
        if !type_matches(value, kind) {
            issues.push(format!("{path}: harus bertipe {kind}"));
            return;
        }
    } else if let Some(Value::Array(kinds)) = schema.get("type") {
        let allowed: Vec<&str> = kinds.iter().filter_map(Value::as_str).collect();
        if !allowed.is_empty() && !allowed.iter().any(|kind| type_matches(value, kind)) {
            issues.push(format!(
                "{path}: harus salah satu dari {}",
                allowed.join(", ")
            ));
            return;
        }
    }

    if let Some(Value::Array(allowed)) = schema.get("enum") {
        let expected: Vec<String> = allowed.iter().map(canonical).collect();
        if !expected.contains(&canonical(value)) {
            issues.push(format!("{path}: nilai tidak termasuk enum yang diizinkan"));
        }
    }

    if let Some(object) = value.as_object() {
        let properties = schema.get("properties").and_then(Value::as_object);

        if let Some(Value::Array(required)) = schema.get("required") {
            for name in required.iter().filter_map(Value::as_str) {
                if !object.contains_key(name) {
                    issues.push(format!("{path}: properti wajib \"{name}\" tidak ada"));
                }
            }
        }

        if let Some(properties) = properties {
            for (name, child_schema) in properties {
                if let Some(child) = object.get(name) {
                    check_value(
                        child_schema,
                        child,
                        &format!("{path}.{name}"),
                        depth + 1,
                        issues,
                    );
                }
            }
        }

        match schema.get("additionalProperties") {
            Some(Value::Bool(false)) => {
                let known: Vec<&String> = properties
                    .map(|entries| entries.keys().collect())
                    .unwrap_or_default();
                for name in object.keys() {
                    if !known.contains(&name) {
                        issues.push(format!("{path}: properti tidak dikenal \"{name}\""));
                    }
                }
            }
            Some(child_schema @ Value::Object(_)) => {
                let known: Vec<&String> = properties
                    .map(|entries| entries.keys().collect())
                    .unwrap_or_default();
                for (name, child) in object {
                    if !known.contains(&name) {
                        check_value(
                            child_schema,
                            child,
                            &format!("{path}.{name}"),
                            depth + 1,
                            issues,
                        );
                    }
                }
            }
            _ => {}
        }
    }

    if let Some(items) = value.as_array() {
        if let Some(min) = schema.get("minItems").and_then(Value::as_u64) {
            if (items.len() as u64) < min {
                issues.push(format!("{path}: minimal {min} item"));
            }
        }
        if let Some(max) = schema.get("maxItems").and_then(Value::as_u64) {
            if items.len() as u64 > max {
                issues.push(format!("{path}: maksimal {max} item"));
            }
        }
        if let Some(item_schema) = schema.get("items") {
            for (index, entry) in items.iter().enumerate() {
                check_value(
                    item_schema,
                    entry,
                    &format!("{path}[{index}]"),
                    depth + 1,
                    issues,
                );
            }
        }
    }

    if let Some(text) = value.as_str() {
        if let Some(min) = schema.get("minLength").and_then(Value::as_u64) {
            if (text.chars().count() as u64) < min {
                issues.push(format!("{path}: minimal {min} karakter"));
            }
        }
        if let Some(max) = schema.get("maxLength").and_then(Value::as_u64) {
            if text.chars().count() as u64 > max {
                issues.push(format!("{path}: maksimal {max} karakter"));
            }
        }
    }

    if let Some(number) = value.as_f64() {
        if let Some(min) = schema.get("minimum").and_then(Value::as_f64) {
            if number < min {
                issues.push(format!("{path}: minimal {min}"));
            }
        }
        if let Some(max) = schema.get("maximum").and_then(Value::as_f64) {
            if number > max {
                issues.push(format!("{path}: maksimal {max}"));
            }
        }
    }
}

/// Subset JSON Schema yang dipakai tool Velanawa; schema bukan objek = tanpa
/// batasan (tool tetap memvalidasi inputnya sendiri).
pub fn validate_tool_input(schema: &Value, value: &Value) -> Vec<String> {
    let mut issues = Vec::new();
    check_value(schema, value, "$", 0, &mut issues);
    issues
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn kosong_berarti_objek_kosong() {
        assert_eq!(
            parse_tool_call_arguments("   "),
            ParsedArguments::Ok(Map::new())
        );
    }

    #[test]
    fn array_dan_primitif_ditolak() {
        assert!(matches!(
            parse_tool_call_arguments("[1]"),
            ParsedArguments::Err("argumen harus berupa objek JSON")
        ));
        assert!(matches!(
            parse_tool_call_arguments("42"),
            ParsedArguments::Err("argumen harus berupa objek JSON")
        ));
        assert!(matches!(
            parse_tool_call_arguments("{"),
            ParsedArguments::Err("argumen bukan JSON valid")
        ));
    }

    #[test]
    fn tipe_dan_required_diperiksa() {
        let schema = json!({
            "type": "object",
            "required": ["path"],
            "properties": { "path": { "type": "string" } },
        });

        assert!(validate_tool_input(&schema, &json!({ "path": "a.txt" })).is_empty());

        let issues = validate_tool_input(&schema, &json!({ "path": 3 }));
        assert_eq!(issues, vec!["$.path: harus bertipe string"]);

        let issues = validate_tool_input(&schema, &json!({}));
        assert_eq!(issues, vec!["$: properti wajib \"path\" tidak ada"]);
    }

    #[test]
    fn additional_properties_false_menolak_asing() {
        let schema = json!({
            "type": "object",
            "properties": { "a": { "type": "string" } },
            "additionalProperties": false,
        });
        let issues = validate_tool_input(&schema, &json!({ "a": "x", "b": 1 }));
        assert_eq!(issues, vec!["$: properti tidak dikenal \"b\""]);
    }

    #[test]
    fn enum_minimal_dan_maksimal() {
        let schema = json!({
            "type": "object",
            "properties": {
                "mode": { "enum": ["read", "write"] },
                "list": { "type": "array", "minItems": 2, "items": { "type": "string" } },
                "n": { "type": "integer", "minimum": 1, "maximum": 5 },
            },
        });

        assert!(validate_tool_input(&schema, &json!({ "mode": "read" })).is_empty());
        assert_eq!(
            validate_tool_input(&schema, &json!({ "mode": "hapus" })),
            vec!["$.mode: nilai tidak termasuk enum yang diizinkan"]
        );
        assert_eq!(
            validate_tool_input(&schema, &json!({ "list": ["a"] })),
            vec!["$.list: minimal 2 item"]
        );
        assert_eq!(
            validate_tool_input(&schema, &json!({ "n": 9 })),
            vec!["$.n: maksimal 5"]
        );
    }
}
