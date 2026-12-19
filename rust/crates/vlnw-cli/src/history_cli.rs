// © 2026 Velanawa · Dibuat oleh Xavier · MIT License · VLNW-XVR-20261214

//! `velanawa history list|open|resume|search|delete|clear`.
//!
//! Menggunakan SQLite lokal (`velanawa.db`) dengan indeks pencarian FTS5 dan
//! konfirmasi aman sebelum menghapus riwayat.

use std::io::{self, Write};
use std::path::Path;

use serde_json::json;

use crate::db::HistoryDb;
use crate::env_config::RuntimeConfig;
use crate::errors::VelanawaError;
use crate::output;
use crate::paths::AppPaths;
use crate::terminal::sanitize;
use crate::theme::{Color, Theme};

fn open_db(paths: &AppPaths, workspace: &Path) -> Result<HistoryDb, VelanawaError> {
    let runtime = RuntimeConfig::load(workspace, &paths.config_dir).unwrap_or_default();
    let db_path = runtime.db_path(&paths.data_dir);
    let db = HistoryDb::open(&db_path, runtime.database.wal_mode)?;
    if runtime.database.auto_migrate_jsonl {
        let _ = db.migrate_from_jsonl(&paths.data_dir);
    }
    Ok(db)
}

fn confirm(prompt: &str) -> bool {
    if !output::stdout_is_tty() {
        return false;
    }
    let mut stderr = io::stderr();
    let _ = write!(stderr, "{prompt} [y/N]: ");
    let _ = stderr.flush();
    let mut answer = String::new();
    if io::stdin().read_line(&mut answer).is_err() {
        return false;
    }
    matches!(answer.trim().to_ascii_lowercase().as_str(), "y" | "yes")
}

/// `velanawa history list [--limit N]`
pub fn run_list(
    theme: &Theme,
    paths: &AppPaths,
    workspace: &Path,
    limit: usize,
    json_output: bool,
) -> i32 {
    let db = match open_db(paths, workspace) {
        Ok(db) => db,
        Err(error) => {
            output::error_line(&format!("Error: {}", error.message));
            return 1;
        }
    };

    let sessions = match db.list_sessions(limit) {
        Ok(items) => items,
        Err(error) => {
            output::error_line(&format!("Error: {}", error.message));
            return 1;
        }
    };

    if json_output {
        output::json(&json!({
            "database": db.path().to_string_lossy(),
            "ftsEnabled": db.fts_enabled(),
            "sessions": sessions,
        }));
        return 0;
    }

    if sessions.is_empty() {
        output::line(&theme.dim("Belum ada riwayat chat tersimpan di SQLite."));
        return 0;
    }

    output::line(&theme.bold(&format!(
        "Riwayat Chat ({}) {}",
        sessions.len(),
        theme.dim(&format!("· {}", db.path().display()))
    )));
    output::line("");
    for s in sessions {
        let title = if s.title.trim().is_empty() {
            "(tanpa judul)".to_string()
        } else {
            sanitize(&s.title)
        };
        let model = if !s.provider.is_empty() && !s.model.is_empty() {
            format!("{}/{}", s.provider, s.model)
        } else {
            "-".to_string()
        };
        output::line(&format!(
            "  {}  {}",
            theme.paint(Color::Primary, &sanitize(&s.id)),
            theme.bold(&title)
        ));
        output::line(&format!(
            "    {}",
            theme.dim(&format!(
                "{} pesan · {} tool · {}↑/{}↓ tok · {} · {}",
                s.message_count,
                s.tool_call_count,
                s.input_tokens,
                s.output_tokens,
                sanitize(&model),
                s.updated_at
            ))
        ));
    }
    0
}

/// `velanawa history open <id>`
pub fn run_open(
    theme: &Theme,
    paths: &AppPaths,
    workspace: &Path,
    id: &str,
    json_output: bool,
) -> i32 {
    let db = match open_db(paths, workspace) {
        Ok(db) => db,
        Err(error) => {
            output::error_line(&format!("Error: {}", error.message));
            return 1;
        }
    };

    let detail = match db.get_session(id) {
        Ok(Some(detail)) => detail,
        Ok(None) => {
            output::error_line(&format!("Sesi tidak ditemukan: {}", sanitize(id)));
            return 1;
        }
        Err(error) => {
            output::error_line(&format!("Error: {}", error.message));
            return 1;
        }
    };

    if json_output {
        output::json(&serde_json::to_value(&detail).unwrap_or_else(|_| json!(null)));
        return 0;
    }

    let s = &detail.session;
    output::line(&theme.bold(&format!(
        "{} {}",
        sanitize(&s.id),
        theme.dim(&format!("— {}", sanitize(&s.title)))
    )));
    output::line(&theme.dim(&format!(
        "workspace: {} · model: {}/{} · token: {}↑/{}↓ · tools: {} · updated: {}",
        sanitize(&s.workspace),
        sanitize(&s.provider),
        sanitize(&s.model),
        s.input_tokens,
        s.output_tokens,
        s.tool_call_count,
        s.updated_at
    )));
    if let Some(summary) = &s.summary {
        output::line(&format!(
            "{} {}",
            theme.paint(Color::Muted, "Ringkasan:"),
            sanitize(summary)
        ));
    }
    output::line("");
    for msg in &detail.messages {
        let badge = match msg.role.as_str() {
            "user" => theme.paint(Color::Primary, "USER"),
            "assistant" => theme.paint(Color::Success, "ASST"),
            other => theme.paint(Color::Muted, &other.to_uppercase()),
        };
        output::line(&format!(
            "[{badge}] {} {}",
            theme.dim(&format!("#{}", msg.seq)),
            theme.dim(&msg.created_at)
        ));
        for line in msg.content.lines() {
            output::line(&format!("  {}", sanitize(line)));
        }
        output::line("");
    }
    if !detail.tool_calls.is_empty() {
        output::line(&theme.bold(&format!("Tool calls ({})", detail.tool_calls.len())));
        for tc in &detail.tool_calls {
            let status = if tc.ok {
                theme.paint(Color::Success, "OK")
            } else {
                theme.paint(Color::Error, "ERR")
            };
            let err = tc
                .error_code
                .as_deref()
                .map(|c| format!(" ({c})"))
                .unwrap_or_default();
            output::line(&format!(
                "  {status} {} {} ms{} · {} B",
                sanitize(&tc.name),
                tc.duration_ms,
                sanitize(&err),
                tc.output_bytes
            ));
        }
    }
    0
}

/// `velanawa history resume <id>`: membuka sesi interaktif dengan konteks ringkas.
pub fn run_resume(
    theme: &Theme,
    paths: &AppPaths,
    workspace: &Path,
    id: &str,
    skills: &[String],
) -> i32 {
    let db = match open_db(paths, workspace) {
        Ok(db) => db,
        Err(error) => {
            output::error_line(&format!("Error: {}", error.message));
            return 1;
        }
    };

    let detail = match db.get_session(id) {
        Ok(Some(detail)) => detail,
        Ok(None) => {
            output::error_line(&format!("Sesi tidak ditemukan di SQLite: {}", sanitize(id)));
            return 1;
        }
        Err(error) => {
            output::error_line(&format!("Error: {}", error.message));
            return 1;
        }
    };

    let target_ws = if !detail.session.workspace.is_empty()
        && Path::new(&detail.session.workspace).is_dir()
    {
        Path::new(&detail.session.workspace).to_path_buf()
    } else {
        workspace.to_path_buf()
    };

    output::line(&format!(
        "{} {} {}",
        theme.paint(Color::Success, "Melanjutkan sesi"),
        theme.bold(&sanitize(&detail.session.id)),
        theme.dim(&format!("({})", sanitize(&detail.session.title)))
    ));

    crate::interactive::run(theme, paths, target_ws, Some(&detail.session.id), skills, false)
}

/// `velanawa history search <query> [--limit N]`
pub fn run_search(
    theme: &Theme,
    paths: &AppPaths,
    workspace: &Path,
    query: &str,
    limit: usize,
    json_output: bool,
) -> i32 {
    let db = match open_db(paths, workspace) {
        Ok(db) => db,
        Err(error) => {
            output::error_line(&format!("Error: {}", error.message));
            return 1;
        }
    };

    let hits = match db.search_sessions(query, limit) {
        Ok(hits) => hits,
        Err(error) => {
            output::error_line(&format!("Error: {}", error.message));
            return 1;
        }
    };

    if json_output {
        output::json(&json!({
            "query": query,
            "ftsEnabled": db.fts_enabled(),
            "hits": hits,
        }));
        return 0;
    }

    if hits.is_empty() {
        output::line(&theme.dim(&format!(
            "Tidak ada sesi yang cocok dengan \"{}\".",
            sanitize(query)
        )));
        return 0;
    }

    output::line(&theme.bold(&format!(
        "Hasil pencarian \"{}\" ({})",
        sanitize(query),
        hits.len()
    )));
    output::line("");
    for hit in hits {
        output::line(&format!(
            "  {}  {}",
            theme.paint(Color::Primary, &sanitize(&hit.session_id)),
            theme.bold(&sanitize(&hit.title))
        ));
        output::line(&format!(
            "    {}",
            sanitize(&hit.snippet.split_whitespace().collect::<Vec<_>>().join(" "))
        ));
        output::line(&format!(
            "    {}",
            theme.dim(&format!("{} · {}", sanitize(&hit.model), hit.updated_at))
        ));
    }
    0
}

/// `velanawa history delete <id>... [--yes]`
pub fn run_delete(
    theme: &Theme,
    paths: &AppPaths,
    workspace: &Path,
    ids: &[String],
    yes: bool,
    json_output: bool,
) -> i32 {
    if ids.is_empty() {
        output::error_line("Error: sebutkan minimal satu ID sesi untuk dihapus.");
        return 2;
    }

    if !yes {
        let prompt = if ids.len() == 1 {
            format!("Hapus sesi \"{}\" permanen?", sanitize(&ids[0]))
        } else {
            format!("Hapus {} sesi permanen?", ids.len())
        };
        if !confirm(&prompt) {
            output::line(&theme.dim("Dibatalkan. Gunakan --yes untuk melewati konfirmasi."));
            return 1;
        }
    }

    let db = match open_db(paths, workspace) {
        Ok(db) => db,
        Err(error) => {
            output::error_line(&format!("Error: {}", error.message));
            return 1;
        }
    };

    let deleted = match db.delete_sessions(ids) {
        Ok(count) => count,
        Err(error) => {
            output::error_line(&format!("Error: {}", error.message));
            return 1;
        }
    };

    if json_output {
        output::json(&json!({ "deletedCount": deleted, "requested": ids }));
    } else {
        output::line(&format!("{deleted} sesi dihapus dari database riwayat."));
    }
    0
}

/// `velanawa history clear [--yes]`
pub fn run_clear(
    theme: &Theme,
    paths: &AppPaths,
    workspace: &Path,
    yes: bool,
    json_output: bool,
) -> i32 {
    if !yes && !confirm("Hapus SELURUH riwayat chat Velanawa permanen?") {
        output::line(&theme.dim("Dibatalkan. Gunakan --yes untuk melewati konfirmasi."));
        return 1;
    }

    let db = match open_db(paths, workspace) {
        Ok(db) => db,
        Err(error) => {
            output::error_line(&format!("Error: {}", error.message));
            return 1;
        }
    };

    let cleared = match db.clear_sessions() {
        Ok(count) => count,
        Err(error) => {
            output::error_line(&format!("Error: {}", error.message));
            return 1;
        }
    };

    if json_output {
        output::json(&json!({ "cleared": cleared }));
    } else {
        output::line(&format!("{cleared} sesi dibersihkan dari database riwayat."));
    }
    0
}
