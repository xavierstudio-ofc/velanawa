// © 2026 Velanawa · Dibuat oleh Xavier · MIT License · VLNW-XVR-20261214

//! `velanawa session list|show|delete|clear`.
//!
//! Paritas dengan `src/cli/commands/session.ts`: teks, kunci JSON, dan kode
//! exit sama. Session disimpan sebagai JSONL di `<dataDir>/sessions`.

use serde_json::json;

use crate::agent::session::{SessionMeta, SessionStore};
use crate::output;
use crate::paths::AppPaths;
use crate::terminal::sanitize;
use crate::theme::Theme;

fn one_line(text: &str, max: usize) -> String {
    let single = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if single.chars().count() <= max {
        return single;
    }

    let mut cut: String = single.chars().take(max.saturating_sub(1)).collect();
    cut.push('…');
    cut
}

fn describe(meta: &SessionMeta) -> String {
    let label = if !meta.provider.is_empty() && !meta.model.is_empty() {
        format!("{}/{}", meta.provider, meta.model)
    } else {
        "-".to_string()
    };
    let workspace = if meta.workspace.is_empty() {
        "-"
    } else {
        &meta.workspace
    };

    format!("{label} · {workspace}")
}

/// `velanawa session list`.
pub fn run_list(theme: &Theme, paths: &AppPaths, json_output: bool) -> i32 {
    let entries = SessionStore::new(&paths.data_dir).list();

    if json_output {
        output::json(&json!({ "sessions": entries }));
        return 0;
    }

    if entries.is_empty() {
        output::line(&theme.dim("Belum ada session tersimpan."));
        return 0;
    }

    output::line(&theme.bold("Session tersimpan"));
    for entry in entries {
        output::line(&format!(
            "  {}  {}",
            sanitize(&entry.id),
            theme.dim(&format!(
                "{} event · {}",
                entry.event_count, entry.created_at
            ))
        ));
        output::line(&format!(
            "    {}",
            theme.dim(&sanitize(&describe(&entry.meta)))
        ));
        if let Some(summary) = &entry.meta.summary {
            output::line(&format!(
                "    ringkasan: {}",
                sanitize(&one_line(summary, 100))
            ));
        }
    }

    0
}

/// `velanawa session show <id>`.
pub fn run_show(theme: &Theme, paths: &AppPaths, id: &str, json_output: bool) -> i32 {
    let record = match SessionStore::new(&paths.data_dir).get(id) {
        Ok(Some(record)) => record,
        Ok(None) => {
            output::error_line(&format!("Session tidak ditemukan: {}", sanitize(id)));
            return 1;
        }
        Err(error) => {
            output::error_line(&format!("Error: {}", error.message));
            return 1;
        }
    };

    if json_output {
        output::json(&serde_json::to_value(&record).unwrap_or(json!(null)));
        return 0;
    }

    output::line(&theme.bold(&format!("Session {}", sanitize(&record.id))));
    output::line(&format!("{} {}", theme.dim("Dibuat "), record.created_at));
    if let Some(meta) = &record.meta {
        output::line(&format!(
            "{} {}",
            theme.dim("Model  "),
            sanitize(&describe(meta))
        ));
        if let Some(summary) = &meta.summary {
            output::line(&format!(
                "{} {}",
                theme.dim("Ringkasan"),
                sanitize(&one_line(summary, 160))
            ));
        }
    }

    if record.corrupted > 0 {
        output::line(&theme.paint(
            crate::theme::Color::Warning,
            &format!("{} baris rusak dilewati", record.corrupted),
        ));
    }

    output::line("");
    for event in &record.events {
        output::line(&format!(
            "  {:>4} {}",
            event.seq(),
            sanitize(event.type_name())
        ));
    }

    0
}

/// `velanawa session delete <id>`.
pub fn run_delete(theme: &Theme, paths: &AppPaths, id: &str, json_output: bool) -> i32 {
    let removed = match SessionStore::new(&paths.data_dir).delete(id) {
        Ok(removed) => removed,
        Err(error) => {
            output::error_line(&format!("Error: {}", error.message));
            return 1;
        }
    };

    if !removed {
        output::error_line(&format!("Session tidak dapat dihapus: {}", sanitize(id)));
        return 1;
    }

    if json_output {
        output::json(&json!({ "deleted": id }));
    } else {
        let _ = theme;
        output::line(&format!("Session dihapus: {}", sanitize(id)));
    }

    0
}

/// `velanawa session clear`.
pub fn run_clear(theme: &Theme, paths: &AppPaths, json_output: bool) -> i32 {
    let count = SessionStore::new(&paths.data_dir).clear();

    if json_output {
        output::json(&json!({ "cleared": count }));
    } else {
        let _ = theme;
        output::line(&format!("{count} session dihapus."));
    }

    0
}
