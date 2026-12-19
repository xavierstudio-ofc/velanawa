// © 2026 Velanawa · Dibuat oleh Xavier · MIT License · VLNW-XVR-20261214

//! Sidebar kiri: mode, effort, model, dan sesi tersimpan.
//!
//! Satu agent saja, jadi sidebar tidak lagi punya halaman peran agent.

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

/// Merender sidebar sebagai teks biasa.
pub fn render_sidebar(
    sessions: &[SidebarSession],
    settings: &SidebarSettings,
    width: usize,
) -> Vec<String> {
    let width = width.clamp(20, 34);
    let rule = "─".repeat(width);
    let mut lines: Vec<String> = Vec::new();

    lines.push(clip("velanawa", width));
    lines.push(rule.clone());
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
    fn menampilkan_setting_dan_sesi() {
        let sessions = vec![SidebarSession {
            id: "ses-1".to_string(),
            event_count: 3,
            active: true,
        }];
        let lines = render_sidebar(&sessions, &settings(), 34);
        assert!(lines.iter().any(|line| line.contains("mock/model-a")));
        assert!(lines.iter().any(|line| line.contains("> ses-1")));
    }

    #[test]
    fn lebar_dibatasi() {
        let lines = render_sidebar(&[], &settings(), 500);
        assert!(lines.iter().all(|line| line.chars().count() <= 34));
    }
}
