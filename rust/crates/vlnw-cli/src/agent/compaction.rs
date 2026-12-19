// © 2026 Velanawa · Dibuat oleh Xavier · MIT License · VLNW-XVR-20261214

//! Ringkasan konteks untuk compaction/resume.
//!
//! Paritas dengan `src/agent/compaction.ts`. Deterministik (tanpa panggilan
//! model) dan selalu ditandai sebagai ringkasan supaya model tidak
//! memperlakukannya sebagai instruksi pengguna.

use serde_json::Value;

use crate::agent::session::{SessionEvent, SessionLog};

/// Penanda ringkasan buatan Velanawa.
pub const SUMMARY_MARKER: &str = "[RINGKASAN KONTEKS: ringkasan, bukan pesan asli]";

const DEFAULT_MAX_CHARS: usize = 4_000;
const MAX_ITEMS_PER_SECTION: usize = 20;

fn clip(text: &str, max: usize) -> String {
    let single = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if single.chars().count() <= max {
        return single;
    }

    let keep = max.saturating_sub(3);
    let mut cut: String = single.chars().take(keep).collect();
    cut.push_str("...");
    cut
}

fn touched_path(name: &str, raw: &str) -> Option<String> {
    if !matches!(
        name,
        "create_file" | "edit_file" | "apply_patch" | "delete_file"
    ) {
        return None;
    }

    let parsed: Value = serde_json::from_str(raw).ok()?;
    let object = parsed.as_object()?;

    if let Some(path) = object.get("path").and_then(Value::as_str) {
        return Some(path.to_string());
    }

    let patches = object.get("patches")?.as_array()?;
    let mut paths: Vec<String> = Vec::new();
    for entry in patches {
        if let Some(path) = entry.get("path").and_then(Value::as_str) {
            if !paths.iter().any(|seen| seen == path) {
                paths.push(path.to_string());
            }
        }
    }

    if paths.is_empty() {
        None
    } else {
        Some(paths.join(", "))
    }
}

#[derive(Default)]
struct Collected {
    goals: Vec<String>,
    decisions: Vec<String>,
    changes: Vec<String>,
    commands: Vec<String>,
    errors: Vec<String>,
    unfinished: bool,
}

fn collect(events: &[SessionEvent]) -> Collected {
    let mut collected = Collected::default();

    for event in events {
        match event {
            SessionEvent::RunStarted { instruction, .. } => {
                collected.goals.push(instruction.clone());
                collected.unfinished = true;
            }
            SessionEvent::AssistantText { text, .. } => {
                if !text.trim().is_empty() {
                    collected.decisions.push(text.clone());
                }
            }
            SessionEvent::ToolCall {
                name, arguments, ..
            } => {
                if let Some(path) = touched_path(name, arguments) {
                    collected.changes.push(format!("{name}: {path}"));
                }

                if name == "run_shell" {
                    if let Ok(parsed) = serde_json::from_str::<Value>(arguments) {
                        let command = parsed.get("command").and_then(Value::as_str).unwrap_or("?");
                        let args: Vec<&str> = parsed
                            .get("args")
                            .and_then(Value::as_array)
                            .map(|list| list.iter().filter_map(Value::as_str).collect())
                            .unwrap_or_default();
                        collected.commands.push(
                            std::iter::once(command)
                                .chain(args)
                                .collect::<Vec<_>>()
                                .join(" "),
                        );
                    }
                }
            }
            SessionEvent::ToolResult { name, ok, code, .. } => {
                if !ok {
                    collected
                        .errors
                        .push(format!("{name}: {}", code.as_deref().unwrap_or("gagal")));
                }
            }
            SessionEvent::RunFinished { .. } => collected.unfinished = false,
            _ => {}
        }
    }

    collected
}

fn section(title: &str, items: &[String], max_item_chars: usize) -> Vec<String> {
    let mut unique: Vec<String> = Vec::new();
    for item in items {
        let clipped = clip(item, max_item_chars);
        if !unique.contains(&clipped) {
            unique.push(clipped);
        }
    }

    if unique.is_empty() {
        return Vec::new();
    }

    let start = unique.len().saturating_sub(MAX_ITEMS_PER_SECTION);
    let shown = &unique[start..];
    let mut lines = vec![format!("{title}:")];
    lines.extend(shown.iter().map(|entry| format!("- {entry}")));

    if unique.len() > shown.len() {
        lines.push(format!(
            "- ({} item lebih lama dipotong)",
            unique.len() - shown.len()
        ));
    }

    lines
}

/// Membuat ringkasan konteks dari event session.
pub fn build_summary(
    instruction: &str,
    events: &[SessionEvent],
    previous_summary: Option<&str>,
    max_chars: Option<usize>,
) -> String {
    let max_chars = max_chars.unwrap_or(DEFAULT_MAX_CHARS);
    let collected = collect(events);
    let goal = collected
        .goals
        .last()
        .map(String::as_str)
        .unwrap_or(instruction);

    let mut lines = vec![SUMMARY_MARKER.to_string()];

    if let Some(previous) = previous_summary {
        if !previous.trim().is_empty() {
            lines.push("Ringkasan sebelumnya:".to_string());
            lines.push(clip(previous, max_chars / 4));
        }
    }

    lines.push(format!("Tujuan: {}", clip(goal, 500)));
    lines.extend(section(
        "Keputusan/jawaban penting",
        &collected.decisions,
        240,
    ));
    lines.extend(section("File berubah", &collected.changes, 200));
    lines.extend(section("Command/test dijalankan", &collected.commands, 200));
    lines.extend(section("Error tool", &collected.errors, 160));
    lines.push(if collected.unfinished {
        "Pekerjaan tersisa: run terakhir belum selesai (dibatalkan/timeout/berhenti).".to_string()
    } else {
        "Pekerjaan tersisa: tidak ada run yang belum selesai.".to_string()
    });

    let joined = lines.join("\n");
    if joined.chars().count() <= max_chars {
        return joined;
    }

    let suffix = "\n[... ringkasan dipotong pada batas konteks]";
    let keep = max_chars.saturating_sub(suffix.chars().count());
    let mut cut: String = joined.chars().take(keep).collect();
    cut.push_str(suffix);
    cut
}

/// `true` bila teks ini ringkasan Velanawa, bukan pesan asli.
pub fn is_summary(text: &str) -> bool {
    text.starts_with(SUMMARY_MARKER)
}

/// Ringkasan baru = ringkasan lama + event yang belum tercakup.
pub fn compact_session(session: &mut SessionLog, max_chars: Option<usize>) -> (String, u64) {
    let through = session.meta().compacted_through.unwrap_or(0);
    let previous = session.meta().summary.clone();
    let events = session.events().to_vec();

    let additional: Vec<SessionEvent> = events.iter().skip(through as usize).cloned().collect();

    if additional.is_empty() && previous.is_some() {
        return (previous.unwrap_or_default(), through);
    }

    let last_run = events
        .iter()
        .rev()
        .find_map(|event| match event {
            SessionEvent::RunStarted { instruction, .. } => Some(instruction.clone()),
            _ => None,
        })
        .unwrap_or_default();

    let summary = build_summary(&last_run, &additional, previous.as_deref(), max_chars);
    let compacted_through = events.len() as u64;

    session.set_summary(&summary, Some(compacted_through));
    (summary, compacted_through)
}

/// Perkiraan kasar token dari karakter; bukan angka nyata provider.
pub fn estimate_tokens(text: &str) -> usize {
    text.chars().count().div_ceil(4)
}

pub fn should_compact(context_chars: usize, budget_chars: usize, threshold: f64) -> bool {
    budget_chars > 0 && context_chars as f64 >= budget_chars as f64 * threshold
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agent::session::SessionMeta;

    fn session() -> SessionLog {
        SessionLog::new(
            "ses-u",
            SessionMeta {
                workspace: "C:/p".into(),
                model: "m".into(),
                provider: "p".into(),
                ..SessionMeta::default()
            },
        )
    }

    fn run(session: &mut SessionLog, instruction: &str) {
        let event = SessionEvent::RunStarted {
            instruction: instruction.into(),
            model: "m".into(),
            seq: 0,
            at: String::new(),
        };
        session.append(event);
    }

    fn text(session: &mut SessionLog, value: &str) {
        let event = SessionEvent::AssistantText {
            text: value.into(),
            seq: 0,
            at: String::new(),
        };
        session.append(event);
    }

    #[test]
    fn ringkasan_selalu_ditandai() {
        let mut log = session();
        run(&mut log, "perbaiki bug login");
        text(&mut log, "menemukan penyebab di auth.ts");

        let summary = build_summary("perbaiki bug login", log.events(), None, None);
        assert!(summary.starts_with(SUMMARY_MARKER));
        assert!(summary.contains("Tujuan: perbaiki bug login"));
        assert!(summary.contains("menemukan penyebab di auth.ts"));
        assert!(is_summary(&summary));
        assert!(!is_summary("halo"));
    }

    #[test]
    fn file_dan_command_ikut_tercatat() {
        let mut log = session();
        let call = SessionEvent::ToolCall {
            id: "c1".into(),
            name: "edit_file".into(),
            arguments: "{\"path\":\"src/a.ts\"}".into(),
            seq: 0,
            at: String::new(),
        };
        log.append(call);
        let shell = SessionEvent::ToolCall {
            id: "c2".into(),
            name: "run_shell".into(),
            arguments: "{\"command\":\"cargo\",\"args\":[\"test\"]}".into(),
            seq: 0,
            at: String::new(),
        };
        log.append(shell);
        let failed = SessionEvent::ToolResult {
            id: "c2".into(),
            name: "run_shell".into(),
            ok: false,
            code: Some("timeout".into()),
            duration_ms: 1,
            output_bytes: 0,
            seq: 0,
            at: String::new(),
        };
        log.append(failed);

        let summary = build_summary("x", log.events(), None, None);
        assert!(summary.contains("edit_file: src/a.ts"), "{summary}");
        assert!(summary.contains("cargo test"), "{summary}");
        assert!(summary.contains("run_shell: timeout"), "{summary}");
    }

    #[test]
    fn ringkasan_dipotong_pada_batas_karakter() {
        let mut log = session();
        for index in 0..80 {
            text(
                &mut log,
                &format!("keputusan nomor {index} yang cukup panjang"),
            );
        }

        let summary = build_summary("x", log.events(), None, Some(400));
        assert!(
            summary.chars().count() <= 400,
            "{}",
            summary.chars().count()
        );
        assert!(summary.ends_with("[... ringkasan dipotong pada batas konteks]"));
    }

    #[test]
    fn compact_hanya_menambah_event_baru() {
        let mut log = session();
        run(&mut log, "tujuan awal");
        text(&mut log, "langkah satu");

        let (first, through) = compact_session(&mut log, None);
        assert_eq!(through, 2);
        assert_eq!(log.meta().compacted_through, Some(2));
        assert!(first.contains("langkah satu"));

        text(&mut log, "langkah dua");
        let (second, through) = compact_session(&mut log, None);
        assert_eq!(through, 3);
        // Ringkasan lama ikut dipertahankan, isi baru ditambahkan.
        assert!(second.contains("Ringkasan sebelumnya:"), "{second}");
        assert!(second.contains("langkah dua"), "{second}");
    }

    #[test]
    fn compact_tanpa_event_baru_memakai_ringkasan_lama() {
        let mut log = session();
        run(&mut log, "tujuan");
        compact_session(&mut log, None);

        let before = log.meta().summary.clone();
        let (summary, through) = compact_session(&mut log, None);
        assert_eq!(Some(summary), before);
        assert_eq!(through, log.events().len() as u64);
    }

    #[test]
    fn ambang_compaction_memakai_rasio() {
        assert!(!should_compact(79, 100, 0.8));
        assert!(should_compact(80, 100, 0.8));
        assert!(!should_compact(100, 0, 0.8));
        assert_eq!(estimate_tokens("abcd"), 1);
        assert_eq!(estimate_tokens("abcde"), 2);
    }
}
