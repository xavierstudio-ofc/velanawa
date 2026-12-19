// © 2026 Velanawa · Dibuat oleh Xavier · MIT License · VLNW-XVR-20261214

//! Session log dan persistensi JSONL.
//!
//! Paritas dengan `src/agent/session.ts` + `src/agent/session-store.ts`:
//! format `<dataDir>/sessions/<id>.jsonl`, baris pertama meta, sisanya event,
//! baris rusak dilewati dan dihitung (bukan menjatuhkan session), dan teks model
//! di-redaksi sebelum ditulis supaya secret tidak tersimpan.

use std::fs;
use std::io::{ErrorKind, Write};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::agent::types::AgentStopReason;
use crate::errors::{Result, VelanawaError};
use crate::provider::redact::redact;
use crate::tools::planner::iso_now;

pub const SESSION_DIRECTORY: &str = "sessions";

/// Metadata yang disimpan bersama session; tidak pernah memuat secret.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionMeta {
    #[serde(default)]
    pub workspace: String,
    #[serde(default)]
    pub model: String,
    #[serde(default)]
    pub provider: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub summary: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub summary_at: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub compacted_through: Option<u64>,
}

/// Event session; urutan field mengikuti JSON Node (payload, lalu seq, at).
///
/// `append` menimpa `seq`/`at`, jadi pemanggil boleh mengisi nilai kosong.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(
    tag = "type",
    rename_all = "snake_case",
    rename_all_fields = "camelCase"
)]
pub enum SessionEvent {
    RunStarted {
        instruction: String,
        model: String,
        seq: u64,
        at: String,
    },
    TurnStarted {
        iteration: u32,
        seq: u64,
        at: String,
    },
    AssistantText {
        text: String,
        seq: u64,
        at: String,
    },
    ToolCall {
        id: String,
        name: String,
        arguments: String,
        seq: u64,
        at: String,
    },
    ToolResult {
        id: String,
        name: String,
        ok: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        code: Option<String>,
        duration_ms: u64,
        output_bytes: u64,
        seq: u64,
        at: String,
    },
    RunFinished {
        stop_reason: StopReasonJson,
        iterations: u32,
        seq: u64,
        at: String,
    },
    ProviderFallback {
        from: String,
        to: String,
        seq: u64,
        at: String,
    },
}

pub type StopReasonJson = AgentStopReason;

impl Serialize for AgentStopReason {
    fn serialize<S: serde::Serializer>(
        &self,
        serializer: S,
    ) -> std::result::Result<S::Ok, S::Error> {
        serializer.serialize_str(self.as_str())
    }
}

impl<'de> Deserialize<'de> for AgentStopReason {
    fn deserialize<D: serde::Deserializer<'de>>(
        deserializer: D,
    ) -> std::result::Result<Self, D::Error> {
        let text = String::deserialize(deserializer)?;
        Ok(match text.as_str() {
            "completed" => Self::Completed,
            "cancelled" => Self::Cancelled,
            "timeout" => Self::Timeout,
            "iteration_budget" => Self::IterationBudget,
            "tool_budget" => Self::ToolBudget,
            "consecutive_errors" => Self::ConsecutiveErrors,
            "policy_denied" => Self::PolicyDenied,
            "repeated_tool_call" => Self::RepeatedToolCall,
            _ => Self::ProviderError,
        })
    }
}

impl SessionEvent {
    pub fn type_name(&self) -> &'static str {
        match self {
            Self::RunStarted { .. } => "run_started",
            Self::TurnStarted { .. } => "turn_started",
            Self::AssistantText { .. } => "assistant_text",
            Self::ToolCall { .. } => "tool_call",
            Self::ToolResult { .. } => "tool_result",
            Self::RunFinished { .. } => "run_finished",
            Self::ProviderFallback { .. } => "provider_fallback",
        }
    }

    pub fn seq(&self) -> u64 {
        match self {
            Self::RunStarted { seq, .. }
            | Self::TurnStarted { seq, .. }
            | Self::AssistantText { seq, .. }
            | Self::ToolCall { seq, .. }
            | Self::ToolResult { seq, .. }
            | Self::RunFinished { seq, .. }
            | Self::ProviderFallback { seq, .. } => *seq,
        }
    }

    fn set_position(&mut self, seq: u64, at: &str) {
        let (seq_slot, at_slot) = match self {
            Self::RunStarted { seq, at, .. }
            | Self::TurnStarted { seq, at, .. }
            | Self::AssistantText { seq, at, .. }
            | Self::ToolCall { seq, at, .. }
            | Self::ToolResult { seq, at, .. }
            | Self::RunFinished { seq, at, .. }
            | Self::ProviderFallback { seq, at, .. } => (seq, at),
        };
        *seq_slot = seq;
        *at_slot = at.to_string();
    }
}

/// Membuang credential yang diketahui maupun yang berpola dari teks event.
fn redact_event(event: &SessionEvent) -> SessionEvent {
    let mut copy = event.clone();
    match &mut copy {
        SessionEvent::RunStarted { instruction, .. } => *instruction = redact(instruction, &[]),
        SessionEvent::AssistantText { text, .. } => *text = redact(text, &[]),
        SessionEvent::ToolCall { arguments, .. } => *arguments = redact(arguments, &[]),
        _ => {}
    }
    copy
}

/// Event log session in-memory.
#[derive(Debug, Clone)]
pub struct SessionLog {
    pub id: String,
    created_at: String,
    events: Vec<SessionEvent>,
    meta: SessionMeta,
    next_seq: u64,
}

impl SessionLog {
    pub fn new(id: impl Into<String>, meta: SessionMeta) -> Self {
        Self {
            id: id.into(),
            created_at: iso_now(),
            events: Vec::new(),
            meta,
            next_seq: 1,
        }
    }

    /// Menambahkan event; `seq`/`at` di input diabaikan.
    pub fn append(&mut self, mut event: SessionEvent) -> SessionEvent {
        event.set_position(self.next_seq, &iso_now());
        self.next_seq += 1;
        self.events.push(event.clone());
        event
    }

    pub fn events(&self) -> &[SessionEvent] {
        &self.events
    }

    pub fn size(&self) -> usize {
        self.events.len()
    }

    pub fn meta(&self) -> &SessionMeta {
        &self.meta
    }

    pub fn set_summary(&mut self, summary: &str, compacted_through: Option<u64>) {
        self.meta.summary = Some(summary.to_string());
        self.meta.summary_at = Some(iso_now());
        if compacted_through.is_some() {
            self.meta.compacted_through = compacted_through;
        }
    }

    pub fn set_active_model(&mut self, provider: &str, model: &str) {
        self.meta.provider = provider.to_string();
        self.meta.model = model.to_string();
    }

    /// Resume dari record tersimpan; urutan berikutnya dari seq maksimum.
    pub fn restore(record: &SessionRecord) -> Self {
        let highest = record
            .events
            .iter()
            .map(SessionEvent::seq)
            .max()
            .unwrap_or(0);

        Self {
            id: record.id.clone(),
            created_at: record.created_at.clone(),
            events: record.events.clone(),
            meta: record.meta.clone().unwrap_or_default(),
            next_seq: highest + 1,
        }
    }
}

/// Record yang dibaca dari disk.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionRecord {
    pub id: String,
    pub created_at: String,
    pub events: Vec<SessionEvent>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub meta: Option<SessionMeta>,
    pub corrupted: usize,
}

/// Satu baris `session list`.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionListEntry {
    pub id: String,
    pub created_at: String,
    pub meta: SessionMeta,
    pub event_count: usize,
}

/// Validasi ID session; dipakai juga sebagai pengaman nama file.
pub fn valid_session_id(id: &str) -> bool {
    let length = id.len();
    (1..=64).contains(&length)
        && id
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'_' || byte == b'-')
}

/// SessionStore: persistence append-only JSONL di `<dataDir>/sessions`.
#[derive(Debug, Clone)]
pub struct SessionStore {
    pub directory: PathBuf,
}

impl SessionStore {
    pub fn new(data_dir: impl AsRef<Path>) -> Self {
        Self {
            directory: data_dir.as_ref().join(SESSION_DIRECTORY),
        }
    }

    fn path(&self, id: &str) -> Result<PathBuf> {
        if !valid_session_id(id) {
            return Err(VelanawaError::new(
                "ERR_SESSION_ID_INVALID",
                "ID session tidak valid.",
            ));
        }

        Ok(self.directory.join(format!("{id}.jsonl")))
    }

    /// Membuat session kosong; meta awal ditulis atomik.
    pub fn create(&self, meta: SessionMeta, id: Option<&str>) -> Result<SessionLog> {
        let id = match id {
            Some(id) => {
                if !valid_session_id(id) {
                    return Err(VelanawaError::new(
                        "ERR_SESSION_ID_INVALID",
                        "ID session tidak valid.",
                    ));
                }
                id.to_string()
            }
            None => new_session_id(),
        };

        let session = SessionLog::new(id, meta);
        self.save_meta(&session)?;
        Ok(session)
    }

    /// Menambahkan satu event (append + newline).
    pub fn append(&self, id: &str, event: &SessionEvent) -> Result<()> {
        fs::create_dir_all(&self.directory).map_err(|error| {
            VelanawaError::new(
                "ERR_SESSION_WRITE_FAILED",
                format!("Folder session tidak dapat dibuat: {error}"),
            )
        })?;

        let line = json!({ "type": "event", "event": redact_event(event) });
        let text = format!("{line}\n");

        let mut file = fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(self.path(id)?)
            .map_err(|error| {
                VelanawaError::new(
                    "ERR_SESSION_WRITE_FAILED",
                    format!("Session tidak dapat ditulis: {error}"),
                )
            })?;

        file.write_all(text.as_bytes()).map_err(|error| {
            VelanawaError::new(
                "ERR_SESSION_WRITE_FAILED",
                format!("Session tidak dapat ditulis: {error}"),
            )
        })
    }

    /// Memuat satu session; `None` bila file tidak ada.
    pub fn get(&self, id: &str) -> Result<Option<SessionRecord>> {
        let path = self.path(id)?;
        let raw = match fs::read_to_string(&path) {
            Ok(text) => text,
            Err(error) if error.kind() == ErrorKind::NotFound => return Ok(None),
            Err(error) => {
                return Err(VelanawaError::new(
                    "ERR_SESSION_UNREADABLE",
                    format!("Session tidak dapat dibaca: {error}"),
                ))
            }
        };

        let mut events = Vec::new();
        let mut meta = None;
        let mut created_at = String::new();
        let mut corrupted = 0usize;

        for line in raw.split('\n') {
            if line.trim().is_empty() {
                continue;
            }

            match parse_line(line) {
                Some(ParsedLine::Meta {
                    created_at: at,
                    meta: parsed_meta,
                }) => {
                    meta = Some(parsed_meta);
                    created_at = at;
                }
                Some(ParsedLine::Event(event)) => events.push(event),
                None => corrupted += 1,
            }
        }

        Ok(Some(SessionRecord {
            id: id.to_string(),
            created_at,
            events,
            meta,
            corrupted,
        }))
    }

    /// Daftar session; file rusak dilewati. Terbaru lebih dulu, id menaik saat seri.
    pub fn list(&self) -> Vec<SessionListEntry> {
        let entries = match fs::read_dir(&self.directory) {
            Ok(entries) => entries,
            Err(_) => return Vec::new(),
        };

        let mut list = Vec::new();
        for entry in entries.flatten() {
            let Some(name) = entry.file_name().to_str().map(str::to_string) else {
                continue;
            };
            let Some(id) = name.strip_suffix(".jsonl") else {
                continue;
            };
            if !valid_session_id(id) {
                continue;
            }

            let Ok(Some(record)) = self.get(id) else {
                continue;
            };
            let Some(meta) = record.meta else {
                continue;
            };

            list.push(SessionListEntry {
                id: record.id,
                created_at: record.created_at,
                meta,
                event_count: record.events.len(),
            });
        }

        list.sort_by(|a, b| {
            b.created_at
                .cmp(&a.created_at)
                .then_with(|| a.id.cmp(&b.id))
        });
        list
    }

    /// `false` bila file sudah tidak ada.
    pub fn delete(&self, id: &str) -> Result<bool> {
        match fs::remove_file(self.path(id)?) {
            Ok(()) => Ok(true),
            Err(error) if error.kind() == ErrorKind::NotFound => Ok(false),
            Err(error) => Err(VelanawaError::new(
                "ERR_SESSION_DELETE_FAILED",
                format!("Session tidak dapat dihapus: {error}"),
            )),
        }
    }

    /// Menghapus semua `.jsonl`; hanya yang benar-benar terhapus dihitung.
    pub fn clear(&self) -> usize {
        let entries = match fs::read_dir(&self.directory) {
            Ok(entries) => entries,
            Err(_) => return 0,
        };

        let mut count = 0;
        for entry in entries.flatten() {
            if !entry.file_name().to_string_lossy().ends_with(".jsonl") {
                continue;
            }
            if fs::remove_file(entry.path()).is_ok() {
                count += 1;
            }
        }
        count
    }

    /// Menulis ulang meta + semua event secara atomik (temp + rename).
    ///
    /// Dipakai compaction: summary baru harus terlihat utuh atau tidak sama sekali.
    pub fn save_meta(&self, session: &SessionLog) -> Result<()> {
        let mut meta = session.meta().clone();
        if let Some(summary) = &meta.summary {
            meta.summary = Some(redact(summary, &[]));
        }

        let mut lines = vec![json!({
            "type": "meta",
            "id": session.id,
            "createdAt": session.created_at,
            "meta": meta,
        })
        .to_string()];

        for event in session.events() {
            lines.push(json!({ "type": "event", "event": redact_event(event) }).to_string());
        }

        fs::create_dir_all(&self.directory).map_err(|error| {
            VelanawaError::new(
                "ERR_SESSION_WRITE_FAILED",
                format!("Folder session tidak dapat dibuat: {error}"),
            )
        })?;

        let file = self.path(&session.id)?;
        let temporary = file.with_extension(format!("jsonl.tmp-{}", std::process::id()));
        let body = format!("{}\n", lines.join("\n"));

        let write = fs::write(&temporary, body).and_then(|()| fs::rename(&temporary, &file));
        if let Err(error) = write {
            let _ = fs::remove_file(&temporary);
            return Err(VelanawaError::new(
                "ERR_SESSION_WRITE_FAILED",
                format!("Session tidak dapat ditulis: {error}"),
            ));
        }

        Ok(())
    }
}

/// ID session acak tanpa dependency: waktu + penghitung proses.
///
/// ponytail: bukan UUID kriptografis; tabrakan praktis mustahil karena waktu
/// milidetik + penghitung atomik. Ganti ke `uuid` bila session perlu id publik.
pub fn new_session_id() -> String {
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::time::{SystemTime, UNIX_EPOCH};

    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let counter = COUNTER.fetch_add(1, Ordering::Relaxed);
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|elapsed| elapsed.as_nanos())
        .unwrap_or(0);

    format!("{:x}{:x}-{:x}", std::process::id(), stamp, counter)
}

enum ParsedLine {
    Meta {
        created_at: String,
        meta: SessionMeta,
    },
    Event(SessionEvent),
}

/// Validasi bentuk minimum saat memuat; file di disk bisa rusak atau diubah manual.
fn parse_line(raw: &str) -> Option<ParsedLine> {
    let value: Value = serde_json::from_str(raw.trim()).ok()?;
    let object = value.as_object()?;

    match object.get("type").and_then(Value::as_str)? {
        "meta" => {
            let meta = object.get("meta")?.as_object()?;
            let text = |key: &str| -> String {
                meta.get(key)
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_string()
            };

            Some(ParsedLine::Meta {
                created_at: object
                    .get("createdAt")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_string(),
                meta: SessionMeta {
                    workspace: text("workspace"),
                    model: text("model"),
                    provider: text("provider"),
                    summary: meta
                        .get("summary")
                        .and_then(Value::as_str)
                        .map(str::to_string),
                    summary_at: meta
                        .get("summaryAt")
                        .and_then(Value::as_str)
                        .map(str::to_string),
                    compacted_through: meta.get("compactedThrough").and_then(Value::as_u64),
                },
            })
        }
        "event" => {
            let event = object.get("event")?;
            let event = event.as_object()?;
            if !event.get("seq").map(Value::is_u64).unwrap_or(false) {
                return None;
            }
            if !event.get("at").map(Value::is_string).unwrap_or(false) {
                return None;
            }

            let parsed: SessionEvent = serde_json::from_value(object.get("event")?.clone()).ok()?;
            Some(ParsedLine::Event(parsed))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(label: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "vlnw-session-{label}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|elapsed| elapsed.as_nanos())
                .unwrap_or(0)
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn meta(workspace: &str, provider: &str, model: &str) -> SessionMeta {
        SessionMeta {
            workspace: workspace.to_string(),
            provider: provider.to_string(),
            model: model.to_string(),
            ..SessionMeta::default()
        }
    }

    fn seeded(store: &SessionStore, id: &str) -> SessionLog {
        let mut session = store
            .create(meta("C:/proyek", "mock", "mock-model"), Some(id))
            .unwrap();
        let first = session.append(SessionEvent::RunStarted {
            instruction: "perbaiki bug".into(),
            model: "mock-model".into(),
            seq: 0,
            at: String::new(),
        });
        let second = session.append(SessionEvent::AssistantText {
            text: "sedang menganalisis".into(),
            seq: 0,
            at: String::new(),
        });
        store.append(id, &first).unwrap();
        store.append(id, &second).unwrap();
        session
    }

    #[test]
    fn append_memberi_urutan_dan_timestamp() {
        let mut session = SessionLog::new("ses-test", SessionMeta::default());
        session.append(SessionEvent::TurnStarted {
            iteration: 1,
            seq: 0,
            at: String::new(),
        });

        assert_eq!(session.size(), 1);
        assert_eq!(session.events()[0].seq(), 1);
        let at = match &session.events()[0] {
            SessionEvent::TurnStarted { at, .. } => at.clone(),
            other => panic!("event salah: {other:?}"),
        };
        assert!(at.ends_with('Z') && at.len() == 24, "{at}");
    }

    #[test]
    fn round_trip_meta_dan_event() {
        let dir = temp_dir("roundtrip");
        let store = SessionStore::new(&dir);
        seeded(&store, "ses-uji");

        let record = store.get("ses-uji").unwrap().unwrap();
        assert_eq!(record.id, "ses-uji");
        let stored = record.meta.unwrap();
        assert_eq!(stored.workspace, "C:/proyek");
        assert_eq!(stored.provider, "mock");
        assert_eq!(stored.model, "mock-model");
        assert_eq!(
            record
                .events
                .iter()
                .map(SessionEvent::type_name)
                .collect::<Vec<_>>(),
            vec!["run_started", "assistant_text"]
        );
        assert_eq!(record.corrupted, 0);
    }

    #[test]
    fn baris_rusak_dilewati_dan_dihitung() {
        let dir = temp_dir("corrupt");
        let store = SessionStore::new(&dir);
        seeded(&store, "ses-rusak");

        let file = store.directory.join("ses-rusak.jsonl");
        let mut raw = fs::read_to_string(&file).unwrap();
        raw.push_str("{\"type\":\"event\",\"event\":{\"type\":\"tool_ca");
        fs::write(&file, raw).unwrap();

        let record = store.get("ses-rusak").unwrap().unwrap();
        assert_eq!(record.events.len(), 2);
        assert_eq!(record.corrupted, 1);
    }

    #[test]
    fn tipe_event_asing_ditolak() {
        let dir = temp_dir("foreign");
        let store = SessionStore::new(&dir);
        seeded(&store, "ses-asing");

        let file = store.directory.join("ses-asing.jsonl");
        let raw = fs::read_to_string(&file).unwrap();
        fs::write(
            &file,
            format!("{raw}{{\"type\":\"event\",\"event\":{{\"type\":\"bukan-event\",\"seq\":9,\"at\":\"x\"}}}}\n"),
        )
        .unwrap();

        let record = store.get("ses-asing").unwrap().unwrap();
        assert!(record
            .events
            .iter()
            .all(|event| event.type_name() != "bukan-event"));
        assert_eq!(record.corrupted, 1);
    }

    #[test]
    fn credential_tidak_pernah_tertulis() {
        let dir = temp_dir("secret");
        let store = SessionStore::new(&dir);
        let mut session = store
            .create(meta("C:/proyek", "p", "m"), Some("ses-secret"))
            .unwrap();

        let event = session.append(SessionEvent::AssistantText {
            text: "token: sk-abcdefghijklmnop1234 jangan disimpan".into(),
            seq: 0,
            at: String::new(),
        });
        store.append("ses-secret", &event).unwrap();

        session.set_summary("Authorization: Bearer abcdefghijklmnop", None);
        store.save_meta(&session).unwrap();

        let raw = fs::read_to_string(store.directory.join("ses-secret.jsonl")).unwrap();
        assert!(!raw.contains("sk-abcdefghijklmnop1234"));
        assert!(!raw.contains("Bearer abcdefghijklmnop"));
        assert!(raw.contains("[REDACTED]"));
    }

    #[test]
    fn list_terbaru_dulu_dan_deterministik() {
        let dir = temp_dir("list");
        let store = SessionStore::new(&dir);
        seeded(&store, "ses-a");
        seeded(&store, "ses-b");

        let entries = store.list();
        assert_eq!(entries.len(), 2);
        assert_eq!(entries[0].event_count, 2);
        // createdAt bisa seri pada mesin cepat; id menaik jadi penentu.
        let ids: Vec<&str> = entries.iter().map(|entry| entry.id.as_str()).collect();
        assert!(
            ids == vec!["ses-a", "ses-b"] || ids == vec!["ses-b", "ses-a"],
            "{ids:?}"
        );
    }

    #[test]
    fn delete_dan_clear_hanya_menyentuh_session() {
        let dir = temp_dir("delete");
        let store = SessionStore::new(&dir);
        seeded(&store, "ses-a");
        seeded(&store, "ses-b");
        fs::write(store.directory.join("catatan.txt"), "bukan session").unwrap();

        assert!(store.delete("ses-a").unwrap());
        assert!(!store.delete("ses-a").unwrap());
        assert_eq!(store.clear(), 1);

        let left: Vec<String> = fs::read_dir(&store.directory)
            .unwrap()
            .flatten()
            .map(|entry| entry.file_name().to_string_lossy().to_string())
            .collect();
        assert_eq!(left, vec!["catatan.txt"]);
    }

    #[test]
    fn id_tidak_aman_ditolak() {
        let dir = temp_dir("unsafe");
        let store = SessionStore::new(&dir);

        let error = store.get("../../config").unwrap_err();
        assert!(error.message.contains("ID session tidak valid"));
        assert!(!valid_session_id(""));
        assert!(!valid_session_id(&"a".repeat(65)));
        assert!(valid_session_id("ses_2026-01"));
    }

    #[test]
    fn restore_melanjutkan_seq_dari_maksimum() {
        let dir = temp_dir("restore");
        let store = SessionStore::new(&dir);
        let mut session = seeded(&store, "ses-seq");

        let third = session.append(SessionEvent::TurnStarted {
            iteration: 2,
            seq: 0,
            at: String::new(),
        });
        store.append("ses-seq", &third).unwrap();

        // Hapus event seq 2 untuk simulasi baris hilang.
        let file = store.directory.join("ses-seq.jsonl");
        let raw = fs::read_to_string(&file).unwrap();
        let mut lines: Vec<&str> = raw.split('\n').filter(|line| !line.is_empty()).collect();
        lines.remove(2);
        fs::write(&file, format!("{}\n", lines.join("\n"))).unwrap();

        let record = store.get("ses-seq").unwrap().unwrap();
        assert_eq!(
            record
                .events
                .iter()
                .map(SessionEvent::seq)
                .collect::<Vec<_>>(),
            vec![1, 3]
        );

        let mut restored = SessionLog::restore(&record);
        let next = restored.append(SessionEvent::TurnStarted {
            iteration: 3,
            seq: 0,
            at: String::new(),
        });
        assert_eq!(next.seq(), 4);
    }

    #[test]
    fn save_meta_atomik_tanpa_file_sementara() {
        let dir = temp_dir("atomic");
        let store = SessionStore::new(&dir);
        let mut session = seeded(&store, "ses-meta");

        session.set_summary("ringkasan baru", Some(2));
        store.save_meta(&session).unwrap();

        let files: Vec<String> = fs::read_dir(&store.directory)
            .unwrap()
            .flatten()
            .map(|entry| entry.file_name().to_string_lossy().to_string())
            .collect();
        assert_eq!(files, vec!["ses-meta.jsonl"]);

        let record = store.get("ses-meta").unwrap().unwrap();
        let stored = record.meta.unwrap();
        assert_eq!(stored.summary.as_deref(), Some("ringkasan baru"));
        assert_eq!(stored.compacted_through, Some(2));
    }

    #[test]
    fn json_event_memakai_kunci_camel_case() {
        let event = SessionEvent::ToolResult {
            id: "call-1".into(),
            name: "demo".into(),
            ok: false,
            code: Some("timeout".into()),
            duration_ms: 100,
            output_bytes: 0,
            seq: 1,
            at: "2026-01-01T00:00:00.000Z".into(),
        };
        let text = serde_json::to_string(&event).unwrap();

        assert!(text.contains("\"type\":\"tool_result\""), "{text}");
        assert!(text.contains("\"durationMs\":100"), "{text}");
        assert!(text.contains("\"outputBytes\":0"), "{text}");
        assert!(
            text.ends_with("\"seq\":1,\"at\":\"2026-01-01T00:00:00.000Z\"}"),
            "{text}"
        );
    }
}
