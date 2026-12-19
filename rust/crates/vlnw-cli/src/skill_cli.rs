// © 2026 Velanawa · Dibuat oleh Xavier · MIT License · VLNW-XVR-20261214

//! `velanawa skill list|show`.
//!
//! Paritas dengan `src/cli/commands/skill.ts`: teks, kunci JSON, dan trust
//! (project tidak tepercaya, user tepercaya) sama dengan versi Node.

use std::path::Path;

use serde_json::json;

use crate::output;
use crate::skills::{discover_skills, Skill, SkillDiscovery, SkillLimits};
use crate::terminal::sanitize;
use crate::theme::{Color, Theme};

fn trust_label(skill: &Skill) -> String {
    if skill.trust == crate::skills::SkillTrust::Untrusted {
        format!("tidak tepercaya ({})", skill.source.as_str())
    } else {
        format!("tepercaya ({})", skill.source.as_str())
    }
}

fn one_line(text: &str, max: usize) -> String {
    let single = sanitize(text)
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    if single.chars().count() <= max {
        single
    } else {
        let mut cut: String = single.chars().take(max.saturating_sub(1)).collect();
        cut.push('…');
        cut
    }
}

fn discover(workspace: &Path, config_dir: &Path) -> SkillDiscovery {
    discover_skills(workspace, config_dir, SkillLimits::default())
}

fn discovery_json(discovery: &SkillDiscovery) -> serde_json::Value {
    json!({
        "searchedDirectories": {
            "project": discovery.project_directory,
            "user": discovery.user_directory,
        },
        "skills": discovery.skills.iter().map(|skill| {
            let mut payload = json!({
                "name": skill.name,
                "description": skill.description,
                "allowedTools": skill.allowed_tools,
                "source": skill.source.as_str(),
                "trust": skill.trust.as_str(),
                "path": skill.path,
                "bodyTruncated": skill.body_truncated,
                "references": skill.references.iter().map(|reference| json!({
                    "name": reference.name,
                    "bytes": reference.bytes,
                })).collect::<Vec<_>>(),
            });
            if let Some(version) = &skill.version {
                payload["version"] = json!(version);
            }
            payload
        }).collect::<Vec<_>>(),
        "invalid": discovery.invalid.iter().map(|entry| json!({
            "source": entry.source.as_str(),
            "name": entry.name,
            "path": entry.path,
            "reason": entry.reason,
        })).collect::<Vec<_>>(),
    })
}

/// `velanawa skill list [workspace]`.
pub fn run_list(theme: &Theme, workspace: &Path, config_dir: &Path, json_output: bool) -> i32 {
    let discovery = discover(workspace, config_dir);

    if json_output {
        output::json(&discovery_json(&discovery));
        return 0;
    }

    output::line(&theme.bold("Skills"));
    output::line(&theme.dim(&format!(
        "project: {} · user: {}",
        discovery.project_directory,
        sanitize(&discovery.user_directory)
    )));
    output::line("");

    if discovery.skills.is_empty() {
        output::line("Tidak ada skill valid.");
    }

    for skill in &discovery.skills {
        let version = skill
            .version
            .as_ref()
            .map(|version| format!("@{}", sanitize(version)))
            .unwrap_or_default();
        output::line(&format!(
            "{}  {}",
            theme.bold(&format!("{}{}", sanitize(&skill.name), version)),
            theme.dim(&format!("[{}]", trust_label(skill)))
        ));
        output::line(&format!(
            "  {} {}",
            theme.dim("deskripsi"),
            one_line(&skill.description, 110)
        ));
        output::line(&format!(
            "  {} {} · allowed-tools: {}",
            theme.dim("sumber   "),
            sanitize(&skill.path),
            if skill.allowed_tools.is_empty() {
                "(kosong)".to_string()
            } else {
                sanitize(&skill.allowed_tools.join(", "))
            }
        ));
        if !skill.references.is_empty() {
            let list = skill
                .references
                .iter()
                .map(|reference| {
                    format!("{} ({} byte)", sanitize(&reference.name), reference.bytes)
                })
                .collect::<Vec<_>>()
                .join(", ");
            output::line(&format!("  {} {}", theme.dim("referensi"), list));
        }
    }

    for invalid in &discovery.invalid {
        output::error_line(&theme.paint(
            Color::Warning,
            &format!(
                "Skill tidak valid ({}) {}: {}",
                invalid.source.as_str(),
                sanitize(&invalid.path),
                sanitize(&invalid.reason)
            ),
        ));
    }

    output::line("");
    output::line(&theme.dim(&format!(
        "{} skill valid · {} tidak valid · skill hanya instruksi, tidak pernah dijalankan otomatis.",
        discovery.skills.len(),
        discovery.invalid.len()
    )));
    0
}

/// `velanawa skill show <nama> [workspace]`.
pub fn run_show(
    theme: &Theme,
    workspace: &Path,
    config_dir: &Path,
    name: &str,
    json_output: bool,
) -> i32 {
    let discovery = discover(workspace, config_dir);
    let Some(skill) = discovery.skills.iter().find(|skill| skill.name == name) else {
        output::error_line(&theme.paint(
            Color::Error,
            &format!("Skill tidak ditemukan: {}", sanitize(name)),
        ));
        return 1;
    };

    if json_output {
        let mut payload = json!({
            "name": skill.name,
            "description": skill.description,
            "allowedTools": skill.allowed_tools,
            "source": skill.source.as_str(),
            "trust": skill.trust.as_str(),
            "path": skill.path,
            "body": skill.body,
            "bodyTruncated": skill.body_truncated,
            "references": skill.references.iter().map(|reference| json!({
                "name": reference.name,
                "bytes": reference.bytes,
            })).collect::<Vec<_>>(),
        });
        if let Some(version) = &skill.version {
            payload["version"] = json!(version);
        }
        output::json(&payload);
        return 0;
    }

    output::line(&theme.bold(&format!("Skill: {}", sanitize(&skill.name))));
    output::line(&format!(
        "  {} {}",
        theme.dim("versi      "),
        skill.version.as_deref().unwrap_or("-")
    ));
    output::line(&format!(
        "  {} {} · {}",
        theme.dim("sumber     "),
        skill.source.as_str(),
        sanitize(&skill.path)
    ));
    output::line(&format!(
        "  {} {}",
        theme.dim("trust      "),
        trust_label(skill)
    ));
    output::line(&format!(
        "  {} {}",
        theme.dim("deskripsi  "),
        one_line(&skill.description, 300)
    ));
    output::line(&format!(
        "  {} {} {}",
        theme.dim("allowed    "),
        if skill.allowed_tools.is_empty() {
            "(kosong)".to_string()
        } else {
            sanitize(&skill.allowed_tools.join(", "))
        },
        theme.dim("(metadata; bukan pemberian izin)")
    ));
    output::line(&format!(
        "  {} {}",
        theme.dim("referensi  "),
        if skill.references.is_empty() {
            "-".to_string()
        } else {
            skill
                .references
                .iter()
                .map(|reference| {
                    format!("{} ({} byte)", sanitize(&reference.name), reference.bytes)
                })
                .collect::<Vec<_>>()
                .join(", ")
        }
    ));
    output::line("");
    output::line(&theme.dim("Instruksi (ditambahkan berlabel ke konteks hanya bila dipilih):"));
    for line in sanitize(&skill.body).split('\n') {
        output::line(&format!("  {line}"));
    }
    if skill.body_truncated {
        output::line(&theme.dim("  [... isi dipotong pada batas ukuran]"));
    }
    output::line("");
    output::line(&theme.dim(
        "Skill tidak dapat mengubah policy inti, menonaktifkan approval, atau membuka akses di luar workspace.",
    ));
    0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn satu_baris_memotong_dengan_elipsis() {
        let text = "a".repeat(200);
        let short = one_line(&text, 10);
        assert_eq!(short.chars().count(), 10);
        assert!(short.ends_with('…'));
    }

    #[test]
    fn spaasi_dinormalkan() {
        assert_eq!(one_line("a   b\n c", 40), "a b c");
    }
}
