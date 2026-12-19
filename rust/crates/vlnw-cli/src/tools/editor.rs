// © 2026 Velanawa · Dibuat oleh Xavier · MIT License · VLNW-XVR-20261214

//! Tool `open_in_vscode`.
//!
//! Paritas dengan `src/tools/editor.ts`: hanya aktif bila sesi benar-benar
//! berjalan di terminal VS Code, memakai CLI resmi `code --reuse-window --goto`,
//! dan tidak punya akses ke extension API.

use std::path::{Path, PathBuf};

use serde_json::json;

use crate::agent::tools::{ToolDefinition, ToolOutcome};
use crate::agent::types::ToolPermission;
use crate::provider::redact::truncate;
use crate::tools::process::{run_process, ProcessRequest};
use crate::tools::ToolError;

const MAX_PATH_LENGTH: usize = 4_096;
const MAX_LINE: i64 = 10_000_000;

/// `TERM_PROGRAM=vscode` atau variabel `VSCODE_*`.
pub fn detect_vscode() -> bool {
    if std::env::var("TERM_PROGRAM")
        .map(|value| value.eq_ignore_ascii_case("vscode"))
        .unwrap_or(false)
    {
        return true;
    }

    std::env::vars().any(|(name, _)| name.starts_with("VSCODE_") && name != "VSCODE_CLI")
}

fn failure(message: impl Into<String>) -> ToolOutcome {
    ToolOutcome {
        output: message.into(),
        is_error: true,
    }
}

/// Normalisasi path gaya POSIX tanpa membiarkan `..` keluar workspace.
fn normalize_input(raw: &str) -> Option<String> {
    let unified = raw.replace('\\', "/");

    // Paritas `path.posix.isAbsolute`: `/x` dan `C:/x` bukan path relatif.
    let bytes = unified.as_bytes();
    if unified.starts_with('/')
        || (bytes.len() > 1 && bytes[1] == b':' && bytes[0].is_ascii_alphabetic())
    {
        return None;
    }

    let mut segments: Vec<&str> = Vec::new();

    for segment in unified.split('/') {
        match segment {
            "" | "." => continue,
            ".." => {
                if segments.pop().is_none() {
                    return None;
                }
            }
            other => segments.push(other),
        }
    }

    if segments.is_empty() {
        return None;
    }

    Some(segments.join("/"))
}

pub fn create_editor_tools(
    workspace_root: &Path,
    timeout_ms: u64,
) -> Result<Vec<ToolDefinition>, ToolError> {
    let root: PathBuf = std::fs::canonicalize(workspace_root).unwrap_or_else(|_| workspace_root.to_path_buf());

    let tool = ToolDefinition::new(
        "open_in_vscode",
        "Membuka file di jendela VS Code yang sedang aktif (CLI `code`). Hanya tersedia saat Velanawa dijalankan dari terminal VS Code dan selalu memerlukan persetujuan pengguna (permission shell).",
        json!({
            "type": "object",
            "properties": {
                "path": { "type": "string", "description": "Path relatif terhadap workspace." },
                "line": { "type": "integer", "minimum": 1, "description": "Baris yang difokuskan." },
            },
            "required": ["path"],
            "additionalProperties": false,
        }),
        ToolPermission::Shell,
        {
            let root = root.clone();
            move |input, _context| {
                let root = root.clone();
                Box::pin(async move { run_open(&root, timeout_ms, &input).await })
            }
        },
    )
    .with_timeout(timeout_ms);

    Ok(vec![tool])
}

async fn run_open(
    root: &Path,
    timeout_ms: u64,
    input: &serde_json::Value,
) -> Result<ToolOutcome, String> {
    if !detect_vscode() {
        return Ok(failure(
            "Sesi ini tidak berjalan di terminal VS Code, jadi integrasi editor tidak dipakai. Buka file secara manual atau jalankan Velanawa dari terminal VS Code.",
        ));
    }

    let Some(raw_path) = input.get("path").and_then(serde_json::Value::as_str) else {
        return Ok(failure("Field \"path\" wajib diisi."));
    };

    if raw_path.trim().is_empty() {
        return Ok(failure("Field \"path\" wajib diisi."));
    }

    if raw_path.chars().count() > MAX_PATH_LENGTH {
        return Ok(failure("Path terlalu panjang."));
    }

    let Some(relative) = normalize_input(raw_path) else {
        return Ok(failure("Path harus berada di dalam workspace."));
    };

    let target = root.join(relative.replace('/', std::path::MAIN_SEPARATOR_STR));

    let line = input
        .get("line")
        .and_then(serde_json::Value::as_i64)
        .map(|value| value.clamp(1, MAX_LINE));

    let argument = match line {
        Some(line) => format!("{}:{line}", target.to_string_lossy()),
        None => target.to_string_lossy().to_string(),
    };

    #[cfg(windows)]
    let executable = "code.cmd";
    #[cfg(not(windows))]
    let executable = "code";

    let request = ProcessRequest {
        executable: executable.to_string(),
        args: vec![
            "--reuse-window".to_string(),
            "--goto".to_string(),
            argument,
        ],
        cwd: root.to_path_buf(),
        env: Vec::new(),
        timeout_ms,
        max_output_bytes: 8 * 1024,
        stream: None,
    };

    let result = match run_process(request).await {
        Ok(result) => result,
        Err(error) => {
            return Ok(failure(format!(
                "Gagal membuka {relative} di VS Code: {}",
                error.kind().to_string().to_ascii_uppercase()
            )))
        }
    };

    if result.code != Some(0) {
        let detail = truncate(
            if result.stderr.trim().is_empty() {
                result.stdout.trim()
            } else {
                result.stderr.trim()
            },
            300,
        );

        return Ok(failure(if detail.is_empty() {
            format!("Gagal membuka {relative} di VS Code.")
        } else {
            format!("Gagal membuka {relative} di VS Code: {detail}")
        }));
    }

    Ok(ToolOutcome {
        output: match line {
            Some(line) => format!("Dibuka di VS Code: {relative}:{line}"),
            None => format!("Dibuka di VS Code: {relative}"),
        },
        is_error: false,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalisasi_menolak_keluar_workspace() {
        assert_eq!(normalize_input("src/main.rs").as_deref(), Some("src/main.rs"));
        assert_eq!(normalize_input(".\\src\\a.rs").as_deref(), Some("src/a.rs"));
        assert_eq!(normalize_input("../luar.txt"), None);
        assert_eq!(normalize_input("a/../../b"), None);
        assert_eq!(normalize_input("./"), None);
    }

    #[test]
    fn path_absolut_gaya_windows_ditolak_di_semua_host() {
        assert_eq!(normalize_input("C:\\Windows\\win.ini"), None);
        assert_eq!(normalize_input("c:/Windows/win.ini"), None);
        assert_eq!(normalize_input("/etc/passwd"), None);
    }
}
