// © 2026 Velanawa · Dibuat oleh Xavier · MIT License · VLNW-XVR-20261214

//! Runner proses bersama untuk `run_shell` dan tool git.
//!
//! Paritas dengan `src/tools/process-runner.ts`: executable + args terpisah
//! (tanpa shell), environment allowlist, timeout yang mematikan seluruh process
//! tree, dan output dibatasi sebelum masuk ke model.

use std::path::PathBuf;
use std::process::Stdio;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use tokio::io::{AsyncRead, AsyncReadExt};

/// Dipanggil untuk setiap potongan stdout/stderr yang dibaca.
pub type OutputSink = std::sync::Arc<dyn Fn(&str) + Send + Sync>;

#[derive(Clone)]
pub struct ProcessRequest {
    pub executable: String,
    pub args: Vec<String>,
    pub cwd: PathBuf,
    /// Environment yang sudah difilter; bukan environment proses penuh.
    pub env: Vec<(String, String)>,
    pub timeout_ms: u64,
    pub max_output_bytes: usize,
    /// Bila terisi, potongan output ikut ditampilkan saat proses berjalan.
    pub stream: Option<OutputSink>,
}

#[derive(Debug, Clone)]
pub struct ProcessResult {
    pub code: Option<i32>,
    pub timed_out: bool,
    pub stdout: String,
    pub stderr: String,
    pub stdout_truncated: bool,
    pub stderr_truncated: bool,
    pub duration_ms: u128,
}

impl std::fmt::Debug for ProcessRequest {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("ProcessRequest")
            .field("executable", &self.executable)
            .field("args", &self.args)
            .field("cwd", &self.cwd)
            .field("timeout_ms", &self.timeout_ms)
            .field("max_output_bytes", &self.max_output_bytes)
            .finish_non_exhaustive()
    }
}

impl ProcessResult {
    pub fn truncated(&self) -> bool {
        self.stdout_truncated || self.stderr_truncated
    }

    /// Ringkasan exit untuk header tool.
    pub fn exit_label(&self) -> String {
        match self.code {
            Some(code) => code.to_string(),
            None => "signal".to_string(),
        }
    }
}

/// Environment default: hanya variabel yang dibutuhkan proses untuk berjalan.
pub const ENV_ALLOWLIST: [&str; 24] = [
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
    "GIT_TERMINAL_PROMPT",
];

/// Mengambil allowlist dari environment saat ini.
pub fn allowlisted_env() -> Vec<(String, String)> {
    ENV_ALLOWLIST
        .iter()
        .filter_map(|name| {
            std::env::var(name)
                .ok()
                .map(|value| ((*name).to_string(), value))
        })
        .collect()
}

/// Menjalankan proses; error hanya bila proses tidak bisa di-spawn.
pub async fn run_process(request: ProcessRequest) -> std::io::Result<ProcessResult> {
    let started = Instant::now();

    let mut command = tokio::process::Command::new(&request.executable);
    command
        .args(&request.args)
        .current_dir(&request.cwd)
        .env_clear()
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);

    for (name, value) in &request.env {
        command.env(name, value);
    }

    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        // CREATE_NO_WINDOW: jangan memunculkan jendela console saat dijalankan dari TUI.
        command.as_std_mut().creation_flags(0x0800_0000);
    }

    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        // Group sendiri supaya kill_tree bisa mematikan cucu proses sekaligus.
        command.as_std_mut().process_group(0);
    }

    let mut child = command.spawn()?;
    let pid = child.id();

    let budget = Arc::new(AtomicUsize::new(request.max_output_bytes));
    let stdout_pipe = child.stdout.take();
    let stderr_pipe = child.stderr.take();

    let stream = request.stream.clone();
    let read_stdout = tokio::spawn(read_capped(stdout_pipe, budget.clone(), stream.clone()));
    let read_stderr = tokio::spawn(read_capped(stderr_pipe, budget, stream));

    let wait = tokio::time::timeout(Duration::from_millis(request.timeout_ms), child.wait()).await;

    let timed_out = wait.is_err();

    if timed_out {
        kill_tree(&mut child, pid).await;
    }

    // Paritas Node (CLOSE_GRACE_MS): proses bisa sudah berhenti sementara pipe
    // masih dipegang proses lain; jangan menunggu EOF selamanya.
    let (stdout, stdout_truncated) = tokio::time::timeout(CLOSE_GRACE, read_stdout)
        .await
        .ok()
        .and_then(Result::ok)
        .unwrap_or_default();
    let (stderr, stderr_truncated) = tokio::time::timeout(CLOSE_GRACE, read_stderr)
        .await
        .ok()
        .and_then(Result::ok)
        .unwrap_or_default();

    let code = if timed_out {
        None
    } else {
        match wait {
            Ok(Ok(status)) => status.code(),
            _ => None,
        }
    };

    Ok(ProcessResult {
        code,
        timed_out,
        stdout,
        stderr,
        stdout_truncated,
        stderr_truncated,
        duration_ms: started.elapsed().as_millis(),
    })
}

/// Jeda setelah proses berhenti bila pipe belum EOF (paritas CLOSE_GRACE_MS).
const CLOSE_GRACE: Duration = Duration::from_millis(100);

/// Membaca pipe sampai EOF, menyimpan paling banyak sisa budget.
async fn read_capped<R>(
    pipe: Option<R>,
    budget: Arc<AtomicUsize>,
    stream: Option<OutputSink>,
) -> (String, bool)
where
    R: AsyncRead + Unpin + Send + 'static,
{
    let Some(mut pipe) = pipe else {
        return (String::new(), false);
    };

    let mut stored: Vec<u8> = Vec::new();
    let mut chunk = [0u8; 8 * 1024];
    let mut truncated = false;

    loop {
        let read = match pipe.read(&mut chunk).await {
            Ok(0) | Err(_) => break,
            Ok(read) => read,
        };

        let remaining = budget.load(Ordering::Relaxed);
        if remaining == 0 {
            truncated = true;
            continue;
        }

        let take = read.min(remaining);
        if let Some(sink) = &stream {
            sink(&decode_utf8(&chunk[..take], false));
        }
        stored.extend_from_slice(&chunk[..take]);

        if take < read {
            budget.store(0, Ordering::Relaxed);
            truncated = true;
        } else {
            budget.fetch_sub(take, Ordering::Relaxed);
        }
    }

    (decode_utf8(&stored, truncated), truncated)
}

/// Decode UTF-8 tanpa karakter pengganti palsu di ujung potongan.
fn decode_utf8(bytes: &[u8], truncated: bool) -> String {
    match std::str::from_utf8(bytes) {
        Ok(text) => text.to_string(),
        Err(error) => {
            if truncated && error.error_len().is_none() {
                String::from_utf8_lossy(&bytes[..error.valid_up_to()]).into_owned()
            } else {
                String::from_utf8_lossy(bytes).into_owned()
            }
        }
    }
}

/// Mematikan seluruh process tree, bukan hanya proses langsung.
async fn kill_tree(child: &mut tokio::process::Child, pid: Option<u32>) {
    #[cfg(windows)]
    if let Some(pid) = pid {
        let mut killer = std::process::Command::new("taskkill");
        killer.args(["/pid", &pid.to_string(), "/T", "/F"]);
        let _ = killer
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    }

    #[cfg(unix)]
    if let Some(pid) = pid {
        // Paras `kill` negatif mematikan satu process group (lihat process_group(0)).
        let _ = std::process::Command::new("kill")
            .args(["-9", &format!("-{pid}")])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    }

    let _ = child.kill().await;
    let _ = child.wait().await;
}

#[cfg(test)]
mod tests {
    use super::*;

    fn request(executable: &str, args: &[&str]) -> ProcessRequest {
        ProcessRequest {
            executable: executable.to_string(),
            args: args.iter().map(|arg| (*arg).to_string()).collect(),
            cwd: std::env::temp_dir(),
            env: allowlisted_env(),
            timeout_ms: 10_000,
            max_output_bytes: 64 * 1024,
            stream: None,
        }
    }

    /// Perintah echo portabel untuk test.
    fn echo(text: &str) -> ProcessRequest {
        #[cfg(windows)]
        return request("cmd", &["/d", "/s", "/c", &format!("echo {text}")]);

        #[cfg(not(windows))]
        return request("sh", &["-c", &format!("echo {text}")]);
    }

    /// Perintah tidur portabel untuk test timeout.
    fn sleep(seconds: u32) -> ProcessRequest {
        #[cfg(windows)]
        return request(
            "cmd",
            &["/d", "/s", "/c", &format!("ping -n {seconds} 127.0.0.1")],
        );

        #[cfg(not(windows))]
        return request("sh", &["-c", &format!("sleep {seconds}")]);
    }

    #[tokio::test]
    async fn output_dan_exit_code_ditangkap() {
        let result = run_process(echo("halo")).await.unwrap();
        assert_eq!(result.code, Some(0));
        assert!(result.stdout.contains("halo"), "stdout: {}", result.stdout);
        assert!(!result.timed_out);
    }

    #[tokio::test]
    async fn output_dipotong_sesuai_budget() {
        let mut req = echo("12345678901234567890");
        req.max_output_bytes = 4;

        let result = run_process(req).await.unwrap();
        assert!(result.stdout_truncated);
        assert!(result.stdout.len() <= 4, "stdout: {:?}", result.stdout);
    }

    #[tokio::test]
    async fn timeout_mematikan_proses() {
        let mut req = sleep(30);
        req.timeout_ms = 200;

        let result = run_process(req).await.unwrap();
        assert!(result.timed_out);
        assert!(result.duration_ms < 10_000);
    }

    #[test]
    fn utf8_setengah_karakter_tidak_menghasilkan_pengganti() {
        // "é" = C3 A9; potong tepat di tengah.
        assert_eq!(decode_utf8(&[b'a', 0xC3], true), "a");
        // Byte rusak di tengah tetap dilaporkan apa adanya.
        assert_eq!(decode_utf8(&[b'a', 0xFF, b'b'], false), "a\u{FFFD}b");
    }
}
