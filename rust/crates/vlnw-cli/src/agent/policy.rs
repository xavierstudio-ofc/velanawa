// © 2026 Velanawa · Dibuat oleh Xavier · MIT License · VLNW-XVR-20261214

//! Policy engine allow/ask/deny.
//!
//! Paritas dengan `src/agent/policy.ts`. `ask` dan `deny` adalah nilai aman:
//! tanpa approval handler, coordinator memperlakukan `ask` sebagai penolakan.

use crate::agent::types::{action_reason, PolicyAction, PolicyDecision, ToolPermission};

/// Kebijakan default dari `kebijakan keamanan`.
const DEFAULT_POLICY: [(ToolPermission, PolicyAction); 10] = [
    (ToolPermission::Read, PolicyAction::Allow),
    (ToolPermission::Create, PolicyAction::Allow),
    (ToolPermission::Edit, PolicyAction::Allow),
    (ToolPermission::Delete, PolicyAction::Ask),
    (ToolPermission::Shell, PolicyAction::Ask),
    (ToolPermission::Network, PolicyAction::Ask),
    (ToolPermission::GitRead, PolicyAction::Allow),
    (ToolPermission::GitWrite, PolicyAction::Ask),
    (ToolPermission::External, PolicyAction::Deny),
    (ToolPermission::Secret, PolicyAction::Deny),
];

#[derive(Debug, Clone)]
pub struct PolicyEngine {
    actions: [(ToolPermission, PolicyAction); 10],
}

impl Default for PolicyEngine {
    fn default() -> Self {
        Self {
            actions: DEFAULT_POLICY,
        }
    }
}

impl PolicyEngine {
    /// Override hanya untuk permission class yang dikenal.
    pub fn with_overrides(overrides: &[(ToolPermission, PolicyAction)]) -> Self {
        let mut engine = Self::default();
        for (permission, action) in overrides {
            if let Some(entry) = engine
                .actions
                .iter_mut()
                .find(|(known, _)| known == permission)
            {
                entry.1 = *action;
            }
        }
        engine
    }

    /// Keputusan untuk satu permission; class tak dikenal selalu ditolak.
    pub fn evaluate(&self, permission: ToolPermission) -> PolicyDecision {
        match self.action_for(permission) {
            Some(action) => PolicyDecision {
                action,
                reason: action_reason(action),
            },
            None => PolicyDecision {
                action: PolicyAction::Deny,
                reason: "permission class tidak dikenal",
            },
        }
    }

    pub fn action_for(&self, permission: ToolPermission) -> Option<PolicyAction> {
        self.actions
            .iter()
            .find(|(known, _)| *known == permission)
            .map(|(_, action)| *action)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_sesuai_kebijakan_keamanan() {
        let engine = PolicyEngine::default();
        assert_eq!(
            engine.action_for(ToolPermission::Read),
            Some(PolicyAction::Allow)
        );
        assert_eq!(
            engine.action_for(ToolPermission::Delete),
            Some(PolicyAction::Ask)
        );
        assert_eq!(
            engine.action_for(ToolPermission::Shell),
            Some(PolicyAction::Ask)
        );
        assert_eq!(
            engine.action_for(ToolPermission::External),
            Some(PolicyAction::Deny)
        );
        assert_eq!(
            engine.action_for(ToolPermission::Secret),
            Some(PolicyAction::Deny)
        );
    }

    #[test]
    fn alasan_sama_dengan_versi_node() {
        let engine = PolicyEngine::default();
        assert_eq!(
            engine.evaluate(ToolPermission::Read).reason,
            "diizinkan oleh kebijakan default"
        );
        assert_eq!(
            engine.evaluate(ToolPermission::Shell).reason,
            "memerlukan persetujuan pengguna"
        );
        assert_eq!(
            engine.evaluate(ToolPermission::Secret).reason,
            "ditolak oleh kebijakan default"
        );
    }

    #[test]
    fn override_plan_mode_menolak_mutasi() {
        let engine = PolicyEngine::with_overrides(&crate::agent::effort::PLAN_MODE_POLICY);
        assert_eq!(
            engine.evaluate(ToolPermission::Delete).action,
            PolicyAction::Deny
        );
        assert_eq!(
            engine.evaluate(ToolPermission::Read).action,
            PolicyAction::Allow
        );
    }
}
