// © 2026 Velanawa · Dibuat oleh Xavier · MIT License · VLNW-XVR-20261214

//! Validasi budget runtime.
//!
//! Paritas dengan `src/agent/schema.ts`. Nilai di luar batas ditolak, bukan
//! dijepit diam-diam, agar perilaku agent tidak berbeda dari yang dikonfigurasi.

use serde_json::{Map, Value};

use crate::agent::types::AgentBudget;
use crate::provider::errors::{Category, ProviderError};

struct Field {
    name: &'static str,
    min: u64,
    max: u64,
}

const FIELDS: [Field; 9] = [
    Field {
        name: "maxIterations",
        min: 1,
        max: 50,
    },
    Field {
        name: "maxToolCallsPerTurn",
        min: 1,
        max: 100,
    },
    Field {
        name: "turnTimeoutMs",
        min: 1_000,
        max: 3_600_000,
    },
    Field {
        name: "toolTimeoutMs",
        min: 100,
        max: 600_000,
    },
    Field {
        name: "toolOutputBytes",
        min: 1_024,
        max: 10 * 1024 * 1024,
    },
    Field {
        name: "maxConsecutiveErrors",
        min: 1,
        max: 10,
    },
    Field {
        name: "maxRetries",
        min: 0,
        max: 5,
    },
    Field {
        name: "retryBaseDelayMs",
        min: 0,
        max: 10_000,
    },
    Field {
        name: "maxIdenticalToolCalls",
        min: 1,
        max: 20,
    },
];

/// Memvalidasi budget runtime; `Value::Null`/absen berarti default.
pub fn parse_agent_budget(input: Option<&Value>) -> Result<AgentBudget, ProviderError> {
    let mut budget = AgentBudget::default();
    let Some(value) = input else {
        return Ok(budget);
    };
    if value.is_null() {
        return Ok(budget);
    }

    let Some(object) = value.as_object() else {
        return Err(invalid(vec!["(root): harus berupa objek".to_string()]));
    };

    // `.strict()` di zod: field asing ditolak, bukan diabaikan.
    let mut issues: Vec<String> = object
        .keys()
        .filter(|key| !FIELDS.iter().any(|field| field.name == key.as_str()))
        .map(|key| format!("{key}: properti tidak dikenal"))
        .collect();

    for field in &FIELDS {
        let Some(entry) = object.get(field.name) else {
            continue;
        };

        let Some(number) = entry.as_u64() else {
            issues.push(format!("{}: harus bilangan bulat", field.name));
            continue;
        };

        if number < field.min || number > field.max {
            issues.push(format!(
                "{}: di luar batas {}-{}",
                field.name, field.min, field.max
            ));
            continue;
        }

        apply(&mut budget, field.name, number);
    }

    if issues.is_empty() {
        Ok(budget)
    } else {
        Err(invalid(issues))
    }
}

fn apply(budget: &mut AgentBudget, name: &str, value: u64) {
    match name {
        "maxIterations" => budget.max_iterations = value as u32,
        "maxToolCallsPerTurn" => budget.max_tool_calls_per_turn = value as u32,
        "turnTimeoutMs" => budget.turn_timeout_ms = value,
        "toolTimeoutMs" => budget.tool_timeout_ms = value,
        "toolOutputBytes" => budget.tool_output_bytes = value as usize,
        "maxConsecutiveErrors" => budget.max_consecutive_errors = value as u32,
        "maxRetries" => budget.max_retries = value as u32,
        "retryBaseDelayMs" => budget.retry_base_delay_ms = value,
        "maxIdenticalToolCalls" => budget.max_identical_tool_calls = value as u32,
        _ => {}
    }
}

fn invalid(issues: Vec<String>) -> ProviderError {
    ProviderError::new(
        Category::InvalidConfiguration,
        format!("Budget agent tidak valid: {}", issues.join("; ")),
    )
}

/// Budget dari pasangan kunci-nilai (dipakai config/CLI kelak).
#[allow(dead_code)]
pub fn budget_from_map(map: &Map<String, Value>) -> Result<AgentBudget, ProviderError> {
    parse_agent_budget(Some(&Value::Object(map.clone())))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn kosong_berarti_default() {
        assert_eq!(parse_agent_budget(None).unwrap(), AgentBudget::default());
        assert_eq!(
            parse_agent_budget(Some(&json!({}))).unwrap(),
            AgentBudget::default()
        );
    }

    #[test]
    fn nilai_valid_dipakai() {
        let budget = parse_agent_budget(Some(&json!({
            "maxIterations": 12,
            "toolOutputBytes": 4096,
            "maxRetries": 0,
        })))
        .unwrap();

        assert_eq!(budget.max_iterations, 12);
        assert_eq!(budget.tool_output_bytes, 4096);
        assert_eq!(budget.max_retries, 0);
        assert_eq!(
            budget.turn_timeout_ms,
            AgentBudget::default().turn_timeout_ms
        );
    }

    #[test]
    fn di_luar_batas_ditolak() {
        let error = parse_agent_budget(Some(&json!({ "maxIterations": 51 }))).unwrap_err();
        assert_eq!(error.category, Category::InvalidConfiguration);
        assert!(error.message.contains("maxIterations: di luar batas 1-50"));
    }

    #[test]
    fn field_asing_ditolak() {
        let error = parse_agent_budget(Some(&json!({ "lucu": 1 }))).unwrap_err();
        assert!(error.message.contains("lucu: properti tidak dikenal"));
    }

    #[test]
    fn pecahan_ditolak() {
        let error = parse_agent_budget(Some(&json!({ "maxIterations": 2.5 }))).unwrap_err();
        assert!(error
            .message
            .contains("maxIterations: harus bilangan bulat"));
    }
}
