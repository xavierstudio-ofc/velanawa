// © 2026 Velanawa · Dibuat oleh Xavier · MIT License · VLNW-XVR-20261214

//! Pembacaan field input tool.
//!
//! Model mengirim JSON bebas; setiap field wajib diperiksa tipenya sebelum
//! dipakai. Pesan error harus sama dengan versi Node karena masuk ke model.

use serde_json::{Map, Value};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToolInputError {
    pub code: &'static str,
    pub message: String,
}

impl ToolInputError {
    pub fn new(code: &'static str, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
        }
    }
}

impl std::fmt::Display for ToolInputError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(formatter, "{}", self.message)
    }
}

impl std::error::Error for ToolInputError {}

fn invalid(name: &str, expected: &str) -> ToolInputError {
    ToolInputError::new(
        "ERR_TOOL_INPUT_INVALID",
        format!("Field \"{name}\" harus berupa {expected}."),
    )
}

/// Objek input; array atau skalar bukan input tool yang valid.
pub fn object(input: &Value) -> &Map<String, Value> {
    static EMPTY: std::sync::OnceLock<Map<String, Value>> = std::sync::OnceLock::new();
    input
        .as_object()
        .unwrap_or_else(|| EMPTY.get_or_init(Map::new))
}

pub fn string(input: &Value, name: &str) -> Result<String, ToolInputError> {
    match input.get(name) {
        Some(Value::String(value)) => Ok(value.clone()),
        _ => Err(invalid(name, "string")),
    }
}

pub fn optional_string(input: &Value, name: &str) -> Result<Option<String>, ToolInputError> {
    match input.get(name) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(value)) => Ok(Some(value.clone())),
        Some(_) => Err(invalid(name, "string")),
    }
}

pub fn optional_bool(input: &Value, name: &str) -> Result<Option<bool>, ToolInputError> {
    match input.get(name) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::Bool(value)) => Ok(Some(*value)),
        Some(_) => Err(invalid(name, "boolean")),
    }
}

/// Integer yang dijepit ke rentang; nilai di luar rentang dipotong, bukan ditolak.
pub fn optional_integer(
    input: &Value,
    name: &str,
    minimum: i64,
    maximum: i64,
) -> Result<Option<i64>, ToolInputError> {
    match input.get(name) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::Number(number)) => match number.as_i64() {
            Some(value) => Ok(Some(value.clamp(minimum, maximum))),
            None => Err(invalid(name, "integer")),
        },
        Some(_) => Err(invalid(name, "integer")),
    }
}

pub fn string_array(input: &Value, name: &str) -> Result<Vec<String>, ToolInputError> {
    match input.get(name) {
        None | Some(Value::Null) => Ok(Vec::new()),
        Some(Value::Array(items)) => items
            .iter()
            .map(|item| match item {
                Value::String(value) => Ok(value.clone()),
                _ => Err(invalid(name, "array string")),
            })
            .collect(),
        Some(_) => Err(invalid(name, "array string")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn tipe_salah_ditolak_dengan_pesan_sama() {
        let input = json!({ "a": 1 });
        assert_eq!(
            string(&input, "a").unwrap_err().message,
            "Field \"a\" harus berupa string."
        );
        assert_eq!(
            string(&input, "hilang").unwrap_err().code,
            "ERR_TOOL_INPUT_INVALID"
        );
    }

    #[test]
    fn integer_dijepit() {
        let input = json!({ "n": 9000 });
        assert_eq!(optional_integer(&input, "n", 1, 100).unwrap(), Some(100));
    }
}
