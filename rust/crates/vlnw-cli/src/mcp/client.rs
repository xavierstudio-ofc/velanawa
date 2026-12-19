// Â© 2026 Velanawa Â· Dibuat oleh Xavier Â· MIT License Â· VLNW-XVR-20261214

//! Client MCP transport stdio (protokol `2025-06-18`).
//!
//! Paritas dengan `src/mcp/client.ts`: spawn tanpa shell, environment
//! allowlist + referensi `env:`, framing JSON-RPC 2.0 newline-delimited,
//! `initialize` â†’ `notifications/initialized`, `tools/list` (pagination),
//! `tools/call` (timeout + `notifications/cancelled`), `disconnect` graceful.
//!
//! Yang tidak didukung dan tidak diklaim: Streamable HTTP, HTTP+SSE lama,
//! resources/prompts/sampling/roots/elicitation, progress notification,
//! `notifications/tools/list_changed` dinamis, dan OAuth.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicU8, Ordering};
use std::sync::{Arc, Mutex as StdMutex};
use std::time::Duration;

use serde_json::{json, Map, Value};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::process::{ChildStdin, Command};
use tokio::sync::{oneshot, Mutex};

use crate::mcp::protocol::{
    describe_rejected_tool, format_tool_call_result, is_record, parse_discovered_tool,
    parse_initialize_result, parse_tools_list_page, server_supports_tools,
};
use crate::mcp::{
    client_info, McpDiscoveredTool, McpError, McpInitializeResult, McpRejectedTool,
    McpServerConfig, McpToolCallOutcome, McpToolDiscovery, MCP_PROTOCOL_VERSION,
};
use crate::provider::redact::{redact, truncate};
use crate::terminal::sanitize;

const ENV_ALLOWLIST: [&str; 30] = [
    "PATH",
    "PATHEXT",
    "SystemRoot",
    "SYSTEMROOT",
    "SYSTEMDRIVE",
    "SystemDrive",
    "WINDIR",
    "COMSPEC",
    "TEMP",
    "TMP",
    "TMPDIR",
    "HOME",
    "USERPROFILE",
    "USERNAME",
    "APPDATA",
    "LOCALAPPDATA",
    "PROGRAMFILES",
    "PROGRAMDATA",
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
    "SystemDrive",
    "ComSpec",
];

const DEFAULT_MAX_MESSAGE_BYTES: usize = 4 * 1024 * 1024;
const DEFAULT_STDERR_LIMIT_BYTES: usize = 8 * 1024;
const DEFAULT_SHUTDOWN_GRACE_MS: u64 = 400;
const MAX_TOOLS: usize = 128;
const MAX_PAGES: usize = 20;

const STATE_IDLE: u8 = 0;
const STATE_CONNECTING: u8 = 1;
const STATE_READY: u8 = 2;
const STATE_CLOSING: u8 = 3;
const STATE_CLOSED: u8 = 4;

type PendingMap = HashMap<u64, oneshot::Sender<Result<Value, McpError>>>;

/// Environment proses server beserta nilai yang harus di-redaksi.
#[derive(Debug, Clone, Default)]
pub struct BuiltMcpEnv {
    pub env: std::collections::BTreeMap<String, String>,
    pub secrets: Vec<String>,
}

fn valid_env_name(name: &str) -> bool {
    let mut bytes = name.bytes();
    match bytes.next() {
        Some(first) if first.is_ascii_alphabetic() || first == b'_' => {}
        _ => return false,
    }
    bytes.all(|byte| byte.is_ascii_alphanumeric() || byte == b'_')
}

/// Menyusun environment proses server: allowlist + referensi env yang di-resolve.
pub fn build_mcp_server_env(
    source: &HashMap<String, String>,
    refs: &std::collections::BTreeMap<String, String>,
) -> Result<BuiltMcpEnv, McpError> {
    let mut env = std::collections::BTreeMap::new();

    for name in ENV_ALLOWLIST {
        if let Some(value) = source.get(name) {
            if !value.is_empty() {
                env.insert(name.to_string(), value.clone());
            }
        }
    }

    let mut secrets = Vec::new();

    for (key, reference) in refs {
        let Some(source_name) = reference.strip_prefix("env:") else {
            return Err(McpError::new(
                "ERR_MCP_ENV_INVALID",
                format!("Referensi environment untuk \"{key}\" harus berformat env:NAMA_VARIABEL."),
            ));
        };
        if !valid_env_name(source_name) {
            return Err(McpError::new(
                "ERR_MCP_ENV_INVALID",
                format!("Referensi environment untuk \"{key}\" harus berformat env:NAMA_VARIABEL."),
            ));
        }

        let value = source
            .get(source_name)
            .map(|text| text.trim().to_string())
            .unwrap_or_default();
        if value.is_empty() {
            return Err(McpError::new(
                "ERR_MCP_ENV_MISSING",
                format!("Variabel environment {source_name} untuk server MCP belum diset."),
            ));
        }
        if value.contains('\u{0}') {
            return Err(McpError::new(
                "ERR_MCP_ENV_INVALID",
                format!("Nilai environment {source_name} mengandung karakter NUL dan ditolak."),
            ));
        }

        env.insert(key.clone(), value.clone());
        if value.chars().count() >= 4 {
            secrets.push(value);
        }
    }

    Ok(BuiltMcpEnv { env, secrets })
}

/// Membunuh proses beserta anak-anaknya.
fn kill_tree(pid: u32) {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        let _ = std::process::Command::new("taskkill")
            .args(["/pid", &pid.to_string(), "/T", "/F"])
            .creation_flags(CREATE_NO_WINDOW)
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn();
    }

    #[cfg(not(windows))]
    {
        // ponytail: `kill -9 -<pid>` mengandalkan proses group; ganti ke libc::killpg bila perlu tepat.
        let _ = std::process::Command::new("kill")
            .args(["-9", &format!("-{pid}")])
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn();
    }
}

/// State bersama antara client, task pembaca stdout/stderr, dan task penunggu proses.
struct Shared {
    state: AtomicU8,
    exited: AtomicBool,
    next_id: AtomicU64,
    server_id: String,
    max_message_bytes: usize,
    stderr_limit_chars: usize,
    pending: Mutex<PendingMap>,
    stdin: Mutex<Option<ChildStdin>>,
    stderr: StdMutex<String>,
    secrets: StdMutex<Vec<String>>,
    pid: StdMutex<Option<u32>>,
}

impl Shared {
    fn is_inactive(&self) -> bool {
        matches!(self.state.load(Ordering::SeqCst), STATE_CLOSING | STATE_CLOSED)
    }

    fn set_state(&self, state: u8) {
        self.state.store(state, Ordering::SeqCst);
    }

    fn redact(&self, text: &str) -> String {
        let secrets = self
            .secrets
            .lock()
            .map(|guard| guard.clone())
            .unwrap_or_default();
        redact(text, &secrets)
    }

    async fn fail_all(&self, error: McpError) {
        let mut pending = self.pending.lock().await;
        for (_, sender) in pending.drain() {
            let _ = sender.send(Err(error.clone()));
        }
    }

    fn stderr_summary(&self) -> String {
        let raw = self
            .stderr
            .lock()
            .map(|guard| guard.clone())
            .unwrap_or_default();
        let collapsed = sanitize(&raw)
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ");
        truncate(&self.redact(&collapsed), 300)
    }
}

/// Satu koneksi ke server MCP via stdio.
///
/// Satu instance untuk satu server; [`McpStdioClient::disconnect`] wajib
/// dipanggil agar proses anak tidak tertinggal.
pub struct McpStdioClient {
    server: McpServerConfig,
    workspace: std::path::PathBuf,
    source_env: HashMap<String, String>,
    shutdown_grace_ms: u64,
    shared: Arc<Shared>,
    init: StdMutex<Option<McpInitializeResult>>,
}

impl McpStdioClient {
    pub fn new(
        server: McpServerConfig,
        workspace: impl Into<std::path::PathBuf>,
        source_env: HashMap<String, String>,
    ) -> Self {
        let shared = Arc::new(Shared {
            state: AtomicU8::new(STATE_IDLE),
            exited: AtomicBool::new(false),
            next_id: AtomicU64::new(1),
            server_id: server.id.clone(),
            max_message_bytes: DEFAULT_MAX_MESSAGE_BYTES,
            stderr_limit_chars: DEFAULT_STDERR_LIMIT_BYTES,
            pending: Mutex::new(HashMap::new()),
            stdin: Mutex::new(None),
            stderr: StdMutex::new(String::new()),
            secrets: StdMutex::new(Vec::new()),
            pid: StdMutex::new(None),
        });

        Self {
            server,
            workspace: workspace.into(),
            source_env,
            shutdown_grace_ms: DEFAULT_SHUTDOWN_GRACE_MS,
            shared,
            init: StdMutex::new(None),
        }
    }

    pub fn connected(&self) -> bool {
        self.shared.state.load(Ordering::SeqCst) == STATE_READY
    }

    pub fn server_info(&self) -> Option<McpInitializeResult> {
        self.init.lock().ok().and_then(|guard| guard.clone())
    }

    pub fn pid(&self) -> Option<u32> {
        self.shared.pid.lock().ok().and_then(|guard| *guard)
    }

    /// Ringkasan stderr terakhir (sudah disanitasi dan di-redaksi).
    pub fn stderr_summary(&self) -> String {
        self.shared.stderr_summary()
    }

    /// Menjalankan proses server dan melakukan handshake MCP.
    pub async fn connect(&self) -> Result<McpInitializeResult, McpError> {
        if self.shared.state.load(Ordering::SeqCst) != STATE_IDLE {
            return Err(McpError::new(
                "ERR_MCP_STATE",
                format!(
                    "Client MCP untuk server \"{}\" sudah dipakai.",
                    self.server.id
                ),
            ));
        }
        self.shared.set_state(STATE_CONNECTING);

        match self.connect_inner().await {
            Ok(result) => Ok(result),
            Err(error) => {
                let _ = self.disconnect().await;
                Err(error)
            }
        }
    }

    async fn connect_inner(&self) -> Result<McpInitializeResult, McpError> {
        let built = build_mcp_server_env(&self.source_env, &self.server.env)?;
        if let Ok(mut guard) = self.shared.secrets.lock() {
            *guard = built.secrets.clone();
        }

        self.start_process(&built.env)?;

        let raw = self
            .request_raw(
                "initialize",
                Some(json!({
                    "protocolVersion": MCP_PROTOCOL_VERSION,
                    "capabilities": {},
                    "clientInfo": client_info(),
                })),
                self.server.timeout_ms,
                false,
            )
            .await?;

        let init = parse_initialize_result(&raw)?;
        if let Ok(mut guard) = self.init.lock() {
            *guard = Some(init.clone());
        }

        if self.shared.state.load(Ordering::SeqCst) != STATE_CONNECTING
            || self.shared.exited.load(Ordering::SeqCst)
        {
            return Err(McpError::new(
                "ERR_MCP_DISCONNECTED",
                format!(
                    "Server MCP \"{}\" terputus saat inisialisasi.",
                    self.server.id
                ),
            ));
        }

        self.send_notification("notifications/initialized", None).await;
        self.shared.set_state(STATE_READY);

        Ok(init)
    }

    /// Menemukan tool dari server (`tools/list`, mendukung pagination).
    ///
    /// Tool dengan schema tidak valid dilaporkan di `rejected`, bukan gagal.
    pub async fn list_tools(&self) -> Result<McpToolDiscovery, McpError> {
        self.ensure_ready()?;

        let supports = self
            .server_info()
            .map(|init| server_supports_tools(&init))
            .unwrap_or(false);
        if !supports {
            return Err(McpError::new(
                "ERR_MCP_CAPABILITY",
                format!(
                    "Server MCP \"{}\" tidak menyatakan capability \"tools\".",
                    self.server.id
                ),
            ));
        }

        let mut tools: Vec<McpDiscoveredTool> = Vec::new();
        let mut rejected: Vec<McpRejectedTool> = Vec::new();
        let mut seen_cursors: Vec<String> = Vec::new();
        let mut cursor: Option<String> = None;

        for _ in 0..MAX_PAGES {
            let params = match &cursor {
                None => json!({}),
                Some(value) => json!({ "cursor": value }),
            };

            let raw = self
                .request_raw("tools/list", Some(params), self.server.timeout_ms, true)
                .await?;

            let parsed = parse_tools_list_page(&raw)?;

            for entry in parsed.tools {
                let tool = match parse_discovered_tool(&entry) {
                    Ok(tool) => tool,
                    Err(error) => {
                        rejected.push(McpRejectedTool {
                            name: describe_rejected_tool(&entry),
                            reason: error.message,
                        });
                        continue;
                    }
                };

                if tools.iter().any(|existing| existing.name == tool.name) {
                    rejected.push(McpRejectedTool {
                        name: tool.name,
                        reason: "nama tool duplikat dari server".into(),
                    });
                    continue;
                }

                if tools.len() >= MAX_TOOLS {
                    rejected.push(McpRejectedTool {
                        name: tool.name,
                        reason: format!("batas jumlah tool ({MAX_TOOLS}) tercapai"),
                    });
                    continue;
                }

                tools.push(tool);
            }

            let Some(next) = parsed.next_cursor else {
                return Ok(McpToolDiscovery { tools, rejected });
            };
            if seen_cursors.contains(&next) {
                return Err(McpError::new(
                    "ERR_MCP_PROTOCOL",
                    "Pagination tools/list berulang (nextCursor sama).",
                ));
            }
            seen_cursors.push(next.clone());
            cursor = Some(next);
        }

        Err(McpError::new(
            "ERR_MCP_PROTOCOL",
            format!("Pagination tools/list melebihi batas {MAX_PAGES} halaman."),
        ))
    }

    /// Memanggil tool MCP (`tools/call`).
    pub async fn call_tool(
        &self,
        name: &str,
        args: &Map<String, Value>,
        timeout_ms: Option<u64>,
    ) -> Result<McpToolCallOutcome, McpError> {
        self.ensure_ready()?;

        if name.is_empty() {
            return Err(McpError::new(
                "ERR_MCP_TOOL_INVALID",
                "Nama tool MCP tidak valid.",
            ));
        }

        let timeout = timeout_ms.unwrap_or(self.server.timeout_ms);
        if timeout < 1 {
            return Err(McpError::new(
                "ERR_MCP_TIMEOUT",
                "Timeout tool MCP tidak valid.",
            ));
        }

        let raw = self
            .request_raw(
                "tools/call",
                Some(json!({ "name": name, "arguments": Value::Object(args.clone()) })),
                timeout,
                true,
            )
            .await?;

        let secrets = self
            .shared
            .secrets
            .lock()
            .map(|guard| guard.clone())
            .unwrap_or_default();
        format_tool_call_result(&raw, &secrets)
    }

    /// Memutus koneksi: tolak request tertunda, tutup stdin, tunggu exit,
    /// lalu kill tree bila server tidak berhenti.
    pub async fn disconnect(&self) -> Result<(), McpError> {
        match self.shared.state.load(Ordering::SeqCst) {
            STATE_IDLE => {
                self.shared.set_state(STATE_CLOSED);
                Ok(())
            }
            STATE_CLOSED => {
                self.terminate_child().await;
                Ok(())
            }
            _ => {
                self.shared.set_state(STATE_CLOSING);
                self.shared
                    .fail_all(McpError::new(
                        "ERR_MCP_DISCONNECTED",
                        format!(
                            "Koneksi ke server MCP \"{}\" ditutup.",
                            self.server.id
                        ),
                    ))
                    .await;
                self.terminate_child().await;
                self.shared.set_state(STATE_CLOSED);
                Ok(())
            }
        }
    }
}

impl McpStdioClient {
    fn terminate_child(&self) -> impl std::future::Future<Output = ()> + '_ {
        async move {
            let pid = self.pid();
            if pid.is_none() || self.shared.exited.load(Ordering::SeqCst) {
                self.shared.exited.store(true, Ordering::SeqCst);
                return;
            }

            {
                let mut guard = self.shared.stdin.lock().await;
                *guard = None;
            }

            if self.wait_for_exit(self.shutdown_grace_ms).await {
                return;
            }

            if let Some(pid) = pid {
                kill_tree(pid);
            }
            self.wait_for_exit(self.shutdown_grace_ms).await;
        }
    }

    async fn wait_for_exit(&self, timeout_ms: u64) -> bool {
        let deadline = Duration::from_millis(timeout_ms);
        let started = std::time::Instant::now();
        loop {
            if self.shared.exited.load(Ordering::SeqCst) {
                return true;
            }
            if started.elapsed() >= deadline {
                return false;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    }

    fn ensure_ready(&self) -> Result<(), McpError> {
        if self.shared.state.load(Ordering::SeqCst) != STATE_READY
            || self.server_info().is_none()
            || self.shared.exited.load(Ordering::SeqCst)
        {
            return Err(McpError::new(
                "ERR_MCP_DISCONNECTED",
                format!("Server MCP \"{}\" tidak terhubung.", self.server.id),
            ));
        }
        Ok(())
    }

    fn start_process(
        &self,
        env: &std::collections::BTreeMap<String, String>,
    ) -> Result<(), McpError> {
        let mut command = Command::new(&self.server.command);
        command
            .args(&self.server.args)
            .current_dir(&self.workspace)
            .env_clear()
            .envs(env)
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped())
            .kill_on_drop(true);

        #[cfg(windows)]
        {
            const CREATE_NO_WINDOW: u32 = 0x0800_0000;
            command.creation_flags(CREATE_NO_WINDOW);
        }

        let mut child = command.spawn().map_err(|error| {
            McpError::new(
                "ERR_MCP_SPAWN",
                format!(
                    "Server MCP \"{}\" gagal dijalankan ({}): {}",
                    self.server.id,
                    sanitize(&self.server.command),
                    truncate(&self.shared.redact(&error.to_string()), 300)
                ),
            )
        })?;

        if let Ok(mut guard) = self.shared.pid.lock() {
            *guard = child.id();
        }

        let stdin = child.stdin.take();
        let stdout = child.stdout.take();
        let stderr = child.stderr.take();

        if let Ok(mut guard) = self.shared.stdin.try_lock() {
            *guard = stdin;
        }

        if let Some(stdout) = stdout {
            let shared = Arc::clone(&self.shared);
            tokio::spawn(async move {
                read_stdout(shared, stdout).await;
            });
        }

        if let Some(stderr) = stderr {
            let shared = Arc::clone(&self.shared);
            let limit = self.shared.stderr_limit_chars;
            tokio::spawn(async move {
                read_stderr(shared, stderr, limit).await;
            });
        }

        let shared = Arc::clone(&self.shared);
        tokio::spawn(async move {
            let status = child.wait().await;
            let was_closing = shared.is_inactive();
            shared.exited.store(true, Ordering::SeqCst);

            if !was_closing {
                let detail = shared.stderr_summary();
                let how = match status {
                    Ok(status) => match status.code() {
                        Some(code) => format!("kode {code}"),
                        None => "sinyal tidak diketahui".to_string(),
                    },
                    Err(_) => "status tidak diketahui".to_string(),
                };
                let suffix = if detail.is_empty() {
                    String::new()
                } else {
                    format!(": {detail}")
                };
                shared
                    .fail_all(McpError::new(
                        "ERR_MCP_DISCONNECTED",
                        format!(
                            "Server MCP \"{}\" berhenti ({how}){suffix}.",
                            shared.server_id
                        ),
                    ))
                    .await;
                shared.set_state(STATE_CLOSED);
            }
        });

        Ok(())
    }

    async fn request_raw(
        &self,
        method: &str,
        params: Option<Value>,
        timeout_ms: u64,
        cancellable: bool,
    ) -> Result<Value, McpError> {
        let state = self.shared.state.load(Ordering::SeqCst);
        if state != STATE_CONNECTING && state != STATE_READY {
            return Err(McpError::new(
                "ERR_MCP_DISCONNECTED",
                format!("Server MCP \"{}\" tidak terhubung.", self.server.id),
            ));
        }

        let id = self.shared.next_id.fetch_add(1, Ordering::SeqCst);
        let (sender, receiver) = oneshot::channel();
        self.shared.pending.lock().await.insert(id, sender);

        let mut message = Map::new();
        message.insert("jsonrpc".into(), json!("2.0"));
        message.insert("id".into(), json!(id));
        message.insert("method".into(), json!(method));
        if let Some(params) = params {
            message.insert("params".into(), params);
        }

        if let Err(error) = self.write_message(&Value::Object(message)).await {
            self.shared.pending.lock().await.remove(&id);
            return Err(error);
        }

        let timer = tokio::time::sleep(Duration::from_millis(timeout_ms));
        tokio::pin!(timer);

        let outcome = tokio::select! {
            result = receiver => match result {
                Ok(value) => value,
                Err(_) => Err(McpError::new(
                    "ERR_MCP_DISCONNECTED",
                    format!("Server MCP \"{}\" tidak terhubung.", self.server.id),
                )),
            },
            () = &mut timer => Err(McpError::new(
                "ERR_MCP_TIMEOUT",
                format!(
                    "Permintaan MCP \"{}\" melebihi batas waktu {timeout_ms} ms.",
                    sanitize(method)
                ),
            )),
        };

        if let Err(error) = &outcome {
            if error.code == "ERR_MCP_TIMEOUT" {
                self.shared.pending.lock().await.remove(&id);
                if cancellable {
                    self.send_notification(
                        "notifications/cancelled",
                        Some(json!({ "requestId": id, "reason": "Timeout" })),
                    )
                    .await;
                }
            }
        }

        outcome
    }

    async fn send_notification(&self, method: &str, params: Option<Value>) {
        let mut message = Map::new();
        message.insert("jsonrpc".into(), json!("2.0"));
        message.insert("method".into(), json!(method));
        if let Some(params) = params {
            message.insert("params".into(), params);
        }
        let _ = self.write_message(&Value::Object(message)).await;
    }

    async fn write_message(&self, message: &Value) -> Result<(), McpError> {
        let line = format!(
            "{}\n",
            serde_json::to_string(message).map_err(|_| McpError::new(
                "ERR_MCP_PROTOCOL",
                "Pesan MCP tidak dapat diserialisasi."
            ))?
        );
        if line.len() > self.shared.max_message_bytes {
            return Err(McpError::new(
                "ERR_MCP_MESSAGE_TOO_LARGE",
                "Pesan keluar MCP melebihi batas ukuran.",
            ));
        }

        let mut guard = self.shared.stdin.lock().await;
        let Some(stdin) = guard.as_mut() else {
            return Err(McpError::new(
                "ERR_MCP_DISCONNECTED",
                format!(
                    "Server MCP \"{}\" tidak dapat menerima pesan (stdin tertutup).",
                    self.server.id
                ),
            ));
        };

        stdin.write_all(line.as_bytes()).await.map_err(|_| {
            McpError::new(
                "ERR_MCP_DISCONNECTED",
                format!(
                    "Server MCP \"{}\" tidak dapat menerima pesan (stdin tertutup).",
                    self.server.id
                ),
            )
        })?;

        let _ = stdin.flush().await;
        Ok(())
    }
}

async fn read_stdout(shared: Arc<Shared>, stdout: tokio::process::ChildStdout) {
    let mut reader = BufReader::new(stdout);
    let mut line = Vec::new();

    loop {
        line.clear();
        match reader.read_until(b'\n', &mut line).await {
            Ok(0) => break,
            Ok(_) => {}
            Err(_) => break,
        }

        if shared.is_inactive() {
            continue;
        }

        while line.last().is_some_and(|byte| *byte == b'\n' || *byte == b'\r') {
            line.pop();
        }
        if line.is_empty() {
            continue;
        }
        if line.len() > shared.max_message_bytes {
            protocol_failure(
                &shared,
                &format!(
                    "baris pesan melebihi {} byte",
                    shared.max_message_bytes
                ),
            )
            .await;
            return;
        }

        let text = String::from_utf8_lossy(&line).to_string();
        handle_line(&shared, &text).await;
        if shared.is_inactive() {
            return;
        }
    }
}

async fn read_stderr(shared: Arc<Shared>, stderr: tokio::process::ChildStderr, limit: usize) {
    let mut reader = BufReader::new(stderr);
    let mut buffer = [0u8; 4096];

    loop {
        use tokio::io::AsyncReadExt;
        match reader.read(&mut buffer).await {
            Ok(0) => break,
            Ok(count) => {
                if let Ok(mut guard) = shared.stderr.lock() {
                    guard.push_str(&String::from_utf8_lossy(&buffer[..count]));
                    let chars = guard.chars().count();
                    if chars > limit {
                        let keep: String = guard
                            .chars()
                            .skip(chars - limit)
                            .collect();
                        *guard = keep;
                    }
                }
            }
            Err(_) => break,
        }
    }
}

async fn protocol_failure(shared: &Arc<Shared>, reason: &str) {
    shared
        .fail_all(McpError::new(
            "ERR_MCP_PROTOCOL",
            format!("Protokol MCP dilanggar: {reason}."),
        ))
        .await;
    shared.set_state(STATE_CLOSED);
    if let Some(pid) = shared.pid.lock().ok().and_then(|guard| *guard) {
        kill_tree(pid);
    }
}

async fn handle_line(shared: &Arc<Shared>, line: &str) {
    let Ok(parsed) = serde_json::from_str::<Value>(line) else {
        protocol_failure(shared, "server menulis JSON tidak valid ke stdout").await;
        return;
    };

    let Some(object) = parsed.as_object() else {
        protocol_failure(shared, "pesan bukan JSON-RPC 2.0").await;
        return;
    };
    if object.get("jsonrpc").and_then(Value::as_str) != Some("2.0") {
        protocol_failure(shared, "pesan bukan JSON-RPC 2.0").await;
        return;
    }

    let method = object.get("method").and_then(Value::as_str);
    let id = object.get("id");

    if let Some(method) = method {
        let Some(id) = id else {
            // Notifikasi server diabaikan (daftar tool dibaca saat inspeksi eksplisit).
            return;
        };
        if !id.is_number() && !id.is_string() {
            protocol_failure(shared, "id permintaan server tidak valid").await;
            return;
        }

        let response = if method == "ping" {
            json!({ "jsonrpc": "2.0", "id": id, "result": {} })
        } else {
            json!({
                "jsonrpc": "2.0",
                "id": id,
                "error": { "code": -32601, "message": "Method not found" },
            })
        };
        write_shared(shared, &response).await;
        return;
    }

    let Some(id) = id.and_then(Value::as_u64) else {
        return;
    };

    let sender = shared.pending.lock().await.remove(&id);
    let Some(sender) = sender else {
        return;
    };

    if let Some(error) = object.get("error").filter(|value| is_record(value)) {
        let rpc_code = error
            .get("code")
            .and_then(Value::as_i64)
            .unwrap_or(-32603);
        let raw_message = error
            .get("message")
            .and_then(Value::as_str)
            .unwrap_or("tanpa pesan error");
        let safe = truncate(&shared.redact(&sanitize(raw_message)), 300);
        let _ = sender.send(Err(McpError::with_rpc(
            "ERR_MCP_RPC",
            format!("Server MCP mengembalikan error JSON-RPC (kode {rpc_code}): {safe}"),
            rpc_code,
        )));
        return;
    }

    match object.get("result") {
        Some(result) => {
            let _ = sender.send(Ok(result.clone()));
        }
        None => {
            let _ = sender.send(Err(McpError::new(
                "ERR_MCP_PROTOCOL",
                "Respons JSON-RPC tidak memiliki result/error.",
            )));
        }
    }
}

async fn write_shared(shared: &Arc<Shared>, message: &Value) {
    let Ok(line) = serde_json::to_string(message) else {
        return;
    };
    let mut guard = shared.stdin.lock().await;
    if let Some(stdin) = guard.as_mut() {
        let _ = stdin.write_all(format!("{line}\n").as_bytes()).await;
        let _ = stdin.flush().await;
    }
}
