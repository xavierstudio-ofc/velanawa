// © 2026 Velanawa · Dibuat oleh Xavier · MIT License · VLNW-XVR-20261214

//! Sidebar dua halaman: sesi+setting dan agent.
//!
//! Paritas dengan `src/cli/ui/sidebar.ts`. Peran agent dipetakan ke profil
//! subagent yang sama supaya delegasi tetap memakai allowlist tool yang benar.

use crate::agent::subagent::SUBAGENT_PROFILES;

pub const AGENT_ROLES: [&str; 6] = ["build", "plan", "lead", "explorer", "reviewer", "editor"];
pub const SIDEBAR_PAGES: [&str; 2] = ["sessions", "agents"];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AgentRole {
    Build,
    Plan,
    Lead,
    Explorer,
    Reviewer,
    Editor,
}

impl AgentRole {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Build => "build",
            Self::Plan => "plan",
            Self::Lead => "lead",
            Self::Explorer => "explorer",
            Self::Reviewer => "reviewer",
            Self::Editor => "editor",
        }
    }

    pub fn parse(input: &str) -> Option<Self> {
        match input.trim().to_lowercase().as_str() {
            "build" => Some(Self::Build),
            "plan" => Some(Self::Plan),
            "lead" => Some(Self::Lead),
            "explorer" => Some(Self::Explorer),
            "reviewer" => Some(Self::Reviewer),
            "editor" => Some(Self::Editor),
            _ => None,
        }
    }

    pub fn description(self) -> &'static str {
        match self {
            Self::Build => "menulis dan mengubah file",
            Self::Plan => "membaca dan menganalisis tanpa menulis",
            Self::Lead => "memecah tugas dan memerintahkan agent lain",
            Self::Explorer => "menelusuri file dan mencari konteks",
            Self::Reviewer => "meninjau diff dan riwayat git",
            Self::Editor => "menerapkan patch yang sudah disetujui",
        }
    }

    /// Profil subagent yang dipakai saat peran ini mendelegasikan tugas.
    pub fn profile(self) -> Option<&'static str> {
        match self {
            Self::Build | Self::Plan => None,
            Self::Lead => Some("editor"),
            Self::Explorer => Some("explorer"),
            Self::Reviewer => Some("reviewer"),
            Self::Editor => Some("editor"),
        }
    }
}

/// Agent yang hanya membaca; dipakai untuk memaksa mode plan.
pub fn is_read_only_agent(role: AgentRole) -> bool {
    matches!(role, AgentRole::Plan | AgentRole::Explorer | AgentRole::Reviewer)
}

/// Instruksi delegasi untuk agent aktif; `None` bila bekerja sendiri.
pub fn delegation_hint(role: AgentRole) -> Option<&'static str> {
    if role != AgentRole::Lead {
        return None;
    }

    Some(
        "Pecah tugas menjadi langkah kecil dan delegasikan lewat subagent_run: \
         profil explorer untuk mencari konteks, reviewer untuk meninjau, \
         editor untuk menerapkan perubahan. Jalankan maksimal tiga subagent sekaligus \
         dan pastikan tidak ada dua yang menulis file yang sama.",
    )
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SidebarPage {
    Sessions,
    Agents,
}

impl SidebarPage {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Sessions => "sessions",
            Self::Agents => "agents",
        }
    }

    pub fn parse(input: &str) -> Option<Self> {
        match input.trim().to_lowercase().as_str() {
            "sessions" => Some(Self::Sessions),
            "agents" => Some(Self::Agents),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SidebarSession {
    pub id: String,
    pub event_count: u64,
    pub active: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SidebarSettings {
    pub mode: String,
    pub effort: String,
    pub model: Option<String>,
    pub workspace: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SidebarTask {
    pub agent: String,
    pub objective: String,
}

/// Merender sidebar sebagai teks biasa.
pub fn render_sidebar(
    page: SidebarPage,
    sessions: &[SidebarSession],
    settings: &SidebarSettings,
    active_agent: AgentRole,
    width: usize,
    tasks: &[SidebarTask],
) -> Vec<String> {
    let width = width.clamp(20, 34);
    let rule = "─".repeat(width);
    let mut lines: Vec<String> = Vec::new();

    let tab = |target: SidebarPage, label: &str| {
        if target == page {
            format!("[{label}]")
        } else {
            format!(" {label} ")
        }
    };

    let header = format!(
        "{} {}",
        tab(SidebarPage::Sessions, "sesi"),
        tab(SidebarPage::Agents, "agent")
    );
    lines.push(clip(&header, width));
    lines.push(rule.clone());

    if page == SidebarPage::Sessions {
        lines.push(format!("mode    {}", settings.mode));
        lines.push(format!("effort  {}", settings.effort));
        lines.push(format!(
            "model   {}",
            settings.model.as_deref().unwrap_or("-")
        ));
        lines.push(rule);
        lines.push(format!("sesi ({})", sessions.len()));

        if sessions.is_empty() {
            lines.push("  belum ada".to_string());
        }

        for session in sessions.iter().take(8) {
            let marker = if session.active { ">" } else { " " };
            lines.push(format!(" {marker} {}", session.id));
            lines.push(format!("   {} event", session.event_count));
        }

        if sessions.len() > 8 {
            lines.push(format!("  +{} lain", sessions.len() - 8));
        }
    } else {
        lines.push(format!("agent aktif: {}", active_agent.as_str()));
        lines.push(rule);

        for role in AGENT_ROLES.iter().filter_map(|role| AgentRole::parse(role)) {
            let task = tasks.iter().find(|task| task.agent == role.as_str());
            let marker = if role == active_agent { ">" } else { " " };

            if task.is_some() {
                lines.push(format!(" {marker}◐ {}", role.as_str()));
            } else {
                lines.push(format!(" {marker} {}", role.as_str()));
            }
            lines.push(format!("   {}", role.description()));

            if let Some(task) = task {
                let objective = if task.objective.chars().count() > width.saturating_sub(6) {
                    let mut cut: String = task
                        .objective
                        .chars()
                        .take(width.saturating_sub(9))
                        .collect();
                    cut.push_str("...");
                    cut
                } else {
                    task.objective.clone()
                };
                lines.push(format!("   → {objective}"));
            }
        }
    }

    lines.iter().map(|line| clip(line, width)).collect()
}

fn clip(line: &str, width: usize) -> String {
    if line.chars().count() <= width {
        return line.to_string();
    }

    let mut cut: String = line.chars().take(width.saturating_sub(1)).collect();
    cut.push('…');
    cut
}

/// Profil yang benar-benar dipakai delegasi; dipakai test kontrak.
pub fn delegated_profiles() -> Vec<&'static str> {
    let mut profiles: Vec<&'static str> = AGENT_ROLES
        .iter()
        .filter_map(|role| AgentRole::parse(role))
        .filter_map(|role| role.profile())
        .filter(|profile| SUBAGENT_PROFILES.contains(profile))
        .collect();
    profiles.sort_unstable();
    profiles.dedup();
    profiles
}

#[cfg(test)]
mod tests {
    use super::*;

    fn settings() -> SidebarSettings {
        SidebarSettings {
            mode: "build".to_string(),
            effort: "medium".to_string(),
            model: Some("mock/model-a".to_string()),
            workspace: "C:\\proyek".to_string(),
        }
    }

    #[test]
    fn halaman_sesi_menampilkan_setting_dan_sesi() {
        let sessions = vec![SidebarSession {
            id: "ses-1".to_string(),
            event_count: 3,
            active: true,
        }];
        let lines = render_sidebar(
            SidebarPage::Sessions,
            &sessions,
            &settings(),
            AgentRole::Build,
            34,
            &[],
        );
        assert!(lines[0].starts_with("[sesi]"));
        assert!(lines.iter().any(|line| line.contains("mock/model-a")));
        assert!(lines.iter().any(|line| line.contains("> ses-1")));
    }

    #[test]
    fn halaman_agent_menandai_tugas_berjalan() {
        let tasks = vec![SidebarTask {
            agent: "explorer".to_string(),
            objective: "cari konteks".to_string(),
        }];
        let lines = render_sidebar(
            SidebarPage::Agents,
            &[],
            &settings(),
            AgentRole::Lead,
            34,
            &tasks,
        );
        assert!(lines.iter().any(|line| line.contains("agent aktif: lead")));
        assert!(lines.iter().any(|line| line.contains("◐ explorer")));
        assert!(lines.iter().any(|line| line.contains("→ cari konteks")));
    }

    #[test]
    fn semua_profil_delegasi_dikenal_subagent() {
        let profiles = delegated_profiles();
        assert_eq!(profiles.len(), 3);
        assert!(profiles.contains(&"explorer"));
    }

    #[test]
    fn lebar_dibatasi() {
        let lines = render_sidebar(
            SidebarPage::Sessions,
            &[],
            &settings(),
            AgentRole::Build,
            500,
            &[],
        );
        assert!(lines.iter().all(|line| line.chars().count() <= 34));
    }

    #[test]
    fn agent_read_only_dikenali() {
        assert!(is_read_only_agent(AgentRole::Plan));
        assert!(is_read_only_agent(AgentRole::Explorer));
        assert!(is_read_only_agent(AgentRole::Reviewer));
        assert!(!is_read_only_agent(AgentRole::Build));
    }
}
