// © 2026 Velanawa · Dibuat oleh Xavier · MIT License · VLNW-XVR-20261214

//! Penulisan output CLI.
//!
//! Data selalu ke stdout, diagnostik selalu ke stderr. Semua pewarnaan
//! diputuskan oleh [`crate::theme`] sehingga pemanggil tidak pernah menulis
//! escape sequence sendiri.

use std::io::{self, IsTerminal, Write};
use std::sync::{Arc, Mutex, OnceLock};

/// Jenis potongan output yang dialihkan ke TUI.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OutputKind {
    /// Baris stdout biasa.
    Line,
    /// Baris diagnostik (stderr).
    Error,
    /// Teks mentah tanpa baris baru (streaming token).
    Raw,
}

pub type OutputSink = Arc<dyn Fn(OutputKind, &str) + Send + Sync>;

fn sink_slot() -> &'static Mutex<Option<OutputSink>> {
    static SLOT: OnceLock<Mutex<Option<OutputSink>>> = OnceLock::new();
    SLOT.get_or_init(|| Mutex::new(None))
}

/// Mengalihkan seluruh output ke TUI selama sesi layar penuh aktif.
pub fn set_sink(sink: Option<OutputSink>) {
    if let Ok(mut slot) = sink_slot().lock() {
        *slot = sink;
    }
}

fn route(kind: OutputKind, text: &str) -> bool {
    let sink = sink_slot().lock().ok().and_then(|slot| slot.clone());
    match sink {
        Some(sink) => {
            sink(kind, text);
            true
        }
        None => false,
    }
}

/// Menulis satu baris ke stdout.
pub fn line(text: &str) {
    if route(OutputKind::Line, text) {
        return;
    }
    let stdout = io::stdout();
    let mut lock = stdout.lock();
    // Kegagalan tulis (mis. pipa ditutup) bukan alasan untuk panic.
    let _ = writeln!(lock, "{text}");
}

/// Menulis satu baris ke stderr.
pub fn error_line(text: &str) {
    if route(OutputKind::Error, text) {
        return;
    }
    let stderr = io::stderr();
    let mut lock = stderr.lock();
    let _ = writeln!(lock, "{text}");
}

/// Menulis teks apa adanya ke stdout (tanpa baris baru).
///
/// Dipakai streaming token dan pembersih layar; pemanggil wajib memastikan
/// tidak ada escape sequence saat output bukan TTY.
pub fn raw(text: &str) {
    if route(OutputKind::Raw, text) {
        return;
    }
    let stdout = io::stdout();
    let mut lock = stdout.lock();
    let _ = write!(lock, "{text}");
    let _ = lock.flush();
}

/// Menulis JSON stabil (indentasi 2 spasi, tanpa ANSI) ke stdout.
pub fn json(value: &serde_json::Value) {
    match serde_json::to_string_pretty(value) {
        Ok(text) => line(&text),
        Err(error) => error_line(&format!("JSON tidak dapat dibentuk: {error}")),
    }
}

/// Apakah stdout adalah terminal.
pub fn stdout_is_tty() -> bool {
    io::stdout().is_terminal()
}
