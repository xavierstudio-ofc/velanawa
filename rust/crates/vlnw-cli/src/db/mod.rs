// © 2026 Velanawa · Dibuat oleh Xavier · MIT License · VLNW-XVR-20261214

//! Persistensi riwayat chat berbasis SQLite (`rusqlite` bundled + WAL + FTS5).
//!
//! Fitur:
//! - Auto-save setiap turn beserta metadata (judul otomatis, timestamp, token, tool calls).
//! - Resume sesi lama dengan konteks ringkas.
//! - Pencarian kata kunci cepat di judul maupun isi pesan (FTS5 dengan fallback LIKE).
//! - Hapus satu/banyak sesi atau bersihkan semua riwayat.
//! - Migrasi idempoten dari file legacy `<dataDir>/sessions/*.jsonl`.

use std::path::{Path, PathBuf};

use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};

use crate::agent::session::{SessionEvent, SessionStore};
use crate::errors::{Result, VelanawaError};
use crate::provider::redact::redact;
use crate::tools::planner::iso_now;

const SCHEMA_SQL: &str = r#"
CREATE TABLE IF NOT EXISTS sessions (
    id              TEXT PRIMARY KEY,
    title           TEXT NOT NULL DEFAULT '',
    workspace       TEXT NOT NULL DEFAULT '',
    provider        TEXT NOT NULL DEFAULT '',
    model           TEXT NOT NULL DEFAULT '',
    summary         TEXT,
    input_tokens    INTEGER NOT NULL DEFAULT 0,
    output_tokens   INTEGER NOT NULL DEFAULT 0,
    tool_call_count INTEGER NOT NULL DEFAULT 0,
    created_at      TEXT NOT NULL,
    updated_at      TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS messages (
    id            INTEGER PRIMARY KEY AUTOINCREMENT,
    session_id    TEXT NOT NULL,
    seq           INTEGER NOT NULL,
    role          TEXT NOT NULL,
    content       TEXT NOT NULL,
    input_tokens  INTEGER NOT NULL DEFAULT 0,
    output_tokens INTEGER NOT NULL DEFAULT 0,
    created_at    TEXT NOT NULL,
    FOREIGN KEY (session_id) REFERENCES sessions(id) ON DELETE CASCADE
);

CREATE INDEX IF NOT EXISTS idx_messages_session_seq ON messages(session_id, seq);
CREATE INDEX IF NOT EXISTS idx_sessions_updated ON sessions(updated_at DESC);

CREATE TABLE IF NOT EXISTS tool_calls (
    id           INTEGER PRIMARY KEY AUTOINCREMENT,
    session_id   TEXT NOT NULL,
    call_id      TEXT NOT NULL,
    name         TEXT NOT NULL,
    arguments    TEXT NOT NULL DEFAULT '{}',
    ok           INTEGER NOT NULL DEFAULT 1,
    error_code   TEXT,
    duration_ms  INTEGER NOT NULL DEFAULT 0,
    output_bytes INTEGER NOT NULL DEFAULT 0,
    created_at   TEXT NOT NULL,
    FOREIGN KEY (session_id) REFERENCES sessions(id) ON DELETE CASCADE
);

CREATE INDEX IF NOT EXISTS idx_tool_calls_session ON tool_calls(session_id);
"#;

const FTS_SQL: &str = r#"
CREATE VIRTUAL TABLE IF NOT EXISTS messages_fts USING fts5(
    session_id UNINDEXED,
    title,
    content,
    tokenize = 'unicode61'
);
"#;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DbSessionSummary {
    pub id: String,
    pub title: String,
    pub workspace: String,
    pub provider: String,
    pub model: String,
    pub summary: Option<String>,
    pub input_tokens: u64,
    pub output_tokens: u64,
    pub tool_call_count: u64,
    pub message_count: u64,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DbMessage {
    pub seq: u64,
    pub role: String,
    pub content: String,
    pub input_tokens: u64,
    pub output_tokens: u64,
    pub created_at: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DbToolCall {
    pub call_id: String,
    pub name: String,
    pub arguments: String,
    pub ok: bool,
    pub error_code: Option<String>,
    pub duration_ms: u64,
    pub output_bytes: u64,
    pub created_at: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DbSessionDetail {
    pub session: DbSessionSummary,
    pub messages: Vec<DbMessage>,
    pub tool_calls: Vec<DbToolCall>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SearchHit {
    pub session_id: String,
    pub title: String,
    pub workspace: String,
    pub model: String,
    pub snippet: String,
    pub updated_at: String,
}

pub struct HistoryDb {
    path: PathBuf,
    conn: Connection,
    fts_enabled: bool,
}

fn db_err(code: &'static str, err: impl std::fmt::Display) -> VelanawaError {
    VelanawaError::new(code, format!("Database riwayat: {err}"))
}

/// Membuat judul singkat otomatis dari pesan pengguna pertama.
pub fn derive_title(text: &str) -> String {
    let single = text.split_whitespace().collect::<Vec<_>>().join(" ");
    let trimmed = single.trim();
    if trimmed.is_empty() {
        return "Sesi tanpa judul".to_string();
    }
    let max = 72usize;
    if trimmed.chars().count() <= max {
        return trimmed.to_string();
    }
    let mut cut: String = trimmed.chars().take(max - 1).collect();
    cut.push('…');
    cut
}

impl HistoryDb {
    /// Membuka (atau membuat) database SQLite persisten.
    pub fn open(path: impl AsRef<Path>, wal_mode: bool) -> Result<Self> {
        let path = path.as_ref().to_path_buf();
        if let Some(parent) = path.parent() {
            if !parent.as_os_str().is_empty() {
                std::fs::create_dir_all(parent)
                    .map_err(|err| db_err("ERR_DB_DIR_CREATE", err))?;
            }
        }

        let conn = Connection::open(&path).map_err(|err| db_err("ERR_DB_OPEN", err))?;
        Self::init(path, conn, wal_mode)
    }

    #[cfg(test)]
    pub fn open_in_memory() -> Result<Self> {
        let conn = Connection::open_in_memory().map_err(|err| db_err("ERR_DB_OPEN", err))?;
        Self::init(PathBuf::from(":memory:"), conn, false)
    }

    fn init(path: PathBuf, conn: Connection, wal_mode: bool) -> Result<Self> {
        conn.pragma_update(None, "foreign_keys", "ON")
            .map_err(|err| db_err("ERR_DB_PRAGMA", err))?;
        if wal_mode {
            let _ = conn.pragma_update(None, "journal_mode", "WAL");
        }
        conn.execute_batch(SCHEMA_SQL)
            .map_err(|err| db_err("ERR_DB_SCHEMA", err))?;
        let fts_enabled = conn.execute_batch(FTS_SQL).is_ok();

        Ok(Self {
            path,
            conn,
            fts_enabled,
        })
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn fts_enabled(&self) -> bool {
        self.fts_enabled
    }

    /// Membuat sesi baru atau memastikan sesi sudah terdaftar (idempoten).
    pub fn ensure_session(
        &self,
        id: &str,
        title: &str,
        workspace: &str,
        provider: &str,
        model: &str,
    ) -> Result<()> {
        let now = iso_now();
        let safe_title = redact(title, &[]);
        self.conn
            .execute(
                "INSERT OR IGNORE INTO sessions (id, title, workspace, provider, model, created_at, updated_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?6)",
                params![id, safe_title, workspace, provider, model, now],
            )
            .map_err(|err| db_err("ERR_DB_WRITE", err))?;
        Ok(())
    }

    /// Memperbarui judul/summary/model sesi jika berubah.
    pub fn update_session_meta(
        &self,
        id: &str,
        title: Option<&str>,
        provider: Option<&str>,
        model: Option<&str>,
        summary: Option<&str>,
    ) -> Result<()> {
        let now = iso_now();
        if let Some(t) = title {
            let safe = redact(t, &[]);
            self.conn
                .execute(
                    "UPDATE sessions SET title = ?2, updated_at = ?3 WHERE id = ?1",
                    params![id, safe, now],
                )
                .map_err(|err| db_err("ERR_DB_WRITE", err))?;
            if self.fts_enabled {
                let _ = self.conn.execute(
                    "INSERT INTO messages_fts (session_id, title, content) VALUES (?1, ?2, '')",
                    params![id, safe],
                );
            }
        }
        if let (Some(p), Some(m)) = (provider, model) {
            self.conn
                .execute(
                    "UPDATE sessions SET provider = ?2, model = ?3, updated_at = ?4 WHERE id = ?1",
                    params![id, p, m, now],
                )
                .map_err(|err| db_err("ERR_DB_WRITE", err))?;
        }
        if let Some(s) = summary {
            let safe = redact(s, &[]);
            self.conn
                .execute(
                    "UPDATE sessions SET summary = ?2, updated_at = ?3 WHERE id = ?1",
                    params![id, safe, now],
                )
                .map_err(|err| db_err("ERR_DB_WRITE", err))?;
        }
        Ok(())
    }

    /// Menyimpan satu pesan (turn) beserta pemakaian token, sekaligus memperbarui indeks pencarian.
    pub fn append_message(
        &self,
        session_id: &str,
        role: &str,
        content: &str,
        input_tokens: u64,
        output_tokens: u64,
    ) -> Result<u64> {
        let now = iso_now();
        let safe_content = redact(content, &[]);
        let next_seq: i64 = self
            .conn
            .query_row(
                "SELECT COALESCE(MAX(seq), 0) + 1 FROM messages WHERE session_id = ?1",
                params![session_id],
                |row| row.get(0),
            )
            .map_err(|err| db_err("ERR_DB_READ", err))?;

        self.conn
            .execute(
                "INSERT INTO messages (session_id, seq, role, content, input_tokens, output_tokens, created_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                params![
                    session_id,
                    next_seq,
                    role,
                    safe_content,
                    input_tokens as i64,
                    output_tokens as i64,
                    now
                ],
            )
            .map_err(|err| db_err("ERR_DB_WRITE", err))?;

        // Judul otomatis dari pesan user pertama jika masih kosong.
        let current_title: Option<String> = self
            .conn
            .query_row(
                "SELECT title FROM sessions WHERE id = ?1",
                params![session_id],
                |row| row.get(0),
            )
            .optional()
            .map_err(|err| db_err("ERR_DB_READ", err))?;

        let mut auto_title = String::new();
        if role == "user" && current_title.as_deref().unwrap_or("").is_empty() {
            auto_title = derive_title(&safe_content);
            self.conn
                .execute(
                    "UPDATE sessions SET title = ?2 WHERE id = ?1",
                    params![session_id, auto_title],
                )
                .map_err(|err| db_err("ERR_DB_WRITE", err))?;
        } else if let Some(t) = current_title {
            auto_title = t;
        }

        self.conn
            .execute(
                "UPDATE sessions
                 SET input_tokens = input_tokens + ?2,
                     output_tokens = output_tokens + ?3,
                     updated_at = ?4
                 WHERE id = ?1",
                params![session_id, input_tokens as i64, output_tokens as i64, now],
            )
            .map_err(|err| db_err("ERR_DB_WRITE", err))?;

        if self.fts_enabled {
            let _ = self.conn.execute(
                "INSERT INTO messages_fts (session_id, title, content) VALUES (?1, ?2, ?3)",
                params![session_id, auto_title, safe_content],
            );
        }

        Ok(next_seq.max(0) as u64)
    }

    /// Mencatat pemanggilan tool dalam sesi.
    pub fn record_tool_call(
        &self,
        session_id: &str,
        call_id: &str,
        name: &str,
        arguments: &str,
        ok: bool,
        error_code: Option<&str>,
        duration_ms: u64,
        output_bytes: u64,
    ) -> Result<()> {
        let now = iso_now();
        let safe_args = redact(arguments, &[]);
        self.conn
            .execute(
                "INSERT INTO tool_calls (session_id, call_id, name, arguments, ok, error_code, duration_ms, output_bytes, created_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
                params![
                    session_id,
                    call_id,
                    name,
                    safe_args,
                    i32::from(ok),
                    error_code,
                    duration_ms as i64,
                    output_bytes as i64,
                    now
                ],
            )
            .map_err(|err| db_err("ERR_DB_WRITE", err))?;

        self.conn
            .execute(
                "UPDATE sessions SET tool_call_count = tool_call_count + 1, updated_at = ?2 WHERE id = ?1",
                params![session_id, now],
            )
            .map_err(|err| db_err("ERR_DB_WRITE", err))?;

        Ok(())
    }

    /// Daftar sesi terbaru dulu.
    pub fn list_sessions(&self, limit: usize) -> Result<Vec<DbSessionSummary>> {
        let mut stmt = self
            .conn
            .prepare(
                "SELECT s.id, s.title, s.workspace, s.provider, s.model, s.summary,
                        s.input_tokens, s.output_tokens, s.tool_call_count,
                        (SELECT COUNT(*) FROM messages m WHERE m.session_id = s.id) AS msg_count,
                        s.created_at, s.updated_at
                 FROM sessions s
                 ORDER BY s.updated_at DESC, s.id ASC
                 LIMIT ?1",
            )
            .map_err(|err| db_err("ERR_DB_READ", err))?;

        let rows = stmt
            .query_map(params![limit as i64], |row| {
                Ok(DbSessionSummary {
                    id: row.get(0)?,
                    title: row.get(1)?,
                    workspace: row.get(2)?,
                    provider: row.get(3)?,
                    model: row.get(4)?,
                    summary: row.get(5)?,
                    input_tokens: row.get::<_, i64>(6)?.max(0) as u64,
                    output_tokens: row.get::<_, i64>(7)?.max(0) as u64,
                    tool_call_count: row.get::<_, i64>(8)?.max(0) as u64,
                    message_count: row.get::<_, i64>(9)?.max(0) as u64,
                    created_at: row.get(10)?,
                    updated_at: row.get(11)?,
                })
            })
            .map_err(|err| db_err("ERR_DB_READ", err))?;

        let mut list = Vec::new();
        for row in rows {
            list.push(row.map_err(|err| db_err("ERR_DB_READ", err))?);
        }
        Ok(list)
    }

    /// Mengambil detail lengkap satu sesi (metadata, pesan, tool calls).
    pub fn get_session(&self, id: &str) -> Result<Option<DbSessionDetail>> {
        let summary = self
            .conn
            .query_row(
                "SELECT s.id, s.title, s.workspace, s.provider, s.model, s.summary,
                        s.input_tokens, s.output_tokens, s.tool_call_count,
                        (SELECT COUNT(*) FROM messages m WHERE m.session_id = s.id),
                        s.created_at, s.updated_at
                 FROM sessions s
                 WHERE s.id = ?1",
                params![id],
                |row| {
                    Ok(DbSessionSummary {
                        id: row.get(0)?,
                        title: row.get(1)?,
                        workspace: row.get(2)?,
                        provider: row.get(3)?,
                        model: row.get(4)?,
                        summary: row.get(5)?,
                        input_tokens: row.get::<_, i64>(6)?.max(0) as u64,
                        output_tokens: row.get::<_, i64>(7)?.max(0) as u64,
                        tool_call_count: row.get::<_, i64>(8)?.max(0) as u64,
                        message_count: row.get::<_, i64>(9)?.max(0) as u64,
                        created_at: row.get(10)?,
                        updated_at: row.get(11)?,
                    })
                },
            )
            .optional()
            .map_err(|err| db_err("ERR_DB_READ", err))?;

        let Some(session) = summary else {
            return Ok(None);
        };

        let mut msg_stmt = self
            .conn
            .prepare(
                "SELECT seq, role, content, input_tokens, output_tokens, created_at
                 FROM messages WHERE session_id = ?1 ORDER BY seq ASC",
            )
            .map_err(|err| db_err("ERR_DB_READ", err))?;

        let messages = msg_stmt
            .query_map(params![id], |row| {
                Ok(DbMessage {
                    seq: row.get::<_, i64>(0)?.max(0) as u64,
                    role: row.get(1)?,
                    content: row.get(2)?,
                    input_tokens: row.get::<_, i64>(3)?.max(0) as u64,
                    output_tokens: row.get::<_, i64>(4)?.max(0) as u64,
                    created_at: row.get(5)?,
                })
            })
            .map_err(|err| db_err("ERR_DB_READ", err))?
            .collect::<std::result::Result<Vec<_>, _>>()
            .map_err(|err| db_err("ERR_DB_READ", err))?;

        let mut tool_stmt = self
            .conn
            .prepare(
                "SELECT call_id, name, arguments, ok, error_code, duration_ms, output_bytes, created_at
                 FROM tool_calls WHERE session_id = ?1 ORDER BY id ASC",
            )
            .map_err(|err| db_err("ERR_DB_READ", err))?;

        let tool_calls = tool_stmt
            .query_map(params![id], |row| {
                let ok_int: i32 = row.get(3)?;
                Ok(DbToolCall {
                    call_id: row.get(0)?,
                    name: row.get(1)?,
                    arguments: row.get(2)?,
                    ok: ok_int != 0,
                    error_code: row.get(4)?,
                    duration_ms: row.get::<_, i64>(5)?.max(0) as u64,
                    output_bytes: row.get::<_, i64>(6)?.max(0) as u64,
                    created_at: row.get(7)?,
                })
            })
            .map_err(|err| db_err("ERR_DB_READ", err))?
            .collect::<std::result::Result<Vec<_>, _>>()
            .map_err(|err| db_err("ERR_DB_READ", err))?;

        Ok(Some(DbSessionDetail {
            session,
            messages,
            tool_calls,
        }))
    }

    /// Pencarian cepat kata kunci di judul maupun isi percakapan.
    pub fn search_sessions(&self, query: &str, limit: usize) -> Result<Vec<SearchHit>> {
        let trimmed = query.trim();
        if trimmed.is_empty() {
            return Ok(Vec::new());
        }

        if self.fts_enabled {
            let escaped = trimmed
                .split_whitespace()
                .map(|word| format!("\"{}\"", word.replace('"', "\"\"")))
                .collect::<Vec<_>>()
                .join(" ");

            if let Ok(mut stmt) = self.conn.prepare(
                "SELECT s.id, s.title, s.workspace, s.model,
                        snippet(messages_fts, 2, '[', ']', '…', 14),
                        s.updated_at
                 FROM messages_fts
                 JOIN sessions s ON s.id = messages_fts.session_id
                 WHERE messages_fts MATCH ?1
                 ORDER BY s.updated_at DESC
                 LIMIT ?2",
            ) {
                let row_limit = (limit.saturating_mul(5)).max(20) as i64;
                if let Ok(rows) = stmt.query_map(params![escaped, row_limit], |row| {
                    let snippet_raw: String = row.get(4)?;
                    let title: String = row.get(1)?;
                    Ok(SearchHit {
                        session_id: row.get(0)?,
                        title: title.clone(),
                        workspace: row.get(2)?,
                        model: row.get(3)?,
                        snippet: if snippet_raw.trim().is_empty() {
                            title
                        } else {
                            snippet_raw
                        },
                        updated_at: row.get(5)?,
                    })
                }) {
                    let mut seen = std::collections::HashSet::new();
                    let mut hits = Vec::new();
                    let mut had_row_err = false;
                    for row in rows {
                        match row {
                            Ok(hit) => {
                                if seen.insert(hit.session_id.clone()) {
                                    hits.push(hit);
                                    if hits.len() >= limit {
                                        break;
                                    }
                                }
                            }
                            Err(_) => {
                                had_row_err = true;
                                break;
                            }
                        }
                    }
                    if !had_row_err {
                        return Ok(hits);
                    }
                }
            }
        }

        // Fallback LIKE jika FTS5 tidak tersedia atau query mengandung operator khusus.
        let pattern = format!("%{}%", trimmed.to_lowercase());
        let mut stmt = self
            .conn
            .prepare(
                "SELECT s.id, s.title, s.workspace, s.model,
                        COALESCE(
                            (SELECT m.content FROM messages m
                             WHERE m.session_id = s.id AND lower(m.content) LIKE ?1
                             ORDER BY m.seq ASC LIMIT 1),
                            s.title
                        ),
                        s.updated_at
                 FROM sessions s
                 WHERE lower(s.title) LIKE ?1
                    OR EXISTS (SELECT 1 FROM messages m WHERE m.session_id = s.id AND lower(m.content) LIKE ?1)
                 ORDER BY s.updated_at DESC
                 LIMIT ?2",
            )
            .map_err(|err| db_err("ERR_DB_READ", err))?;

        let rows = stmt
            .query_map(params![pattern, limit as i64], |row| {
                let raw: String = row.get(4)?;
                let snippet = raw.split_whitespace().collect::<Vec<_>>().join(" ");
                Ok(SearchHit {
                    session_id: row.get(0)?,
                    title: row.get(1)?,
                    workspace: row.get(2)?,
                    model: row.get(3)?,
                    snippet: derive_title(&snippet),
                    updated_at: row.get(5)?,
                })
            })
            .map_err(|err| db_err("ERR_DB_READ", err))?;

        let mut hits = Vec::new();
        for row in rows {
            hits.push(row.map_err(|err| db_err("ERR_DB_READ", err))?);
        }
        Ok(hits)
    }

    /// Menghapus satu sesi (dan pesan/tool calls/indeks FTS terkait).
    pub fn delete_session(&self, id: &str) -> Result<bool> {
        let deleted = self
            .conn
            .execute("DELETE FROM sessions WHERE id = ?1", params![id])
            .map_err(|err| db_err("ERR_DB_DELETE", err))?;
        if self.fts_enabled && deleted > 0 {
            let _ = self
                .conn
                .execute("DELETE FROM messages_fts WHERE session_id = ?1", params![id]);
        }
        Ok(deleted > 0)
    }

    /// Menghapus banyak sesi sekaligus; mengembalikan jumlah yang terhapus.
    pub fn delete_sessions(&self, ids: &[String]) -> Result<usize> {
        let mut count = 0usize;
        for id in ids {
            if self.delete_session(id)? {
                count += 1;
            }
        }
        Ok(count)
    }

    /// Menghapus seluruh riwayat chat.
    pub fn clear_sessions(&self) -> Result<usize> {
        let count = self
            .conn
            .execute("DELETE FROM sessions", [])
            .map_err(|err| db_err("ERR_DB_DELETE", err))?;
        if self.fts_enabled {
            let _ = self.conn.execute("DELETE FROM messages_fts", []);
        }
        Ok(count)
    }

    /// Ringkasan singkat sesi terakhir untuk injeksi konteks minimal.
    pub fn compact_resume_context(&self, id: &str, max_chars: usize) -> Result<Option<String>> {
        let Some(detail) = self.get_session(id)? else {
            return Ok(None);
        };
        let mut parts = Vec::new();
        if let Some(summary) = detail.session.summary.as_deref() {
            if !summary.trim().is_empty() {
                parts.push(format!("Summary: {}", summary.trim()));
            }
        }
        let recent = detail
            .messages
            .iter()
            .rev()
            .take(6)
            .collect::<Vec<_>>()
            .into_iter()
            .rev();
        for msg in recent {
            let text = msg.content.split_whitespace().collect::<Vec<_>>().join(" ");
            let clipped = if text.chars().count() > 280 {
                let mut c: String = text.chars().take(279).collect();
                c.push('…');
                c
            } else {
                text
            };
            parts.push(format!("{}: {}", msg.role, clipped));
        }

        let joined = parts.join("\n");
        if joined.chars().count() <= max_chars {
            Ok(Some(joined))
        } else {
            let start = joined.chars().count() - max_chars;
            Ok(Some(joined.chars().skip(start).collect()))
        }
    }

    /// Migrasi idempoten dari file legacy `<dataDir>/sessions/*.jsonl`.
    pub fn migrate_from_jsonl(&self, data_dir: &Path) -> Result<usize> {
        let store = SessionStore::new(data_dir);
        let entries = store.list();
        let mut migrated = 0usize;

        for entry in entries {
            let exists: Option<String> = self
                .conn
                .query_row(
                    "SELECT id FROM sessions WHERE id = ?1",
                    params![entry.id],
                    |row| row.get(0),
                )
                .optional()
                .map_err(|err| db_err("ERR_DB_READ", err))?;
            if exists.is_some() {
                continue;
            }

            let Ok(Some(record)) = store.get(&entry.id) else {
                continue;
            };
            let meta = record.meta.unwrap_or_default();
            let title = record
                .events
                .iter()
                .find_map(|ev| match ev {
                    SessionEvent::RunStarted { instruction, .. } => Some(derive_title(instruction)),
                    _ => None,
                })
                .unwrap_or_else(|| "Migrated session".to_string());

            self.ensure_session(
                &record.id,
                &title,
                &meta.workspace,
                &meta.provider,
                &meta.model,
            )?;
            if let Some(summary) = &meta.summary {
                self.update_session_meta(&record.id, None, None, None, Some(summary))?;
            }

            for event in record.events {
                match event {
                    SessionEvent::RunStarted { instruction, .. } => {
                        let _ = self.append_message(&record.id, "user", &instruction, 0, 0)?;
                    }
                    SessionEvent::AssistantText { text, .. } => {
                        let _ = self.append_message(&record.id, "assistant", &text, 0, 0)?;
                    }
                    SessionEvent::ToolResult {
                        id,
                        name,
                        ok,
                        code,
                        duration_ms,
                        output_bytes,
                        ..
                    } => {
                        let _ = self.record_tool_call(
                            &record.id,
                            &id,
                            &name,
                            "{}",
                            ok,
                            code.as_deref(),
                            duration_ms,
                            output_bytes,
                        )?;
                    }
                    _ => {}
                }
            }
            migrated += 1;
        }
        Ok(migrated)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn crud_dan_pencarian_fts_berjalan() {
        let db = HistoryDb::open_in_memory().unwrap();
        db.ensure_session("s1", "", "/repo", "openai", "gpt-5")
            .unwrap();
        db.append_message("s1", "user", "Perbaiki bug autentikasi JWT di Rust", 120, 0)
            .unwrap();
        db.append_message("s1", "assistant", "Token expired sudah ditangani.", 0, 80)
            .unwrap();
        db.record_tool_call("s1", "c1", "read_file", "{}", true, None, 15, 512)
            .unwrap();

        let list = db.list_sessions(20).unwrap();
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].input_tokens, 120);
        assert_eq!(list[0].output_tokens, 80);
        assert_eq!(list[0].tool_call_count, 1);
        assert_eq!(list[0].message_count, 2);
        assert!(list[0].title.contains("autentikasi"));

        let hits = db.search_sessions("autentikasi", 10).unwrap();
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].session_id, "s1");

        let hits_body = db.search_sessions("expired", 10).unwrap();
        assert_eq!(hits_body.len(), 1);

        let detail = db.get_session("s1").unwrap().unwrap();
        assert_eq!(detail.messages.len(), 2);
        assert_eq!(detail.tool_calls.len(), 1);

        assert!(db.delete_session("s1").unwrap());
        assert!(db.list_sessions(20).unwrap().is_empty());
    }

    #[test]
    fn batch_delete_dan_clear_dan_redaksi_secret() {
        let db = HistoryDb::open_in_memory().unwrap();
        db.ensure_session("a", "A", ".", "p", "m").unwrap();
        db.ensure_session("b", "B", ".", "p", "m").unwrap();
        db.ensure_session("c", "C", ".", "p", "m").unwrap();
        db.append_message("a", "user", "key sk-secretvalue12345678", 10, 0)
            .unwrap();

        let detail = db.get_session("a").unwrap().unwrap();
        assert!(!detail.messages[0].content.contains("sk-secretvalue12345678"));
        assert!(detail.messages[0].content.contains("[REDACTED]"));

        assert_eq!(db.delete_sessions(&["a".into(), "b".into()]).unwrap(), 2);
        assert_eq!(db.list_sessions(10).unwrap().len(), 1);
        assert_eq!(db.clear_sessions().unwrap(), 1);
        assert!(db.list_sessions(10).unwrap().is_empty());
    }
}
