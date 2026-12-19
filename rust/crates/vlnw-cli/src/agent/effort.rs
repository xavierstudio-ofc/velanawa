// © 2026 Velanawa · Dibuat oleh Xavier · MIT License · VLNW-XVR-20261214

//! Tingkat usaha agent dan override policy mode `plan`.
//!
//! Paritas dengan `src/agent/effort.ts`. Hanya field yang benar-benar berbeda
//! antar tingkat yang diisi; sisanya memakai default [`AgentBudget`].

use crate::agent::types::{AgentBudget, PolicyAction, ToolPermission};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EffortLevel {
    Low,
    Medium,
    High,
    Max,
}

pub const EFFORT_LEVELS: [EffortLevel; 4] = [
    EffortLevel::Low,
    EffortLevel::Medium,
    EffortLevel::High,
    EffortLevel::Max,
];

pub const DEFAULT_EFFORT: EffortLevel = EffortLevel::Medium;

impl EffortLevel {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Low => "low",
            Self::Medium => "medium",
            Self::High => "high",
            Self::Max => "max",
        }
    }

    /// Peka huruf kecil; `None` bila tidak dikenal.
    pub fn parse(input: &str) -> Option<Self> {
        let value = input.trim().to_ascii_lowercase();
        EFFORT_LEVELS
            .into_iter()
            .find(|level| level.as_str() == value)
    }

    /// Budget penuh untuk tingkat ini (default ditimpa sebagian).
    pub fn budget(self) -> AgentBudget {
        let mut budget = AgentBudget::default();
        match self {
            Self::Low => {
                budget.max_iterations = 4;
                budget.max_tool_calls_per_turn = 8;
                budget.max_retries = 1;
                budget.turn_timeout_ms = 60_000;
            }
            Self::Medium => {}
            Self::High => {
                budget.max_iterations = 16;
                budget.max_tool_calls_per_turn = 32;
                budget.max_retries = 3;
                budget.turn_timeout_ms = 300_000;
            }
            Self::Max => {
                budget.max_iterations = 32;
                budget.max_tool_calls_per_turn = 64;
                budget.max_retries = 4;
                budget.turn_timeout_ms = 600_000;
            }
        }
        budget
    }
}

/// Mode kerja agent. `plan` hanya membaca; `build` boleh menulis.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AgentMode {
    Build,
    Plan,
}

pub const DEFAULT_AGENT_MODE: AgentMode = AgentMode::Build;

impl AgentMode {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Build => "build",
            Self::Plan => "plan",
        }
    }

    pub fn parse(input: &str) -> Option<Self> {
        let value = input.trim().to_ascii_lowercase();
        match value.as_str() {
            "build" => Some(Self::Build),
            "plan" => Some(Self::Plan),
            _ => None,
        }
    }
}

/// Override policy untuk mode `plan`: semua yang mengubah workspace ditolak.
pub const PLAN_MODE_POLICY: [(ToolPermission, PolicyAction); 5] = [
    (ToolPermission::Create, PolicyAction::Deny),
    (ToolPermission::Edit, PolicyAction::Deny),
    (ToolPermission::Delete, PolicyAction::Deny),
    (ToolPermission::Shell, PolicyAction::Deny),
    (ToolPermission::GitWrite, PolicyAction::Deny),
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn medium_sama_dengan_default() {
        assert_eq!(EffortLevel::Medium.budget(), AgentBudget::default());
    }

    #[test]
    fn tingkat_rendah_lebih_hemat_dari_max() {
        let low = EffortLevel::Low.budget();
        let max = EffortLevel::Max.budget();
        assert!(low.max_iterations < max.max_iterations);
        assert!(low.turn_timeout_ms < max.turn_timeout_ms);
        assert_eq!(low.max_iterations, 4);
        assert_eq!(max.max_iterations, 32);
        assert_eq!(max.turn_timeout_ms, 600_000);
    }

    #[test]
    fn parse_peka_huruf_kecil_dan_spasi() {
        assert_eq!(EffortLevel::parse("  MAX "), Some(EffortLevel::Max));
        assert_eq!(EffortLevel::parse("high"), Some(EffortLevel::High));
        assert_eq!(EffortLevel::parse("tinggi"), None);
        assert_eq!(AgentMode::parse("PLAN"), Some(AgentMode::Plan));
        assert_eq!(AgentMode::parse("produksi"), None);
    }

    #[test]
    fn plan_menolak_semua_mutasi() {
        let denied: Vec<_> = PLAN_MODE_POLICY
            .iter()
            .map(|(permission, action)| (permission.as_str(), *action))
            .collect();
        for (name, action) in denied {
            assert_eq!(action, PolicyAction::Deny, "{name} harus deny");
        }
    }
}
