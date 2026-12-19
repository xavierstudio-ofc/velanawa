// © 2026 Velanawa · Dibuat oleh Xavier · MIT License · VLNW-XVR-20261214

//! Indikator kerja, mirror output command, dan baris dispatch agent.
//!
//! Paritas dengan `src/cli/ui/activity.ts`: animasi hanya mengisi jeda sebelum
//! token pertama, output command tampil per baris berprefiks, dan non-TTY tidak
//! pernah menerima escape sequence.

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;

use crate::terminal::sanitize;

/// Bingkai animasi braille.
pub const ACTIVITY_FRAMES: [&str; 10] = ["⠋", "⠙", "⠹", "⠸", "⠼", "⠴", "⠦", "⠧", "⠇", "⠏"];

/// Ikon tetap per peran agent.
pub fn icon_for(role: &str) -> &'static str {
    match role {
        "build" => "⚒",
        "plan" => "◇",
        "lead" => "✦",
        "explorer" => "⌕",
        "reviewer" => "✓",
        "editor" => "✎",
        _ => "•",
    }
}

/// Baris dispatch antar-agent, misalnya `✦ lead → ⌕ explorer · cari konteks`.
pub fn dispatch_line(from: &str, to: &str, objective: &str) -> String {
    let short = if objective.chars().count() <= 60 {
        objective.to_string()
    } else {
        let mut cut: String = objective.chars().take(57).collect();
        cut.push_str("...");
        cut
    };

    format!(
        "{} {from} → {} {to} · {short}",
        icon_for(from),
        icon_for(to)
    )
}

/// Profil dan objective dari argumen `subagent_run`.
pub fn parse_dispatch(arguments_json: &str) -> Option<(String, String)> {
    let parsed: serde_json::Value = serde_json::from_str(arguments_json).ok()?;
    let object = parsed.as_object()?;
    let profile = object.get("profile")?.as_str()?.to_string();
    let objective = object
        .get("objective")
        .and_then(|value| value.as_str())
        .unwrap_or("")
        .to_string();
    Some((profile, objective))
}

/// Dispatch dari argumen JSON; argumen rusak ditampilkan tanpa detail.
pub fn describe_dispatch(from: &str, arguments_json: &str) -> String {
    match parse_dispatch(arguments_json) {
        Some((profile, objective)) => dispatch_line(from, &profile, &objective),
        None => dispatch_line(from, "subagent", ""),
    }
}

/// Satu baris animasi berputar di stderr.
///
/// `stop` idempoten dan menghentikan thread timer sebelum membersihkan baris,
/// sehingga prompt berikutnya tidak mendapat sisa `\r`.
pub struct WorkingIndicator {
    shared: Arc<Shared>,
}

struct Shared {
    active: AtomicBool,
    frame: AtomicUsize,
    enabled: bool,
    label: std::sync::Mutex<String>,
}

impl WorkingIndicator {
    pub fn new(enabled: bool) -> Self {
        Self {
            shared: Arc::new(Shared {
                active: AtomicBool::new(false),
                frame: AtomicUsize::new(0),
                enabled,
                label: std::sync::Mutex::new(String::new()),
            }),
        }
    }

    #[cfg(test)]
    pub fn active(&self) -> bool {
        self.shared.active.load(Ordering::Relaxed)
    }

    /// Memulai animasi; aman dipanggil berulang.
    pub fn start(&self, role: &str, label: &str) {
        if !self.shared.enabled {
            return;
        }

        if let Ok(mut current) = self.shared.label.lock() {
            *current = format!("{} {role} · {label}", icon_for(role));
        }

        self.stop();
        self.shared.active.store(true, Ordering::Relaxed);
        self.render();

        let shared = Arc::clone(&self.shared);
        std::thread::spawn(move || {
            while shared.active.load(Ordering::Relaxed) {
                std::thread::sleep(Duration::from_millis(120));
                if !shared.active.load(Ordering::Relaxed) {
                    break;
                }
                let frame = shared.frame.fetch_add(1, Ordering::Relaxed) % ACTIVITY_FRAMES.len();
                let label = shared
                    .label
                    .lock()
                    .map(|value| value.clone())
                    .unwrap_or_default();
                if !label.is_empty() {
                    draw(&format!("\r{} {label}\u{1b}[K", ACTIVITY_FRAMES[frame]));
                }
            }
        });
    }

    /// Berhenti dan bersihkan baris; idempoten.
    pub fn stop(&self) {
        self.shared.active.store(false, Ordering::Relaxed);
        if self.shared.enabled {
            draw("\r\u{1b}[K");
        }
    }

    fn render(&self) {
        let frame = self.shared.frame.load(Ordering::Relaxed) % ACTIVITY_FRAMES.len();
        let label = self
            .shared
            .label
            .lock()
            .map(|value| value.clone())
            .unwrap_or_default();
        draw(&format!("\r{} {label}\u{1b}[K", ACTIVITY_FRAMES[frame]));
    }
}

impl Drop for WorkingIndicator {
    fn drop(&mut self) {
        self.stop();
    }
}

fn draw(text: &str) {
    use std::io::Write;
    let stderr = std::io::stderr();
    let mut lock = stderr.lock();
    let _ = write!(lock, "{text}");
    let _ = lock.flush();
}

/// Menampilkan output command yang sedang berjalan (paritas terminal).
pub struct StreamMirror {
    enabled: bool,
    prefix: &'static str,
    carried: String,
}

impl StreamMirror {
    pub fn new(enabled: bool) -> Self {
        Self {
            enabled,
            prefix: "│ ",
            carried: String::new(),
        }
    }

    #[cfg(test)]
    pub fn enabled(&self) -> bool {
        self.enabled
    }

    pub fn push(&mut self, text: &str) {
        if text.is_empty() {
            return;
        }

        let combined = format!("{}{}", self.carried, text);
        let mut parts: Vec<&str> = combined.split('\n').collect();
        // Potongan terakhir belum tentu satu baris utuh.
        self.carried = parts.pop().unwrap_or_default().to_string();

        if !self.enabled {
            return;
        }

        for line in parts {
            print(&format!("{}{}\n", self.prefix, sanitize(line)));
        }
    }

    /// Menutup baris yang masih menggantung; dipanggil saat command selesai.
    pub fn flush(&mut self) {
        if !self.enabled || self.carried.is_empty() {
            self.carried.clear();
            return;
        }

        print(&format!("{}{}\n", self.prefix, sanitize(&self.carried)));
        self.carried.clear();
    }
}

fn print(text: &str) {
    use std::io::Write;
    let stdout = std::io::stdout();
    let mut lock = stdout.lock();
    let _ = write!(lock, "{text}");
    let _ = lock.flush();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dispatch_memotong_objective() {
        let line = dispatch_line("lead", "explorer", &"a".repeat(100));
        assert!(line.starts_with("✦ lead → ⌕ explorer · "));
        assert!(line.ends_with("..."));
    }

    #[test]
    fn argumen_rusak_tetap_menghasilkan_baris() {
        let line = describe_dispatch("lead", "bukan json");
        assert!(line.contains("subagent"));
    }

    #[test]
    fn mirror_non_tty_tidak_menulis() {
        let mut mirror = StreamMirror::new(false);
        mirror.push("halo\n");
        mirror.flush();
        assert!(!mirror.enabled());
    }

    #[test]
    fn mirror_menyimpan_baris_setengah() {
        let mut mirror = StreamMirror::new(false);
        mirror.push("a\nb");
        assert_eq!(mirror.carried, "b");
        mirror.flush();
        assert!(mirror.carried.is_empty());
    }

    #[test]
    fn indikator_non_tty_tidak_aktif() {
        let indicator = WorkingIndicator::new(false);
        indicator.start("build", "berpikir");
        assert!(!indicator.active());
        indicator.stop();
    }
}
