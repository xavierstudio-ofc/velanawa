// © 2026 Velanawa · Dibuat oleh Xavier · MIT License · VLNW-XVR-20261214

//! Empat tool git read-only.
//!
//! Paritas dengan `src/tools/git.ts`: tidak ada stage/commit/push. Revisi yang
//! dimulai `-` ditolak agar tidak bisa menyelundupkan option git, path
//! sensitif tidak bisa dibaca lewat git, dan `GIT_TERMINAL_PROMPT=0` mencegah
//! prompt kredensial menggantung.

use std::path::{Path, PathBuf};

use serde_json::{json, Value};

use crate::agent::tools::{ToolDefinition, ToolOutcome};
use crate::agent::types::ToolPermission;
use crate::provider::redact::truncate;
use crate::tools::input;
use crate::tools::process::{allowlisted_env, run_process, ProcessRequest, ProcessResult};
use crate::tools::workspace::{is_sensitive_path, normalize_relative_path, Workspace};
use crate::tools::ToolError;

#[derive(Debug, Clone, Copy)]
pub struct GitLimits {
    pub max_output_bytes: usize,
    pub default_timeout_ms: u64,
    pub max_timeout_ms: u64,
    pub max_log_entries: u64,
    pub max_path_length: usize,
    pub max_revision_length: usize,
}

impl Default for GitLimits {
    fn default() -> Self {
        Self {
            max_output_bytes: 256 * 1024,
            default_timeout_ms: 30_000,
            max_timeout_ms: 120_000,
            max_log_entries: 100,
            max_path_length: 4_096,
            max_revision_length: 512,
        }
    }
}

/// Environment git: allowlist + tanpa prompt + pager mati.
pub fn git_environment() -> Vec<(String, String)> {
    const ALLOWED: [&str; 18] = [
        "PATH",
        "PATHEXT",
        "HOME",
        "USERPROFILE",
        "SystemRoot",
        "SYSTEMROOT",
        "SYSTEMDRIVE",
        "WINDIR",
        "COMSPEC",
        "TEMP",
        "TMP",
        "TMPDIR",
        "LANG",
        "LC_ALL",
        "LC_CTYPE",
        "TZ",
        "SSH_AUTH_SOCK",
        "GIT_TERMINAL_PROMPT",
    ];

    let mut env: Vec<(String, String)> = allowlisted_env()
        .into_iter()
        .filter(|(name, _)| ALLOWED.contains(&name.as_str()))
        .collect();

    env.retain(|(name, _)| name != "GIT_TERMINAL_PROMPT");
    env.push(("GIT_TERMINAL_PROMPT".to_string(), "0".to_string()));
    env.push(("GIT_PAGER".to_string(), "cat".to_string()));
    env
}

/// Revisi/branch: tidak boleh terlihat seperti option git.
fn revision(
    input: &Value,
    name: &str,
    limits: &GitLimits,
    required: bool,
) -> Result<Option<String>, ToolError> {
    let value = if required {
        Some(input::string(input, name)?)
    } else {
        input::optional_string(input, name)?
    };

    let Some(value) = value else {
        return Ok(None);
    };

    if value.starts_with('-') {
        return Err(ToolError::new(
            "ERR_GIT_OPTION_INJECTION",
            format!("Field \"{name}\" tidak boleh dimulai dengan \"-\"."),
        ));
    }

    if value.chars().count() > limits.max_revision_length {
        return Err(ToolError::new(
            "ERR_TOOL_INPUT_INVALID",
            format!(
                "Field \"{name}\" melebihi {} karakter.",
                limits.max_revision_length
            ),
        ));
    }

    if value
        .chars()
        .any(|character| (character as u32) < 0x20 || character == '\u{7f}')
    {
        return Err(ToolError::new(
            "ERR_TOOL_INPUT_INVALID",
            format!("Field \"{name}\" mengandung karakter kontrol."),
        ));
    }

    Ok(Some(value))
}

/// Path opsional; path sensitif tidak boleh dibaca lewat git.
fn optional_git_path(input: &Value, limits: &GitLimits) -> Result<Option<String>, ToolError> {
    let Some(value) = input::optional_string(input, "path")? else {
        return Ok(None);
    };

    if value.chars().count() > limits.max_path_length {
        return Err(ToolError::new(
            "ERR_PATH_TOO_LONG",
            format!("Path melebihi {} karakter.", limits.max_path_length),
        ));
    }

    let normalized = normalize_relative_path(&value)?;

    if normalized == "." {
        return Err(ToolError::new(
            "ERR_PATH_INVALID",
            "Path \".\" tidak perlu; hilangkan field path untuk seluruh repository.",
        ));
    }

    if is_sensitive_path(&normalized) {
        return Err(ToolError::new(
            "ERR_PATH_SENSITIVE",
            format!("Path \"{normalized}\" adalah file sensitif dan ditolak."),
        ));
    }

    Ok(Some(normalized))
}

fn timeout(input: &Value, limits: &GitLimits) -> Result<u64, ToolError> {
    Ok(
        input::optional_integer(input, "timeoutMs", 100, limits.max_timeout_ms as i64)?
            .unwrap_or(limits.default_timeout_ms as i64) as u64,
    )
}

/// Ringkasan hasil git: header + stdout/stderr.
fn present(result: &ProcessResult, summary: &str) -> String {
    let mut lines = vec![format!(
        "# {summary} · exit: {} · {} ms",
        result.exit_label(),
        result.duration_ms
    )];

    if result.truncated() {
        lines.push("# output terpotong pada batas tool".to_string());
    }

    if !result.stdout.is_empty() {
        lines.push("--- stdout ---".to_string());
        lines.push(
            result
                .stdout
                .replace("\r\n", "\n")
                .trim_end_matches('\n')
                .to_string(),
        );
    }

    if !result.stderr.is_empty() {
        lines.push("--- stderr ---".to_string());
        lines.push(
            result
                .stderr
                .replace("\r\n", "\n")
                .trim_end_matches('\n')
                .to_string(),
        );
    }

    if result.stdout.is_empty() && result.stderr.is_empty() {
        lines.push("(tidak ada output)".to_string());
    }

    lines.join("\n")
}

fn failure(message: impl Into<String>) -> ToolOutcome {
    ToolOutcome {
        output: message.into(),
        is_error: true,
    }
}

fn failure_output(error: &ToolError, label: &str) -> ToolOutcome {
    ToolOutcome {
        output: truncate(&format!("{label} gagal: {}", error.message), 400),
        is_error: true,
    }
}

async fn exec(
    root: &Path,
    environment: &[(String, String)],
    limits: &GitLimits,
    args: Vec<String>,
    timeout_ms: u64,
) -> Result<ProcessResult, ToolError> {
    let request = ProcessRequest {
        executable: "git".to_string(),
        args,
        cwd: root.to_path_buf(),
        env: environment.to_vec(),
        timeout_ms,
        max_output_bytes: limits.max_output_bytes,
        stream: None,
    };

    let result = run_process(request).await.map_err(|error| {
        if error.kind() == std::io::ErrorKind::NotFound {
            ToolError::new("ERR_GIT_MISSING", "Executable git tidak tersedia di PATH.")
        } else {
            ToolError::new(
                "ERR_GIT_FAILED",
                format!(
                    "Operasi git gagal dijalankan ({}).",
                    error.kind().to_string().to_ascii_uppercase()
                ),
            )
        }
    })?;

    if result.timed_out {
        return Err(ToolError::new(
            "ERR_GIT_TIMEOUT",
            format!("Operasi git melebihi batas waktu {timeout_ms} ms dan dihentikan."),
        ));
    }

    Ok(result)
}

fn schema(properties: Value, required: Vec<&str>, limits: &GitLimits) -> Value {
    let mut object = properties;
    if let Some(map) = object.as_object_mut() {
        map.insert(
            "timeoutMs".to_string(),
            json!({ "type": "integer", "minimum": 100, "maximum": limits.max_timeout_ms }),
        );
    }

    json!({
        "type": "object",
        "properties": object,
        "required": required,
        "additionalProperties": false,
    })
}

pub fn create_git_tools(
    workspace_root: &Path,
    limits: GitLimits,
    environment: Vec<(String, String)>,
) -> Result<Vec<ToolDefinition>, ToolError> {
    let workspace = Workspace::open(workspace_root)?;
    let root: PathBuf = workspace.root().to_path_buf();

    let mut tools = Vec::new();

    tools.push(
        ToolDefinition::new(
            "git_status",
            "Menampilkan status working tree git (file berubah/staged/untracked). Read-only, permission git-read.",
            schema(json!({ "untracked": { "type": "boolean" } }), vec![], &limits),
            ToolPermission::GitRead,
            {
                let root = root.clone();
                let environment = environment.clone();
                move |input, _context| {
                    let root = root.clone();
                    let environment = environment.clone();
                    Box::pin(async move {
                        let untracked = input::optional_bool(&input, "untracked")
                            .map_err(|error| error.message)?
                            .unwrap_or(true);
                        let timeout_ms = timeout(&input, &limits).map_err(|e| e.message)?;

                        let mut args = vec![
                            "status".to_string(),
                            "--short".to_string(),
                            "--branch".to_string(),
                        ];
                        if !untracked {
                            args.push("--untracked-files=no".to_string());
                        }

                        let result = match exec(&root, &environment, &limits, args, timeout_ms).await {
                            Ok(result) => result,
                            Err(error) => return Ok(failure_output(&error, "git status")),
                        };

                        Ok(ToolOutcome {
                            output: present(&result, "git status"),
                            is_error: result.code != Some(0),
                        })
                    })
                }
            },
        )
        .with_timeout(limits.default_timeout_ms),
    );

    tools.push(
        ToolDefinition::new(
            "git_diff",
            "Menampilkan diff working tree, staged (staged:true), atau antar revisi (base/target). Read-only.",
            schema(
                json!({
                    "path": { "type": "string", "minLength": 1, "maxLength": limits.max_path_length },
                    "staged": { "type": "boolean" },
                    "base": { "type": "string", "minLength": 1, "maxLength": limits.max_revision_length },
                    "target": { "type": "string", "minLength": 1, "maxLength": limits.max_revision_length },
                }),
                vec![],
                &limits,
            ),
            ToolPermission::GitRead,
            {
                let root = root.clone();
                let environment = environment.clone();
                move |input, _context| {
                    let root = root.clone();
                    let environment = environment.clone();
                    Box::pin(async move {
                        let build = || -> Result<(Vec<String>, String), ToolError> {
                            let staged = input::optional_bool(&input, "staged")?.unwrap_or(false);
                            let base = revision(&input, "base", &limits, false)?;
                            let target = revision(&input, "target", &limits, false)?;
                            let path = optional_git_path(&input, &limits)?;
                            let _timeout = timeout(&input, &limits)?;

                            if target.is_some() && base.is_none() {
                                return Err(ToolError::new(
                                    "ERR_TOOL_INPUT_INVALID",
                                    "Field \"target\" memerlukan \"base\".",
                                ));
                            }

                            if staged && (base.is_some() || target.is_some()) {
                                return Err(ToolError::new(
                                    "ERR_TOOL_INPUT_INVALID",
                                    "Field \"staged\" tidak dapat digabung dengan \"base\"/\"target\"; pilih salah satu.",
                                ));
                            }

                            let mut args = vec!["diff".to_string(), "--no-color".to_string()];
                            match &base {
                                Some(base) => {
                                    args.push(base.clone());
                                    if let Some(target) = &target {
                                        args.push(target.clone());
                                    }
                                }
                                None => {
                                    if staged {
                                        args.push("--cached".to_string());
                                    }
                                }
                            }

                            if let Some(path) = &path {
                                args.push("--".to_string());
                                args.push(path.clone());
                            }

                            let summary = match &base {
                                None => "git diff".to_string(),
                                Some(base) => match &target {
                                    None => format!("git diff {base}"),
                                    Some(target) => format!("git diff {base}..{target}"),
                                },
                            };

                            Ok((args, summary))
                        };

                        let (args, summary) = match build() {
                            Ok(value) => value,
                            Err(error) => return Ok(failure_output(&error, "git diff")),
                        };

                        let timeout_ms = match timeout(&input, &limits) {
                            Ok(value) => value,
                            Err(error) => return Ok(failure_output(&error, "git diff")),
                        };

                        let result = match exec(&root, &environment, &limits, args, timeout_ms).await {
                            Ok(result) => result,
                            Err(error) => return Ok(failure_output(&error, "git diff")),
                        };

                        Ok(ToolOutcome {
                            output: present(&result, &summary),
                            is_error: result.code != Some(0),
                        })
                    })
                }
            },
        )
        .with_timeout(limits.default_timeout_ms),
    );

    tools.push(
        ToolDefinition::new(
            "git_log",
            "Menampilkan riwayat komit ringkas (oneline). Read-only.",
            schema(
                json!({
                    "n": { "type": "integer", "minimum": 1, "maximum": limits.max_log_entries },
                    "branch": { "type": "string", "minLength": 1, "maxLength": limits.max_revision_length },
                    "path": { "type": "string", "minLength": 1, "maxLength": limits.max_path_length },
                }),
                vec![],
                &limits,
            ),
            ToolPermission::GitRead,
            {
                let root = root.clone();
                let environment = environment.clone();
                move |input, _context| {
                    let root = root.clone();
                    let environment = environment.clone();
                    Box::pin(async move {
                        let build = || -> Result<(String, Vec<String>), ToolError> {
                            let n = input::optional_integer(&input, "n", 1, limits.max_log_entries as i64)?
                                .unwrap_or(10);
                            let branch = revision(&input, "branch", &limits, false)?;
                            let path = optional_git_path(&input, &limits)?;

                            let mut args = vec![
                                "log".to_string(),
                                "--oneline".to_string(),
                                "--no-color".to_string(),
                                "--max-count".to_string(),
                                n.to_string(),
                            ];

                            if let Some(branch) = &branch {
                                args.push(branch.clone());
                            }

                            if let Some(path) = &path {
                                args.push("--".to_string());
                                args.push(path.clone());
                            }

                            Ok((format!("git log -{n}"), args))
                        };

                        let (summary, args) = match build() {
                            Ok(value) => value,
                            Err(error) => return Ok(failure_output(&error, "git log")),
                        };

                        let timeout_ms = match timeout(&input, &limits) {
                            Ok(value) => value,
                            Err(error) => return Ok(failure_output(&error, "git log")),
                        };

                        let result = match exec(&root, &environment, &limits, args, timeout_ms).await {
                            Ok(result) => result,
                            Err(error) => return Ok(failure_output(&error, "git log")),
                        };

                        Ok(ToolOutcome {
                            output: present(&result, &summary),
                            is_error: result.code != Some(0),
                        })
                    })
                }
            },
        )
        .with_timeout(limits.default_timeout_ms),
    );

    tools.push(
        ToolDefinition::new(
            "git_show",
            "Menampilkan detail satu komit/objek git beserta statistik perubahannya. Read-only.",
            schema(
                json!({
                    "revision": { "type": "string", "minLength": 1, "maxLength": limits.max_revision_length },
                    "path": { "type": "string", "minLength": 1, "maxLength": limits.max_path_length },
                }),
                vec!["revision"],
                &limits,
            ),
            ToolPermission::GitRead,
            {
                let root = root.clone();
                let environment = environment.clone();
                move |input, _context| {
                    let root = root.clone();
                    let environment = environment.clone();
                    Box::pin(async move {
                        let build = || -> Result<(String, Vec<String>), ToolError> {
                            let revision = revision(&input, "revision", &limits, true)?
                                .unwrap_or_default();
                            let path = optional_git_path(&input, &limits)?;

                            let mut args = vec![
                                "show".to_string(),
                                "--no-color".to_string(),
                                "--stat".to_string(),
                                revision.clone(),
                            ];

                            if let Some(path) = &path {
                                args.push("--".to_string());
                                args.push(path.clone());
                            }

                            Ok((format!("git show {revision}"), args))
                        };

                        let (summary, args) = match build() {
                            Ok(value) => value,
                            Err(error) => return Ok(failure_output(&error, "git show")),
                        };

                        let timeout_ms = match timeout(&input, &limits) {
                            Ok(value) => value,
                            Err(error) => return Ok(failure_output(&error, "git show")),
                        };

                        let result = match exec(&root, &environment, &limits, args, timeout_ms).await {
                            Ok(result) => result,
                            Err(error) => {
                                if error.code == "ERR_GIT_MISSING" {
                                    return Ok(failure(
                                        "Executable git tidak tersedia di PATH; operasi git tidak dijalankan.",
                                    ));
                                }
                                return Ok(failure_output(&error, "git show"));
                            }
                        };

                        Ok(ToolOutcome {
                            output: present(&result, &summary),
                            is_error: result.code != Some(0),
                        })
                    })
                }
            },
        )
        .with_timeout(limits.default_timeout_ms),
    );

    Ok(tools)
}

#[cfg(test)]
mod tests {
    use super::*;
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
        let dir = std::env::temp_dir().join(format!("vlnw-git-{label}-{}", unique()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        (Workspace::open(&dir).unwrap(), dir)
    }

    fn git(dir: &Path, args: &[&str]) {
        let status = std::process::Command::new("git")
            .args(args)
            .current_dir(dir)
            .env("GIT_AUTHOR_NAME", "Test")
            .env("GIT_AUTHOR_EMAIL", "test@example.com")
            .env("GIT_COMMITTER_NAME", "Test")
            .env("GIT_COMMITTER_EMAIL", "test@example.com")
            .output()
            .expect("git tersedia untuk test");
        assert!(status.status.success(), "git {args:?} gagal");
    }

    fn tool<'a>(tools: &'a [ToolDefinition], name: &str) -> &'a ToolDefinition {
        tools.iter().find(|tool| tool.name == name).unwrap()
    }

    fn outcome(output: ToolOutcome) -> ToolOutcome {
        output
    }

    async fn run(tools: &[ToolDefinition], name: &str, input: Value) -> ToolOutcome {
        let context = crate::agent::tools::ToolContext {
            workspace: std::env::temp_dir(),
            tool_output_bytes: 32 * 1024,
            output_sink: None,
        };
        let future = tool(tools, name).call(input, context);
        outcome(future.await.unwrap())
    }

    #[tokio::test]
    async fn status_menampilkan_branch_dan_file_berubah() {
        let (workspace, dir) = setup("status");
        git(&dir, &["init", "-q", "--initial-branch=main"]);
        git(&dir, &["commit", "-q", "--allow-empty", "-m", "awal"]);
        std::fs::write(dir.join("baru.txt"), "x").unwrap();

        let tools =
            create_git_tools(workspace.root(), GitLimits::default(), git_environment()).unwrap();
        let result = run(&tools, "git_status", json!({})).await;

        assert!(!result.is_error, "{}", result.output);
        assert!(
            result.output.starts_with("# git status · exit: 0"),
            "{}",
            result.output
        );
        assert!(result.output.contains("## main"), "{}", result.output);
        assert!(result.output.contains("baru.txt"), "{}", result.output);
    }

    #[tokio::test]
    async fn log_dan_show_membaca_history() {
        let (workspace, dir) = setup("log");
        git(&dir, &["init", "-q", "--initial-branch=main"]);
        git(
            &dir,
            &["commit", "-q", "--allow-empty", "-m", "komit pertama"],
        );

        let tools =
            create_git_tools(workspace.root(), GitLimits::default(), git_environment()).unwrap();

        let log = run(&tools, "git_log", json!({"n": 5})).await;
        assert!(log.output.contains("komit pertama"), "{}", log.output);
        assert!(
            log.output.contains("# git log -5 · exit: 0"),
            "{}",
            log.output
        );

        let show = run(&tools, "git_show", json!({"revision": "HEAD"})).await;
        assert!(
            show.output.contains("# git show HEAD · exit: 0"),
            "{}",
            show.output
        );
        assert!(show.output.contains("komit pertama"), "{}", show.output);
    }

    #[tokio::test]
    async fn diff_menghormati_staged_dan_revisi() {
        let (workspace, dir) = setup("diff");
        git(&dir, &["init", "-q", "--initial-branch=main"]);
        std::fs::write(dir.join("a.txt"), "satu\n").unwrap();
        git(&dir, &["add", "a.txt"]);
        git(&dir, &["commit", "-q", "-m", "awal"]);

        std::fs::write(dir.join("a.txt"), "dua\n").unwrap();
        git(&dir, &["add", "a.txt"]);

        let tools =
            create_git_tools(workspace.root(), GitLimits::default(), git_environment()).unwrap();

        let staged = run(&tools, "git_diff", json!({"staged": true})).await;
        assert!(!staged.is_error, "{}", staged.output);
        assert!(
            staged.output.contains("--- stdout ---"),
            "{}",
            staged.output
        );
        assert!(staged.output.contains("+dua"), "{}", staged.output);
    }

    #[tokio::test]
    async fn revisi_dengan_dash_ditolak() {
        let (workspace, dir) = setup("inject");
        git(&dir, &["init", "-q", "--initial-branch=main"]);
        let tools =
            create_git_tools(workspace.root(), GitLimits::default(), git_environment()).unwrap();

        let show = run(&tools, "git_show", json!({"revision": "--output=/tmp/x"})).await;
        assert!(show.is_error, "{}", show.output);
        assert!(
            show.output.contains("tidak boleh dimulai"),
            "{}",
            show.output
        );
    }

    #[tokio::test]
    async fn path_sensitif_ditolak() {
        let (workspace, dir) = setup("sensitive");
        git(&dir, &["init", "-q", "--initial-branch=main"]);
        let tools =
            create_git_tools(workspace.root(), GitLimits::default(), git_environment()).unwrap();

        let diff = run(&tools, "git_diff", json!({"path": ".env"})).await;
        assert!(diff.is_error, "{}", diff.output);
        assert!(diff.output.contains("sensitif"), "{}", diff.output);
    }

    #[tokio::test]
    async fn target_tanpa_base_dan_staged_dengan_base_ditolak() {
        let (workspace, dir) = setup("combos");
        git(&dir, &["init", "-q", "--initial-branch=main"]);
        let tools =
            create_git_tools(workspace.root(), GitLimits::default(), git_environment()).unwrap();

        let target_only = run(&tools, "git_diff", json!({"target": "HEAD"})).await;
        assert!(
            target_only.output.contains("memerlukan"),
            "{}",
            target_only.output
        );

        let mixed = run(&tools, "git_diff", json!({"staged": true, "base": "HEAD"})).await;
        assert!(
            mixed.output.contains("tidak dapat digabung"),
            "{}",
            mixed.output
        );
    }

    #[test]
    fn environment_selalu_mematikan_prompt() {
        let env = git_environment();
        assert!(env
            .iter()
            .any(|(name, value)| name == "GIT_TERMINAL_PROMPT" && value == "0"));
        assert!(env
            .iter()
            .any(|(name, value)| name == "GIT_PAGER" && value == "cat"));
    }
}
