// © 2026 Velanawa · Dibuat oleh Xavier · MIT License · VLNW-XVR-20261214

//! Prompt approval untuk aksi berisiko (delete, shell, git-write, dsb.).
//!
//! Paritas dengan `src/cli/ui/approval.ts`. Tanpa TTY approval otomatis
//! ditolak (fail closed): command berisiko tidak pernah berjalan tanpa
//! persetujuan manusia. `delete_file` tidak cukup dengan "yes" — pengguna
//! harus mengetik ulang path persisnya.

use serde_json::Value;

use crate::agent::coordinator::{ApprovalFuture, ApprovalHandler};
use crate::agent::types::{ApprovalRequest, ToolPermission};
use crate::terminal::sanitize;
use crate::theme::{Color, Theme};

/// Sumber satu baris jawaban (biasanya editor baris interaktif).
pub type LineSource = std::sync::Arc<dyn Fn() -> Option<String> + Send + Sync>;

/// Menafsirkan jawaban approval; hanya `yes/y/ya` yang berarti setuju.
pub fn parse_decision(raw: &str) -> &'static str {
    match raw.trim().to_lowercase().as_str() {
        "y" | "yes" | "ya" => "yes",
        "n" | "no" | "tidak" => "no",
        "cancel" => "cancel",
        _ => "no",
    }
}

fn summarize_input(input: &Value, max_length: usize) -> String {
    let Some(object) = input.as_object() else {
        return String::new();
    };

    let mut fields: Vec<(String, String)> = object
        .iter()
        .map(|(key, value)| {
            let rendered = match value {
                Value::String(text) => text.clone(),
                other => other.to_string(),
            };
            let rendered = if rendered.chars().count() > max_length {
                let mut cut: String = rendered.chars().take(max_length).collect();
                cut.push_str("...");
                cut
            } else {
                rendered
            };
            (key.clone(), rendered)
        })
        .collect();
    fields.sort_by_key(|a| a.0.to_lowercase());

    fields
        .iter()
        .map(|(key, value)| format!("{key}: {value}"))
        .collect::<Vec<_>>()
        .join(" · ")
}

/// Path yang harus diketik ulang untuk menyetujui penghapusan file.
fn confirm_path(request: &ApprovalRequest) -> Option<String> {
    if request.tool_name != "delete_file" {
        return None;
    }

    request
        .input
        .get("path")
        .and_then(|value| value.as_str())
        .map(|value| value.trim().to_string())
        .filter(|value| !value.is_empty())
}

/// Membangun handler approval untuk satu sesi.
pub fn build_approval_handler(
    theme: &Theme,
    stdin_is_tty: bool,
    read_line: LineSource,
) -> ApprovalHandler {
    let theme = *theme;
    std::sync::Arc::new(move |request: ApprovalRequest| {
        let read_line = std::sync::Arc::clone(&read_line);
        let theme = theme;
        Box::pin(async move {
            if request.tool_name.trim().is_empty() {
                return false;
            }

            // Fail closed: tanpa TTY tidak ada approval.
            if !stdin_is_tty {
                crate::output::error_line(&theme.paint(
                    Color::Warning,
                    &format!(
                        "Persetujuan dibutuhkan untuk {} ({}), tetapi stdin bukan TTY; tool tidak dijalankan.",
                        request.tool_name,
                        permission_label(request.permission)
                    ),
                ));
                return false;
            }

            crate::output::error_line(
                &theme.bold(&format!("Persetujuan diperlukan: {}", request.tool_name)),
            );
            crate::output::error_line(&format!(
                "  permission: {}",
                permission_label(request.permission)
            ));
            if !request.description.trim().is_empty() {
                crate::output::error_line(&format!(
                    "  alasan     : {}",
                    sanitize(&request.description)
                ));
            }
            crate::output::error_line(&format!(
                "  detail     : {}",
                sanitize(&summarize_input(&request.input, 120))
            ));

            let deletion = confirm_path(&request);
            if let Some(path) = deletion {
                crate::output::error_line(&theme.paint(
                    Color::Warning,
                    &format!("  Hapus permanen: {}", sanitize(&path)),
                ));
                crate::output::error_line(
                    &theme.dim("  ketik path persis itu untuk melanjutkan, atau Enter untuk batal"),
                );

                let typed = tokio::task::spawn_blocking(move || (read_line)())
                    .await
                    .unwrap_or(None);
                return typed.map(|value| value.trim().to_string()).as_deref()
                    == Some(path.as_str());
            }

            crate::output::error_line(
                &theme.dim("  ketik  yes/y  untuk setuju · no/n  untuk tolak · cancel untuk batal"),
            );

            let answer = tokio::task::spawn_blocking(move || (read_line)())
                .await
                .unwrap_or(None);
            answer
                .map(|value| parse_decision(&value) == "yes")
                .unwrap_or(false)
        }) as ApprovalFuture
    })
}

/// Label permission untuk ditampilkan ke pengguna.
pub fn permission_label(permission: ToolPermission) -> &'static str {
    permission.as_str()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn request(tool: &str, input: Value) -> ApprovalRequest {
        ApprovalRequest {
            tool_name: tool.to_string(),
            permission: ToolPermission::Delete,
            description: "uji".to_string(),
            input,
        }
    }

    #[test]
    fn keputusan_hanya_yes_yang_setuju() {
        for value in ["yes", "Y", " ya ", "YES"] {
            assert_eq!(parse_decision(value), "yes", "{value}");
        }
        for value in ["", "no", "batal", "oke"] {
            assert_eq!(parse_decision(value), "no", "{value}");
        }
        assert_eq!(parse_decision("cancel"), "cancel");
    }

    #[test]
    fn ringkasan_input_terurut_dan_dipotong() {
        let text = summarize_input(
            &serde_json::json!({ "path": "a".repeat(200), "mode": "x" }),
            5,
        );
        assert!(text.starts_with("mode: x · path: aaaaa..."));
    }

    #[test]
    fn penghapusan_mewajibkan_path_persis() {
        let deletion = request("delete_file", serde_json::json!({ "path": "src/lama.rs" }));
        assert_eq!(confirm_path(&deletion), Some("src/lama.rs".to_string()));

        let other = request("edit_file", serde_json::json!({ "path": "src/lama.rs" }));
        assert_eq!(confirm_path(&other), None);
    }

    #[tokio::test]
    async fn tanpa_tty_selalu_ditolak() {
        let handler = build_approval_handler(
            &Theme::new(false),
            false,
            std::sync::Arc::new(|| Some("yes".to_string())),
        );

        let approved = handler(request(
            "run_shell",
            serde_json::json!({ "command": "dir" }),
        ))
        .await;
        assert!(!approved);
    }

    #[tokio::test]
    async fn path_salah_berarti_batal() {
        let handler = build_approval_handler(
            &Theme::new(false),
            true,
            std::sync::Arc::new(|| Some("src/lain.rs".to_string())),
        );
        assert!(
            !handler(request(
                "delete_file",
                serde_json::json!({ "path": "src/lama.rs" })
            ))
            .await
        );

        let ok = build_approval_handler(
            &Theme::new(false),
            true,
            std::sync::Arc::new(|| Some("  src/lama.rs ".to_string())),
        );
        assert!(
            ok(request(
                "delete_file",
                serde_json::json!({ "path": "src/lama.rs" })
            ))
            .await
        );
    }
}
