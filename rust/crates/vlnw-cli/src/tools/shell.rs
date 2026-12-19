// © 2026 Velanawa · Dibuat oleh Xavier · MIT License · VLNW-XVR-20261214

//! Tool `run_shell`.
//!
//! Paritas dengan `src/tools/shell.ts`: executable dan args terpisah kecuali
//! `shell: true` diminta eksplisit, `cwd` selalu di dalam workspace,
//! environment dibatasi allowlist, dan output dibatasi sebelum masuk ke model.
//!
//! `ponytail:` pembatalan tidak diteruskan ke proses lewat sinyal; coordinator
//! menjatuhkan future dan `kill_on_drop` mematikan child. Bila nanti butuh
//! pesan "Command dibatalkan" yang rapi, tambahkan token pembatalan ke
//! `ToolContext` dan teruskan ke runner.

use std::path::Path;

use serde_json::{json, Value};

use crate::agent::tools::{ToolDefinition, ToolOutcome};
use crate::agent::types::ToolPermission;
use crate::provider::redact::truncate;
use crate::tools::input;
use crate::tools::process::{allowlisted_env, run_process, ProcessRequest};
use crate::tools::workspace::{PathKind, PathMode, Workspace};
use crate::tools::ToolError;

#[derive(Debug, Clone, Copy)]
pub struct ShellLimits {
    pub max_output_bytes: usize,
    pub default_timeout_ms: u64,
    pub max_timeout_ms: u64,
    pub max_command_length: usize,
    pub max_args: usize,
    pub max_arg_length: usize,
}

impl Default for ShellLimits {
    fn default() -> Self {
        Self {
            max_output_bytes: 256 * 1024,
            default_timeout_ms: 30_000,
            max_timeout_ms: 600_000,
            max_command_length: 4_096,
            max_args: 64,
            max_arg_length: 8_192,
        }
    }
}

/// Allowlist environment versi Node (tanpa `GIT_TERMINAL_PROMPT`, milik tool git).
const ENV_ALLOWLIST: [&str; 23] = [
    "PATH",
    "PATHEXT",
    "SystemRoot",
    "SYSTEMROOT",
    "SYSTEMDRIVE",
    "WINDIR",
    "COMSPEC",
    "TEMP",
    "TMP",
    "TMPDIR",
    "HOME",
    "USERPROFILE",
    "LANG",
    "LC_ALL",
    "LC_CTYPE",
    "TZ",
    "TERM",
    "SHELL",
    "PWD",
    "NUMBER_OF_PROCESSORS",
    "PROCESSOR_ARCHITECTURE",
    "OS",
    "SSH_AUTH_SOCK",
];

fn short(value: &str) -> String {
    let length = value.chars().count();
    if length <= 160 {
        return value.to_string();
    }

    let cut: String = value.chars().take(157).collect();
    format!("{cut}...")
}

/// Environment yang diizinkan, diambil dari proses saat ini.
pub fn shell_environment() -> Vec<(String, String)> {
    allowlisted_env()
        .into_iter()
        .filter(|(name, _)| ENV_ALLOWLIST.contains(&name.as_str()))
        .collect()
}

/// Command + args untuk header; argumen dengan spasi dikutip seperti JSON.
fn format_command(command: &str, args: &[String]) -> String {
    let mut parts = vec![command.to_string()];
    for arg in args {
        if arg.chars().any(char::is_whitespace) {
            parts.push(serde_json::to_string(arg).unwrap_or_else(|_| arg.clone()));
        } else {
            parts.push(arg.clone());
        }
    }

    parts.join(" ")
}

fn section(title: &str, text: &str, truncated: bool) -> Vec<String> {
    if text.is_empty() {
        return vec![format!("--- {title} (kosong) ---")];
    }

    let cleaned = text.replace("\r\n", "\n");
    let mut lines = vec![format!("--- {title} ---")];
    lines.extend(cleaned.split('\n').map(str::to_string));

    if cleaned.ends_with('\n') {
        lines.pop();
    }

    if truncated {
        lines.push(format!("# {title} terpotong pada batas output tool"));
    }

    lines
}

fn failure(message: impl Into<String>) -> ToolOutcome {
    ToolOutcome {
        output: message.into(),
        is_error: true,
    }
}

fn success(output: String) -> ToolOutcome {
    ToolOutcome {
        output,
        is_error: false,
    }
}

pub fn create_shell_tools(
    workspace_root: &Path,
    limits: ShellLimits,
    environment: Vec<(String, String)>,
) -> Result<Vec<ToolDefinition>, ToolError> {
    let workspace = Workspace::open(workspace_root)?;

    let tool = ToolDefinition::new(
        "run_shell",
        "Menjalankan command di dalam workspace. Default: executable + args terpisah tanpa shell. shell:true menjalankan string lewat shell (lebih berisiko). Memerlukan approval sesuai policy.",
        json!({
            "type": "object",
            "properties": {
                "command": { "type": "string", "minLength": 1, "maxLength": limits.max_command_length },
                "args": {
                    "type": "array",
                    "maxItems": limits.max_args,
                    "items": { "type": "string", "maxLength": limits.max_arg_length },
                },
                "shell": { "type": "boolean" },
                "cwd": { "type": "string", "maxLength": 4096 },
                "timeoutMs": { "type": "integer", "minimum": 100, "maximum": limits.max_timeout_ms },
            },
            "required": ["command"],
            "additionalProperties": false,
        }),
        ToolPermission::Shell,
        move |input, context| {
            let workspace = workspace.clone();
            let environment = environment.clone();
            Box::pin(async move {
                run_shell(&workspace, &limits, &environment, &input, &context).await
            })
        },
    )
    .with_timeout(limits.max_timeout_ms);

    Ok(vec![tool])
}

async fn run_shell(
    workspace: &Workspace,
    limits: &ShellLimits,
    environment: &[(String, String)],
    input: &Value,
    context: &crate::agent::tools::ToolContext,
) -> Result<ToolOutcome, String> {
    let command = input::string(input, "command").map_err(|error| error.message)?;
    let args = input::string_array(input, "args").map_err(|error| error.message)?;
    let shell = input::optional_bool(input, "shell")
        .map_err(|error| error.message)?
        .unwrap_or(false);
    let cwd_input = input::optional_string(input, "cwd")
        .map_err(|error| error.message)?
        .unwrap_or_else(|| ".".to_string());
    let timeout_ms = input::optional_integer(input, "timeoutMs", 100, limits.max_timeout_ms as i64)
        .map_err(|error| error.message)?
        .unwrap_or(limits.default_timeout_ms.min(limits.max_timeout_ms) as i64)
        as u64;

    if command.trim().is_empty() {
        return Ok(failure("Command tidak boleh kosong."));
    }

    if command.chars().count() > limits.max_command_length {
        return Ok(failure(format!(
            "Command melebihi {} karakter.",
            limits.max_command_length
        )));
    }

    if args.len() > limits.max_args {
        return Ok(failure(format!(
            "Jumlah args melebihi {}.",
            limits.max_args
        )));
    }

    if command.contains(['\0', '\r', '\n']) {
        return Ok(failure("Command mengandung karakter kontrol."));
    }

    for arg in &args {
        if arg.contains('\0') {
            return Ok(failure("Argumen mengandung NUL."));
        }

        if arg.chars().count() > limits.max_arg_length {
            return Ok(failure(format!(
                "Argumen melebihi {} karakter.",
                limits.max_arg_length
            )));
        }
    }

    if shell && !args.is_empty() {
        return Ok(failure(
            "Mode shell memakai command sebagai string utuh; args tidak diizinkan.",
        ));
    }

    let cwd_target = match workspace.resolve(PathMode::List, &cwd_input) {
        Ok(target) => target,
        Err(error) => return Ok(failure(error.message)),
    };

    if cwd_target.kind != PathKind::Directory {
        return Ok(failure(format!(
            "cwd \"{}\" bukan direktori.",
            short(&cwd_target.relative)
        )));
    }

    let (executable, spawn_args) = if shell {
        #[cfg(windows)]
        {
            let comspec = environment
                .iter()
                .find(|(name, _)| name == "COMSPEC")
                .map(|(_, value)| value.clone())
                .unwrap_or_else(|| "cmd.exe".to_string());

            (
                comspec,
                vec![
                    "/d".to_string(),
                    "/s".to_string(),
                    "/c".to_string(),
                    command.clone(),
                ],
            )
        }

        #[cfg(not(windows))]
        {
            (
                "/bin/sh".to_string(),
                vec!["-c".to_string(), command.clone()],
            )
        }
    } else {
        if Path::new(&command).is_absolute() {
            return Ok(failure(
                "Command absolut tidak diizinkan; gunakan nama executable dari PATH.",
            ));
        }

        if command.contains('/') || command.contains('\\') {
            let resolved = cwd_target.absolute.join(&command);
            if workspace
                .resolve(PathMode::List, &workspace.to_relative(&resolved))
                .is_err()
            {
                return Ok(failure("Command mengarah keluar workspace."));
            }
        }

        (command.clone(), args.clone())
    };

    let request = ProcessRequest {
        executable: executable.clone(),
        args: spawn_args.clone(),
        cwd: cwd_target.absolute.clone(),
        env: environment.to_vec(),
        timeout_ms,
        max_output_bytes: limits.max_output_bytes,
        stream: context.output_sink.clone(),
    };

    let result = match run_process(request).await {
        Ok(result) => result,
        Err(error) => {
            if error.kind() == std::io::ErrorKind::NotFound {
                return Ok(failure(
                    "Executable tidak ditemukan (ENOENT). Di Windows, command .cmd/.bat (misalnya npm) memerlukan shell: true.",
                ));
            }

            let sanitized = error.to_string().replace(
                &workspace.root().to_string_lossy().to_string(),
                "<workspace>",
            );

            return Ok(failure(truncate(
                &format!("Command gagal dijalankan: {sanitized}"),
                300,
            )));
        }
    };

    let header = vec![
        format!("# run_shell {}", format_command(&command, &args)),
        format!(
            "# cwd: {} · mode: {} · exit: {} · {} ms",
            cwd_target.relative,
            if shell { "shell" } else { "exec" },
            result.exit_label(),
            result.duration_ms
        ),
    ];

    let mut body = header.clone();
    body.extend(section("stdout", &result.stdout, result.stdout_truncated));
    body.extend(section("stderr", &result.stderr, result.stderr_truncated));

    if result.timed_out {
        return Ok(failure(format!(
            "Command melebihi batas waktu {timeout_ms} ms dan dihentikan.\n{}",
            body.join("\n")
        )));
    }

    Ok(success(body.join("\n")))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicU64, Ordering};

    fn unique() -> String {
        static COUNTER: AtomicU64 = AtomicU64::new(0);
        format!(
            "{}-{}",
            std::process::id(),
            COUNTER.fetch_add(1, Ordering::Relaxed)
        )
    }

    fn setup(label: &str) -> (Workspace, PathBuf) {
        let dir = std::env::temp_dir().join(format!("vlnw-shell-{label}-{}", unique()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        (Workspace::open(&dir).unwrap(), dir)
    }

    /// Pembungkus test: konteks default tanpa sink streaming.
    async fn run(
        workspace: &Workspace,
        limits: &ShellLimits,
        input: &serde_json::Value,
    ) -> Result<ToolOutcome, String> {
        let context = crate::agent::tools::ToolContext {
            workspace: workspace.root().to_path_buf(),
            tool_output_bytes: 32 * 1024,
            output_sink: None,
        };
        run_shell(workspace, limits, &shell_environment(), input, &context).await
    }

    fn output(result: Result<ToolOutcome, String>) -> String {
        let outcome = result.unwrap_or_else(|message| ToolOutcome {
            output: message,
            is_error: true,
        });
        assert!(!outcome.is_error, "harus sukses: {}", outcome.output);
        outcome.output
    }

    fn error_of(result: Result<ToolOutcome, String>) -> String {
        let outcome = result.unwrap_or_else(|message| ToolOutcome {
            output: message,
            is_error: true,
        });
        assert!(outcome.is_error, "harus gagal: {}", outcome.output);
        outcome.output
    }

    #[tokio::test]
    async fn menjalankan_command_tanpa_shell() {
        let (workspace, dir) = setup("exec");
        std::fs::write(dir.join("a.txt"), "isi").unwrap();
        let limits = ShellLimits::default();

        #[cfg(windows)]
        let input = json!({"command": "cmd", "args": ["/d", "/s", "/c", "echo halo"]});

        #[cfg(not(windows))]
        let input = json!({"command": "echo", "args": ["halo"]});

        let text = output(run(&workspace, &limits, &input).await);

        assert!(text.starts_with("# run_shell "), "{text}");
        assert!(text.contains("· mode: exec · exit: 0 ·"), "{text}");
        assert!(text.contains("--- stdout ---"), "{text}");
        assert!(text.contains("halo"), "{text}");
    }

    #[tokio::test]
    async fn menolak_command_kosong_dan_kontrol() {
        let (workspace, _dir) = setup("validate");
        let limits = ShellLimits::default();

        let empty = error_of(run(&workspace, &limits, &json!({"command": "  "})).await);
        assert_eq!(empty, "Command tidak boleh kosong.");

        let control =
            error_of(run(&workspace, &limits, &json!({"command": "echo\nrm -rf /"})).await);
        assert_eq!(control, "Command mengandung karakter kontrol.");
    }

    #[tokio::test]
    async fn menolak_shell_dengan_args() {
        let (workspace, _dir) = setup("shellargs");
        let limits = ShellLimits::default();

        let message = error_of(
            run(
                &workspace,
                &limits,
                &json!({"command": "echo", "args": ["a"], "shell": true}),
            )
            .await,
        );

        assert!(message.contains("args tidak diizinkan"), "{message}");
    }

    #[tokio::test]
    async fn menolak_command_absolut() {
        let (workspace, _dir) = setup("absolute");
        let limits = ShellLimits::default();

        #[cfg(windows)]
        let command = "C:\\Windows\\System32\\cmd.exe";

        #[cfg(not(windows))]
        let command = "/bin/echo";

        let message = error_of(run(&workspace, &limits, &json!({"command": command})).await);

        assert!(
            message.contains("Command absolut tidak diizinkan"),
            "{message}"
        );
    }

    #[tokio::test]
    async fn executable_hilang_memberi_pesan_enoent() {
        let (workspace, _dir) = setup("enoent");
        let limits = ShellLimits::default();

        let message = error_of(
            run(
                &workspace,
                &limits,
                &json!({"command": "velanawa-perintah-tidak-ada"}),
            )
            .await,
        );

        assert!(message.contains("ENOENT"), "{message}");
    }

    #[tokio::test]
    async fn timeout_dilaporkan_dengan_output() {
        let (workspace, _dir) = setup("timeout");
        let limits = ShellLimits::default();

        #[cfg(windows)]
        let input = json!({
            "command": "cmd",
            "args": ["/d", "/s", "/c", "ping -n 30 127.0.0.1"],
            "timeoutMs": 100,
        });

        #[cfg(not(windows))]
        let input = json!({ "command": "sleep", "args": ["30"], "timeoutMs": 100 });

        let message = error_of(run(&workspace, &limits, &input).await);

        assert!(
            message.contains("melebihi batas waktu 100 ms dan dihentikan"),
            "{message}"
        );
        assert!(message.contains("--- stdout"), "{message}");
    }

    #[tokio::test]
    async fn cwd_di_luar_workspace_ditolak() {
        let (workspace, _dir) = setup("cwd");
        let limits = ShellLimits::default();

        let message = error_of(
            run(
                &workspace,
                &limits,
                &json!({"command": "echo", "args": ["x"], "cwd": "../"}),
            )
            .await,
        );

        assert!(message.contains("traversal"), "{message}");
    }

    #[test]
    fn section_menghapus_newline_akhir() {
        assert_eq!(
            section("stdout", "", false),
            vec!["--- stdout (kosong) ---"]
        );
        assert_eq!(
            section("stdout", "a\r\nb\n", false),
            vec!["--- stdout ---", "a", "b"]
        );
        assert_eq!(
            section("stderr", "x", true),
            vec![
                "--- stderr ---",
                "x",
                "# stderr terpotong pada batas output tool"
            ]
        );
    }
}
