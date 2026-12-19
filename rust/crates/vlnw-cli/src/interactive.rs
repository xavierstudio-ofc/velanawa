// © 2026 Velanawa · Dibuat oleh Xavier · MIT License · VLNW-XVR-20261214

//! Sesi interaktif (`velanawa` tanpa subcommand).
//!
//! Paritas dengan `src/cli/commands/interactive.ts`. Perintah lokal yang sama,
//! state sesi yang sama (mode/effort/agent/lampiran/skill), approval yang sama
//! (termasuk ketik-ulang path untuk `delete_file`), dan output command yang
//! dialirkan live hanya pada TTY.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use crate::agent::context::SkillPromptEntry;
use crate::agent::effort::{
    AgentMode, EffortLevel, DEFAULT_AGENT_MODE, DEFAULT_EFFORT, EFFORT_LEVELS, PLAN_MODE_POLICY,
};
use crate::agent::loop_::{AgentRunOptions, FallbackCandidate};
use crate::agent::policy::PolicyEngine;
use crate::agent::session::{SessionLog, SessionMeta, SessionStore};
use crate::agent::subagent::{create_subagent_tool, SubagentHost, TaskBoard};
use crate::agent::tools::ToolRegistry;
use crate::agent::types::{AgentEvent, AgentStopReason, NoticeLevel, PolicyAction, ToolPermission};
use crate::config::Protocol;
use crate::config_store::ConfigStore;
use crate::identity::{LICENSE_ID, OWNER_NOTICE, PRODUCT_NAME};
use crate::mcp::manager::{McpConnectionSummary, McpManager, McpNotice};
use crate::mcp::store::McpConfigStore;
use crate::provider::registry::Registry;
use crate::provider::{presets, Adapter, AdapterContext};
use crate::skills::{discover_skills, Skill, SkillDiscovery, SkillLimits, SkillSource, SkillTrust};
use crate::terminal::sanitize;
use crate::theme::{Color, Theme};
use crate::tools::process::OutputSink;
use crate::tools::register::{register_all_tools, RegisterOptions};
use crate::ui::activity::{describe_dispatch, icon_for, StreamMirror, WorkingIndicator};
use crate::ui::approval::build_approval_handler;
use crate::ui::attachment::{format_bytes, inspect_attachment, render_attachments, Attachment};
use crate::ui::input::{Input, InputEvent};
use crate::ui::screen::{fit_line, status_line, Screen};
use crate::ui::sidebar::{
    delegation_hint, is_read_only_agent, render_sidebar, AgentRole, SidebarPage, SidebarSession,
    SidebarSettings, SidebarTask, SIDEBAR_PAGES,
};
use crate::ui::tui::{sidebar_width, Tui, TuiContext, TuiHandle};
use crate::ui::usage::{format_usage, UsageSummary};

/// Perintah lokal yang benar-benar tersedia (paritas `LOCAL_COMMANDS`).
pub const LOCAL_COMMANDS: [(&str, &str); 21] = [
    ("/help", "tampilkan bantuan ini"),
    ("/about", "identitas, versi, lisensi, dan lokasi data"),
    ("/version", "versi dan notice kepemilikan"),
    ("/config", "lokasi direktori konfigurasi/data/cache/log"),
    ("/doctor", "periksa lingkungan dan direktori lokal"),
    (
        "/skill",
        "daftar skill; /skill use <nama>, /skill clear, /skill show <nama>",
    ),
    ("/mcp", "status server MCP yang terhubung di sesi ini"),
    ("/model", "model aktif dan daftar fallback"),
    ("/effort", "tingkat usaha: low, medium, high, max"),
    ("/mode", "mode kerja agent: build atau plan"),
    (
        "/agent",
        "pilih agent: build, plan, lead, explorer, reviewer, editor",
    ),
    (
        "/attach",
        "lampirkan file (semua jenis, termasuk mp4) untuk instruksi berikutnya",
    ),
    ("/detach", "hapus semua lampiran"),
    ("/sidebar", "pindah halaman sidebar: sessions atau agents"),
    ("/sessions", "daftar sesi tersimpan untuk dilanjutkan"),
    (
        "/connect",
        "hubungkan endpoint: /connect (daftar) atau /connect <nama>",
    ),
    (
        "/update",
        "cek versi terbaru dan pasang lewat npm bila tersedia",
    ),
    ("/clear", "bersihkan layar"),
    (
        "/auto",
        "approval otomatis di dalam workspace (aman: luar workspace & secret tetap ditanya)",
    ),
    ("/exit", "keluar (alias: /quit)"),
    ("/quit", "keluar (alias: /exit)"),
];

#[derive(Debug, Default)]
struct ProviderSummary {
    count: usize,
    default_label: Option<String>,
    error: Option<String>,
}

impl ProviderSummary {
    fn load(config_dir: &Path) -> Self {
        match Registry::load(ConfigStore::new(config_dir)) {
            Ok(registry) => Self {
                count: registry.list().len(),
                default_label: registry
                    .config()
                    .default_model
                    .as_ref()
                    .map(|model| format!("{}/{}", model.provider_id, model.model_id)),
                error: None,
            },
            Err(error) => Self {
                count: 0,
                default_label: None,
                error: Some(error.message),
            },
        }
    }
}

struct ActiveModel {
    provider_id: String,
    model_id: String,
    adapter: Adapter,
    context: AdapterContext,
}

struct Session {
    workspace: PathBuf,
    theme: Theme,
    paths: crate::paths::AppPaths,
    store: SessionStore,
    session: Arc<Mutex<SessionLog>>,
    tools: ToolRegistry,
    skills: SkillDiscovery,
    selected_skills: Vec<String>,
    attachments: Vec<Attachment>,
    effort: EffortLevel,
    mode: AgentMode,
    /// Approval otomatis untuk aksi di dalam workspace (shell/git-write/delete).
    /// Path di luar workspace dan akses secret tetap mengikuti policy.
    auto_approve: bool,
    agent: AgentRole,
    sidebar: SidebarPage,
    active: Option<ActiveModel>,
    mcp: Option<McpManager>,
    board: Arc<Mutex<TaskBoard>>,
    summary: ProviderSummary,
    stdin_is_tty: bool,
    interactive: bool,
    columns: usize,
    lines: Option<Input>,
    tui: Option<TuiHandle>,
    cancel: Arc<std::sync::atomic::AtomicBool>,
}

fn ensure_workspace(workspace: &Path) -> Result<(), String> {
    if workspace.is_dir() {
        return Ok(());
    }

    Err(format!(
        "Workspace tidak dapat diakses: {}",
        sanitize(&workspace.to_string_lossy())
    ))
}

/// Menit pertama tanpa konfigurasi: pakai API key yang sudah ada di environment
/// sehingga `velanawa` langsung bisa dipakai tanpa `provider add` + `model use`.
///
/// Mengembalikan label `provider/model` yang dipilih bila berhasil.
/// Preset pertama yang variabel environment-nya terisi. Dipisah agar bisa
/// diuji tanpa menyentuh environment proses.
fn preset_from_env(
    presets: &[presets::Preset],
    value_of: impl Fn(&str) -> Option<String>,
) -> Option<&presets::Preset> {
    presets.iter().find(|preset| {
        !preset.env.is_empty()
            && value_of(preset.env)
                .map(|value| !value.trim().is_empty())
                .unwrap_or(false)
    })
}

/// Override policy untuk mode auto: aksi yang tetap terkurung di dalam
/// workspace. `External`/`Secret` dan `Delete` sengaja tidak ikut — hapus file
/// tetap butuh ketik-ulang path karena tidak bisa dibatalkan.
fn auto_policy_overrides() -> [(ToolPermission, PolicyAction); 3] {
    [
        (ToolPermission::Shell, PolicyAction::Allow),
        (ToolPermission::GitWrite, PolicyAction::Allow),
        (ToolPermission::Network, PolicyAction::Allow),
    ]
}

fn bootstrap_provider(paths: &crate::paths::AppPaths) -> Option<String> {
    let preset = preset_from_env(presets::PRESETS, |name| std::env::var(name).ok())?;

    let mut registry = Registry::load(ConfigStore::new(&paths.config_dir)).ok()?;
    if registry.find(preset.id).is_some() {
        return None;
    }

    let provider = crate::config::ProviderConfig {
        id: preset.id.to_string(),
        name: preset.name.to_string(),
        protocol: preset.protocol,
        base_url: preset.base_url.to_string(),
        api_key_ref: format!("env:{}", preset.env),
        headers: Default::default(),
        // Batas pendek: startup tidak boleh menggantung bila endpoint lambat.
        timeout_ms: 8_000,
        models: Vec::new(),
        enabled: true,
        allow_insecure_http: preset.allow_insecure_http,
        allow_private_network: preset.allow_insecure_http,
    };

    // Discovery SEBELUM menyimpan: provider yang tidak bisa dipakai tidak
    // boleh meninggalkan config setengah jadi.
    let found = AdapterContext::from_provider(&provider)
        .ok()
        .and_then(|context| {
            block_on(async {
                match Adapter::for_protocol(provider.protocol) {
                    Adapter::OpenAi => crate::provider::openai::list_models(&context).await,
                    Adapter::Anthropic => crate::provider::anthropic::list_models(&context).await,
                }
            })
            .ok()
            .flatten()
        })
        .unwrap_or_default();
    let first = found.first()?.id.clone();

    let stored = registry.add(provider).ok()?;
    for model in &found {
        let _ = registry.add_model(&stored.id, model.clone());
    }
    registry.set_default_model(&stored.id, &first).ok()?;
    Some(format!("{}/{}", stored.id, first))
}

/// Titik masuk sesi interaktif.
pub fn run(
    theme: &Theme,
    paths: &crate::paths::AppPaths,
    workspace: PathBuf,
    resume: Option<&str>,
    skill_flags: &[String],
    json_output: bool,
) -> i32 {
    if json_output {
        crate::output::error_line("--json hanya berlaku untuk perintah informasi.");
        return 2;
    }

    // Workspace yang tidak ada dulu hanya jadi peringatan: registry tool kosong
    // dan setiap panggilan tool berakhir `unknown_tool`. Gagal di depan.
    if let Err(message) = ensure_workspace(&workspace) {
        crate::output::error_line(&message);
        return 1;
    }

    let stdin_is_tty = crate::ui::input::stdin_is_tty();
    let stdout_is_tty = crate::output::stdout_is_tty();
    let interactive = stdin_is_tty && stdout_is_tty;
    let columns = crate::commands::columns();
    // Belum ada config sama sekali: pakai API key yang sudah ada di environment
    // supaya sesi pertama langsung jalan tanpa dua perintah setup.
    let bootstrap = if interactive && !ConfigStore::new(&paths.config_dir).exists() {
        bootstrap_provider(paths)
    } else {
        None
    };
    let summary = ProviderSummary::load(&paths.config_dir);

    // Muat sesi dan validasi skill SEBELUM layar penuh dibuka supaya kegagalan
    // awal tetap tercetak di layar normal dan tidak hilang bersama alternate screen.
    let store = SessionStore::new(&paths.data_dir);
    let session = match resume {
        Some(id) => {
            let record = match store.get(id) {
                Ok(Some(record)) => record,
                Ok(None) => {
                    crate::output::error_line(&format!(
                        "Session tidak ditemukan: {}",
                        sanitize(id)
                    ));
                    return 1;
                }
                Err(error) => {
                    crate::output::error_line(&format!("Error: {}", error.message));
                    return 1;
                }
            };
            let restored = SessionLog::restore(&record);
            let mut prelude = Vec::new();
            prelude.push(theme.dim(&format!("Session dilanjutkan: {}", sanitize(&restored.id))));
            if record.corrupted > 0 {
                prelude.push(theme.paint(
                    Color::Warning,
                    &format!("{} baris rusak dilewati saat memuat", record.corrupted),
                ));
            }
            (restored, prelude)
        }
        None => (
            SessionLog::new(
                crate::agent::session::new_session_id(),
                SessionMeta {
                    workspace: workspace.to_string_lossy().to_string(),
                    ..SessionMeta::default()
                },
            ),
            Vec::new(),
        ),
    };
    let (session, mut prelude) = session;

    let skills = discover_skills(&workspace, &paths.config_dir, SkillLimits::default());
    let mut selected = Vec::new();
    let mut missing = Vec::new();
    for requested in skill_flags {
        match skills.skills.iter().find(|skill| &skill.name == requested) {
            Some(skill) if !selected.contains(&skill.name) => selected.push(skill.name.clone()),
            Some(_) => {}
            None => missing.push(requested.clone()),
        }
    }

    if !missing.is_empty() {
        crate::output::error_line(&theme.paint(
            Color::Error,
            &format!(
                "Skill tidak ditemukan atau tidak valid: {} (lihat \"velanawa skill list\")",
                sanitize(&missing.join(", "))
            ),
        ));
        return 1;
    }

    if !selected.is_empty() {
        let list = selected
            .iter()
            .map(|name| {
                let trust = skills
                    .skills
                    .iter()
                    .find(|skill| &skill.name == name)
                    .map(|skill| skill.trust)
                    .unwrap_or(SkillTrust::Untrusted);
                format!("{name} [{}]", trust_label(trust))
            })
            .collect::<Vec<_>>()
            .join(", ");
        prelude.push(theme.dim(&format!("Skill terpilih: {list}")));
    }

    // Alternate screen dibuka SEBELUM banner. Saat stdout/stdin TTY, TUI
    // layar penuh mengambil alih output (lewat sink di crate::output) dan
    // seluruh banner/notice/perintah lokal masuk ke kolom chat.
    let mut screen = Screen::open(interactive);
    let initial_context = TuiContext {
        brand: format!("{PRODUCT_NAME} {}", crate::version::VERSION),
        status: format!(
            "{} · effort {} · {}",
            DEFAULT_AGENT_MODE.as_str(),
            DEFAULT_EFFORT.as_str(),
            summary
                .default_label
                .as_deref()
                .unwrap_or("belum ada model")
        ),
        workspace: workspace.to_string_lossy().to_string(),
        sidebar_lines: Vec::new(),
    };
    let mut tui = if interactive {
        Some(Tui::new(*theme, initial_context, columns))
    } else {
        None
    };

    let startup_columns = match &tui {
        Some(tui) => tui_content_width(tui.width()),
        None => columns,
    };
    print_startup(theme, &workspace, &summary, interactive, startup_columns);

    if let Some(notice) = update_notice(theme, &paths.data_dir, interactive) {
        crate::output::line(&notice);
    }
    for line in &prelude {
        crate::output::line(line);
    }
    prelude.clear();
    if let Some(label) = &bootstrap {
        crate::output::line(&theme.dim(&format!(
            "Provider terdeteksi otomatis dari environment: {}. Ubah dengan /connect.",
            sanitize(label)
        )));
    }

    let board = Arc::new(Mutex::new(TaskBoard::new()));
    let tools = match build_tools(&workspace, &paths.config_dir, &board) {
        Ok(tools) => tools,
        Err(error) => {
            crate::output::error_line(&theme.paint(
                Color::Warning,
                &format!("Tool tidak tersedia: {}", sanitize(&error.message)),
            ));
            ToolRegistry::new()
        }
    };

    let mcp = connect_mcp(theme, paths, &workspace, tools.duplicate());

    let line_commands: Vec<(&'static str, &'static str)> = LOCAL_COMMANDS.to_vec();
    let mut input = Input::new(interactive, columns, theme.enabled(), line_commands);
    if let Some(tui) = &tui {
        input = input.with_tui(tui.handle());
    }

    let mut state = Session {
        workspace,
        theme: *theme,
        paths: paths.clone(),
        store,
        session: Arc::new(Mutex::new(session)),
        tools: match mcp {
            Some((_, ref tools)) => tools.duplicate(),
            None => tools,
        },
        skills,
        selected_skills: selected,
        attachments: Vec::new(),
        effort: DEFAULT_EFFORT,
        mode: DEFAULT_AGENT_MODE,
        auto_approve: false,
        agent: AgentRole::Build,
        sidebar: SidebarPage::Sessions,
        active: None,
        mcp: mcp.map(|(manager, _)| manager),
        board,
        summary,
        stdin_is_tty,
        interactive,
        columns,
        lines: Some(input),
        tui: tui.as_ref().map(Tui::handle),
        cancel: Arc::new(std::sync::atomic::AtomicBool::new(false)),
    };
    state.refresh_tui();

    if state.mcp.is_some() {
        if let Some(manager) = &state.mcp {
            let connections = manager.connections();
            if !connections.is_empty() {
                print_mcp_connections(&state.theme, &connections);
                crate::output::line("");
            }
        }
    }

    if !interactive {
        crate::output::line(&theme.dim("Stdin bukan TTY: perintah dibaca per baris tanpa prompt."));
    }
    crate::output::line(&theme.dim("/help untuk perintah lokal · /exit untuk keluar"));

    let exit_code = loop_input(&mut state, &mut screen);
    state.shutdown_tui();
    screen.close();
    if let Some(mut active_tui) = tui.take() {
        active_tui.shutdown();
    }

    if let Some(manager) = &mut state.mcp {
        if let Some(input) = state.lines.take() {
            drop(input);
        }
        let mut tools = state.tools.duplicate();
        let mut manager = std::mem::replace(
            manager,
            McpManager::new(&state.workspace, Default::default()),
        );
        block_on(manager.disconnect_all(&mut tools));
    }

    exit_code
}

/// Loop baca-perintah; dipisah supaya cleanup selalu terjadi lewat `run`.
fn loop_input(state: &mut Session, screen: &mut Screen) -> i32 {
    // Header status digambar ulang sebelum tiap prompt (paritas Node). Pada
    // TUI, input membaca di kotak input layar penuh dan pesan pengguna dicatat
    // ke transkrip sebelum diproses.
    loop {
        let header = state.header();
        let event = state
            .lines
            .as_mut()
            .map(|input| input.read_line(&header))
            .unwrap_or(InputEvent::Eof);

        match event {
            InputEvent::Eof => break,
            InputEvent::Interrupt => {
                if state.tui.is_some() {
                    state.shutdown_tui();
                    let _ = crossterm::terminal::disable_raw_mode();
                    screen.close();
                    crate::output::line(&state.theme.paint(Color::Warning, "Dibatalkan."));
                } else {
                    crate::output::line("");
                    crate::output::line(&state.theme.paint(Color::Warning, "Dibatalkan."));
                    screen.close();
                }
                return 130;
            }
            InputEvent::Line(line) => {
                let tui_mode = state.tui.is_some();
                if tui_mode && !line.trim().is_empty() {
                    if let Some(tui) = &state.tui {
                        tui.push_user(line.trim());
                    }
                }
                let outcome = handle_line(state, &line);
                if let Some(tui) = &state.tui {
                    tui.finish_output();
                }
                state.refresh_tui();
                if outcome == Outcome::Exit {
                    if tui_mode {
                        state.shutdown_tui();
                        let _ = crossterm::terminal::disable_raw_mode();
                        screen.close();
                        crate::output::line(&state.theme.dim("Sampai jumpa."));
                    } else {
                        crate::output::line(&state.theme.dim("Sampai jumpa."));
                    }
                    break;
                }
            }
        }
    }

    0
}

#[derive(PartialEq, Eq)]
enum Outcome {
    Continue,
    Exit,
}

impl Session {
    fn header(&self) -> String {
        // Sebelum instruksi pertama `active` masih kosong; pakai model default
        // dari config supaya header sudah lengkap sejak prompt pertama.
        let model = header_model_label(
            self.active
                .as_ref()
                .map(|active| (active.provider_id.as_str(), active.model_id.as_str())),
            &self.summary,
        );
        let status = status_line(
            self.mode.as_str(),
            self.effort.as_str(),
            model.as_deref(),
            &self.workspace.to_string_lossy(),
        );
        let status = self.theme.dim(&fit_line(&status, self.columns));

        if status.is_empty() {
            String::new()
        } else {
            format!("{status}\n")
        }
    }

    fn read_line(&mut self) -> Option<String> {
        let header = self.header();
        match self
            .lines
            .as_mut()
            .map(|input| input.read_line(&header))
            .unwrap_or(InputEvent::Eof)
        {
            InputEvent::Line(line) => Some(line),
            _ => None,
        }
    }

    fn tui_context(&self) -> TuiContext {
        let model = header_model_label(
            self.active
                .as_ref()
                .map(|active| (active.provider_id.as_str(), active.model_id.as_str())),
            &self.summary,
        );
        let active_id = self
            .session
            .lock()
            .map(|session| session.id.clone())
            .unwrap_or_default();
        let sessions = self
            .store
            .list()
            .into_iter()
            .take(6)
            .map(|entry| SidebarSession {
                active: entry.id == active_id,
                id: entry.id,
                event_count: entry.event_count as u64,
            })
            .collect::<Vec<_>>();
        let tasks = self
            .board
            .lock()
            .map(|board| {
                board
                    .list()
                    .into_iter()
                    .map(|task| SidebarTask {
                        agent: task.agent,
                        objective: task.objective,
                    })
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();
        let sidebar_w = self
            .tui
            .as_ref()
            .map(|tui| sidebar_width(tui.width()))
            .unwrap_or(0);
        let sidebar_render_width = if sidebar_w > 0 { sidebar_w } else { 30 };
        let sidebar_lines = render_sidebar(
            self.sidebar,
            &sessions,
            &SidebarSettings {
                mode: self.mode.as_str().to_string(),
                effort: self.effort.as_str().to_string(),
                model: model.clone(),
                workspace: self.workspace.to_string_lossy().to_string(),
            },
            self.agent,
            sidebar_render_width,
            &tasks,
        );

        TuiContext {
            brand: format!("{PRODUCT_NAME} {}", crate::version::VERSION),
            status: format!(
                "{} · effort {} · {}",
                self.mode.as_str(),
                self.effort.as_str(),
                model.as_deref().unwrap_or("belum ada model")
            ),
            workspace: self.workspace.to_string_lossy().to_string(),
            sidebar_lines,
        }
    }

    fn refresh_tui(&self) {
        if let Some(tui) = &self.tui {
            tui.update_context(self.tui_context());
        }
    }

    fn shutdown_tui(&self) {
        if let Some(tui) = &self.tui {
            tui.shutdown();
        }
    }
}

/// Lebar konten kolom chat untuk terminal tertentu; dipakai memilih banner
/// dan menghitung layout.
fn tui_content_width(width: usize) -> usize {
    let sidebar = sidebar_width(width);
    let main = if sidebar > 0 {
        width.saturating_sub(sidebar + 1)
    } else {
        width
    };
    if width >= 64 {
        main.saturating_sub(4).max(1)
    } else {
        main.saturating_sub(1).max(1)
    }
}

/// Label model untuk header: model aktif, atau default config bila belum ada
/// instruksi yang dijalankan pada sesi ini.
fn header_model_label(active: Option<(&str, &str)>, summary: &ProviderSummary) -> Option<String> {
    match active {
        Some((provider_id, model_id)) => Some(format!("{provider_id}/{model_id}")),
        None => summary.default_label.clone(),
    }
}

fn print_startup(
    theme: &Theme,
    workspace: &Path,
    summary: &ProviderSummary,
    interactive: bool,
    columns: usize,
) {
    for line in crate::banner::render_banner(columns) {
        crate::output::line(&theme.paint(Color::Primary, line));
    }

    crate::output::line("");
    crate::output::line(&format!(
        "{}  {}",
        theme.bold(&format!("{PRODUCT_NAME} {}", crate::version::VERSION)),
        theme.dim("Rilis stabil")
    ));
    crate::output::line(&format!(
        "{} {}",
        theme.dim("Workspace"),
        sanitize(&workspace.to_string_lossy())
    ));

    if let Some(error) = &summary.error {
        crate::output::line(&format!(
            "{} {}",
            theme.dim("Provider "),
            theme.paint(Color::Error, "config.json tidak valid")
        ));
        let _ = error;
    } else if summary.count == 0 {
        crate::output::line(&format!("{} belum dikonfigurasi", theme.dim("Provider ")));
    } else {
        let default = summary
            .default_label
            .as_ref()
            .map(|label| format!(" · default {}", sanitize(label)))
            .unwrap_or_default();
        crate::output::line(&format!(
            "{} {} terdaftar{default}",
            theme.dim("Provider "),
            summary.count
        ));
    }

    crate::output::line(&format!(
        "{} {LICENSE_ID} · {OWNER_NOTICE}",
        theme.dim("Lisensi  ")
    ));
    crate::output::line("");
    let _ = interactive;
}

fn print_local_help(theme: &Theme) {
    crate::output::line(&theme.bold("Perintah lokal"));
    for (name, description) in LOCAL_COMMANDS.iter() {
        crate::output::line(&format!("  {:<12} {description}", name));
    }
    crate::output::line("");
    crate::output::line(&theme.dim(
        "Kelola provider lewat CLI: velanawa provider add|list|inspect|test|models, velanawa model use.",
    ));
    crate::output::line(&theme.dim(
        "Kelola MCP lewat CLI: velanawa mcp add|list|inspect|test|enable|disable|remove. Server tidak pernah dihubungkan diam-diam.",
    ));
    crate::output::line(&theme.dim(
        "Kelola fallback lewat CLI: velanawa model fallback add|remove|list|clear <provider>/<model>.",
    ));
}

/** Baris notice bila ada versi lebih baru; `None` bila sudah terbaru. */
fn update_notice(theme: &Theme, data_dir: &Path, allow_network: bool) -> Option<String> {
    // Output yang dipipe tidak boleh menunggu jaringan; cache saja.
    let latest = if allow_network {
        crate::update::check(data_dir, std::time::Duration::from_secs(2))?
    } else {
        crate::update::cached_latest(data_dir)?
    };
    if !crate::update::is_newer(&latest, crate::version::VERSION) {
        return None;
    }

    Some(theme.paint(
        Color::Warning,
        &format!(
            "Update tersedia: {} → {} · ketik /update",
            crate::version::VERSION,
            sanitize(&latest)
        ),
    ))
}

/// `/update`: cek registry, lalu pasang versi terbaru bila tersedia.
fn handle_update(state: &mut Session) {
    crate::output::line(&state.theme.dim("Mencari versi terbaru…"));

    // /update selalu bertanya ke registry; cache hanya cadangan saat offline.
    let latest = crate::update::refresh(&state.paths.data_dir, std::time::Duration::from_secs(10));
    let Some(latest) = latest else {
        crate::output::error_line(&state.theme.paint(
            Color::Error,
            "Gagal memeriksa registry npm. Coba lagi nanti.",
        ));
        return;
    };

    if !crate::update::is_newer(&latest, crate::version::VERSION) {
        crate::output::line(&format!(
            "{} {} (terbaru)",
            state.theme.paint(Color::Success, "Versi"),
            crate::version::VERSION
        ));
        return;
    }

    crate::output::line(&format!(
        "{} {} → {}",
        state.theme.paint(Color::Warning, "Update tersedia"),
        crate::version::VERSION,
        sanitize(&latest)
    ));
    crate::output::line(
        &state
            .theme
            .dim("Memasang lewat npm install -g velanawa@latest…"),
    );

    match crate::update::install_latest() {
        Ok(_) => {
            crate::output::line(&format!(
                "{} {} · jalankan ulang \"velanawa\" untuk memakai versi baru.",
                state.theme.paint(Color::Success, "Terpasang"),
                sanitize(&latest)
            ));
        }
        Err(message) => {
            crate::output::error_line(&state.theme.paint(
                Color::Error,
                &format!("Gagal memasang: {}", sanitize(&message)),
            ));
            crate::output::line(
                &state
                    .theme
                    .dim("Pasang manual: npm install -g velanawa@latest"),
            );
        }
    }
}

fn free_instruction_notice(summary: &ProviderSummary) -> String {
    if let Some(error) = &summary.error {
        return format!(
            "config.json tidak valid: {}. Perbaiki atau hapus file tersebut sebelum melanjutkan.",
            sanitize(error)
        );
    }

    if summary.count == 0 {
        return "Belum ada provider yang dikonfigurasi. Tambahkan dengan \"velanawa provider add\", lalu pilih model dengan \"velanawa model use <provider>/<model>\".".to_string();
    }

    if summary.default_label.is_none() {
        return "Belum ada model default. Pilih dengan \"velanawa model use <provider>/<model>\"."
            .to_string();
    }

    "Model default sudah dikonfigurasi.".to_string()
}

fn trust_label(trust: SkillTrust) -> &'static str {
    match trust {
        SkillTrust::Trusted => "tepercaya",
        SkillTrust::Untrusted => "tidak tepercaya",
    }
}

fn skill_label(skill: &Skill) -> String {
    format!("{} · {}", skill.source.as_str(), trust_label(skill.trust))
}

fn skill_prompt_entry(skill: &Skill) -> SkillPromptEntry {
    SkillPromptEntry {
        name: skill.name.clone(),
        description: skill.description.clone(),
        version: skill.version.clone(),
        allowed_tools: skill.allowed_tools.clone(),
        source: match skill.source {
            SkillSource::Project => crate::agent::context::SkillSource::Project,
            SkillSource::User => crate::agent::context::SkillSource::User,
        },
        trust: match skill.trust {
            SkillTrust::Trusted => crate::agent::context::SkillTrust::Trusted,
            SkillTrust::Untrusted => crate::agent::context::SkillTrust::Untrusted,
        },
        body: skill.body.clone(),
        body_truncated: skill.body_truncated,
    }
}

fn build_tools(
    workspace: &Path,
    _config_dir: &Path,
    board: &Arc<Mutex<TaskBoard>>,
) -> Result<ToolRegistry, crate::errors::VelanawaError> {
    let mut registry = ToolRegistry::new();
    let mut options = RegisterOptions::new(workspace);
    options.task_board = Some(Arc::clone(board));
    register_all_tools(&mut registry, options).map_err(|error| {
        crate::errors::VelanawaError::new("ERR_TOOL_REGISTER_FAILED", error.message)
    })?;

    Ok(registry)
}

/// Menghubungkan server MCP yang di-enable eksplisit.
fn connect_mcp(
    theme: &Theme,
    paths: &crate::paths::AppPaths,
    workspace: &Path,
    mut tools: ToolRegistry,
) -> Option<(McpManager, ToolRegistry)> {
    let store = McpConfigStore::new(&paths.config_dir);
    let config = match store.load() {
        Ok(config) => config,
        Err(error) => {
            crate::output::error_line(&theme.paint(
                Color::Warning,
                &format!(
                    "Konfigurasi MCP tidak dapat dimuat: {}. Sesi berlanjut tanpa MCP.",
                    sanitize(&error.message)
                ),
            ));
            return None;
        }
    };

    let enabled = config
        .servers
        .iter()
        .filter(|server| server.enabled)
        .count();
    if enabled > 0 {
        crate::output::line(&theme.dim(&format!(
            "MCP: {enabled} server enabled dihubungkan secara eksplisit (stdio, protokol 2025-06-18)..."
        )));
    }

    let env = std::env::vars().collect::<std::collections::HashMap<_, _>>();
    let mut manager = McpManager::new(workspace, env);
    let theme_copy = *theme;
    let mut notice = |notice: McpNotice| {
        let color = match notice.level {
            crate::mcp::manager::NoticeLevel::Warning => Color::Warning,
            crate::mcp::manager::NoticeLevel::Info => Color::Primary,
        };
        crate::output::error_line(
            &theme_copy.paint(color, &format!("[MCP] {}", sanitize(&notice.message))),
        );
    };

    block_on(manager.connect_enabled(&mut tools, &config.servers, &mut notice));
    Some((manager, tools))
}

fn print_mcp_connections(theme: &Theme, connections: &[McpConnectionSummary]) {
    if connections.is_empty() {
        crate::output::line(&theme.dim(
            "Tidak ada server MCP terhubung. Aktifkan eksplisit dengan \"velanawa mcp enable <id>\" lalu mulai sesi baru.",
        ));
        return;
    }

    crate::output::line(&theme.bold("Server MCP terhubung"));
    for connection in connections {
        crate::output::line(&format!(
            "  {} ({}) · {} · permission {} · server {} {}",
            sanitize(&connection.id),
            sanitize(&connection.name),
            connection.transport.as_str(),
            connection.permission.as_str(),
            sanitize(&connection.server_info.name),
            sanitize(&connection.server_info.version)
        ));
        crate::output::line(&format!(
            "    {} {}",
            theme.dim("sumber"),
            sanitize(&connection.source)
        ));
        let tools = connection
            .tools
            .iter()
            .map(|tool| {
                format!(
                    "{} (remote: {})",
                    sanitize(&tool.name),
                    sanitize(&tool.remote_name)
                )
            })
            .collect::<Vec<_>>()
            .join(", ");
        crate::output::line(&format!(
            "    {} {}",
            theme.dim("tools "),
            if tools.is_empty() {
                "(tidak ada tool valid)".to_string()
            } else {
                tools
            }
        ));
    }
    crate::output::line(&theme.dim(
        "Setiap panggilan tool MCP wajib melewati policy dan approval pengguna (permission external → ask).",
    ));
}

/// Runtime kecil untuk operasi async di dalam sesi interaktif.
fn block_on<F: std::future::Future>(future: F) -> F::Output {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("runtime Tokio harus dapat dibuat")
        .block_on(future)
}

/// Memuat registry dan memilih provider/model aktif.
fn resolve_active(paths: &crate::paths::AppPaths) -> Result<ActiveModel, String> {
    let registry =
        Registry::load(ConfigStore::new(&paths.config_dir)).map_err(|error| error.message)?;
    let (provider_id, model_id) = match &registry.config().default_model {
        Some(model) => (model.provider_id.clone(), model.model_id.clone()),
        None => {
            return Err(
                "Belum ada model default. Jalankan \"velanawa model use <provider>/<model>\"."
                    .to_string(),
            )
        }
    };

    let provider = registry.get(&provider_id).map_err(|error| error.message)?;
    if !provider.enabled {
        return Err(format!("Provider {} nonaktif.", provider.id));
    }

    let context = AdapterContext::from_provider(provider).map_err(|error| error.message)?;
    Ok(ActiveModel {
        provider_id,
        model_id,
        adapter: Adapter::for_protocol(provider.protocol),
        context,
    })
}

/// Kandidat fallback terurut (tanpa duplikat model aktif, tanpa yang dinonaktifkan).
fn fallback_candidates(
    paths: &crate::paths::AppPaths,
    active: &ActiveModel,
) -> Vec<FallbackCandidate> {
    let Ok(registry) = Registry::load(ConfigStore::new(&paths.config_dir)) else {
        return Vec::new();
    };

    let mut candidates = Vec::new();
    for entry in registry.fallback() {
        if entry.provider_id == active.provider_id && entry.model_id == active.model_id {
            continue;
        }

        let Some(provider) = registry.find(&entry.provider_id) else {
            continue;
        };
        if !provider.enabled {
            continue;
        }
        if candidates
            .iter()
            .any(|candidate: &FallbackCandidate| candidate.model_id == entry.model_id)
        {
            continue;
        }

        let Ok(context) = AdapterContext::from_provider(provider) else {
            continue;
        };

        candidates.push(FallbackCandidate {
            provider_id: provider.id.clone(),
            model_id: entry.model_id.clone(),
            adapter: Adapter::for_protocol(provider.protocol),
            context,
        });
    }

    candidates
}

fn handle_line(state: &mut Session, raw_line: &str) -> Outcome {
    let line = raw_line.trim();
    if line.is_empty() {
        return Outcome::Continue;
    }

    let lower = line.to_lowercase();

    if lower == "/skill" || lower.starts_with("/skill ") {
        handle_skill(state, line);
        return Outcome::Continue;
    }

    if lower == "/mcp" || lower == "/mcp status" {
        let connections = state
            .mcp
            .as_ref()
            .map(|manager| manager.connections())
            .unwrap_or_default();
        print_mcp_connections(&state.theme, &connections);
        return Outcome::Continue;
    }

    if lower == "/model" {
        print_active_model(state);
        return Outcome::Continue;
    }

    if lower == "/effort" || lower.starts_with("/effort ") {
        handle_effort(state, line);
        return Outcome::Continue;
    }

    if lower == "/mode" || lower.starts_with("/mode ") {
        handle_mode(state, line);
        return Outcome::Continue;
    }

    if lower == "/agent" || lower.starts_with("/agent ") {
        handle_agent(state, line);
        return Outcome::Continue;
    }

    if lower == "/auto" || lower.starts_with("/auto ") {
        handle_auto(state, line);
        return Outcome::Continue;
    }

    if lower == "/sidebar" || lower.starts_with("/sidebar ") {
        handle_sidebar(state, line);
        return Outcome::Continue;
    }

    if lower == "/attach" || lower.starts_with("/attach ") {
        handle_attach(state, line);
        return Outcome::Continue;
    }

    if lower == "/detach" {
        state.attachments.clear();
        crate::output::line(&state.theme.dim("Lampiran dihapus."));
        return Outcome::Continue;
    }

    if lower == "/sessions" {
        print_sessions(state);
        return Outcome::Continue;
    }

    if lower == "/connect" || lower.starts_with("/connect ") {
        handle_connect(state, line);
        return Outcome::Continue;
    }

    match lower.as_str() {
        "/help" | "help" | "?" => {
            print_local_help(&state.theme);
            return Outcome::Continue;
        }
        "/about" => {
            let cwd = state.workspace.clone();
            crate::commands::about(&state.theme, &state.paths, &cwd, false, state.columns);
            return Outcome::Continue;
        }
        "/version" => {
            crate::version::run(&state.theme, false, state.columns);
            return Outcome::Continue;
        }
        "/config" => {
            crate::commands::config(&state.theme, &state.paths, false);
            return Outcome::Continue;
        }
        "/doctor" => {
            let cwd = state.workspace.clone();
            crate::commands::doctor(&state.theme, &state.paths, &cwd, false, state.columns);
            return Outcome::Continue;
        }
        "/update" => {
            handle_update(state);
            return Outcome::Continue;
        }
        "/clear" => {
            if let Some(tui) = &state.tui {
                tui.clear();
            } else if state.interactive {
                crate::output::raw("\u{1b}[2J\u{1b}[3J\u{1b}[H");
            } else {
                crate::output::raw("\n");
            }
            return Outcome::Continue;
        }
        "/exit" | "/quit" | "exit" | "quit" => return Outcome::Exit,
        _ => {}
    }

    if line.starts_with('/') {
        crate::output::error_line(&format!(
            "{} {} (lihat /help)",
            state.theme.paint(Color::Error, "Perintah tidak dikenal"),
            sanitize(line)
        ));
        return Outcome::Continue;
    }

    if state.summary.error.is_some() || state.summary.default_label.is_none() {
        crate::output::line(
            &state
                .theme
                .paint(Color::Warning, &free_instruction_notice(&state.summary)),
        );
        return Outcome::Continue;
    }

    run_instruction(state, line);
    Outcome::Continue
}

fn handle_skill(state: &mut Session, line: &str) {
    let tokens: Vec<&str> = line.split_whitespace().collect();
    let subcommand = tokens.get(1).map(|value| value.to_lowercase());
    state.skills = discover_skills(
        &state.workspace,
        &state.paths.config_dir,
        SkillLimits::default(),
    );

    let available: Vec<String> = state
        .skills
        .skills
        .iter()
        .map(|skill| skill.name.clone())
        .collect();
    let missing: Vec<String> = state
        .selected_skills
        .iter()
        .filter(|name| !available.contains(name))
        .cloned()
        .collect();
    if !missing.is_empty() {
        state
            .selected_skills
            .retain(|name| available.contains(name));
        crate::output::error_line(&state.theme.paint(
            Color::Warning,
            &format!(
                "Skill terpilih tidak lagi valid dan dilepas: {}",
                sanitize(&missing.join(", "))
            ),
        ));
    }

    match subcommand.as_deref() {
        None | Some("list") => {
            crate::output::line(&state.theme.bold("Skills"));
            crate::output::line(&state.theme.dim(&format!(
                "project: {} (tidak tepercaya) · user: {} (tepercaya)",
                state.skills.project_directory,
                sanitize(&state.skills.user_directory)
            )));
            crate::output::line("");

            if state.skills.skills.is_empty() {
                crate::output::line("Tidak ada skill valid. Tambahkan \".velanawa/skills/<nama>/SKILL.md\" (project, tidak tepercaya) atau skill di direktori config pengguna.");
            }

            for skill in &state.skills.skills {
                let marker = if state.selected_skills.contains(&skill.name) {
                    "*"
                } else {
                    " "
                };
                let version = skill
                    .version
                    .as_ref()
                    .map(|version| format!("@{}", sanitize(version)))
                    .unwrap_or_default();
                crate::output::line(&format!(
                    "{marker} {} {}",
                    state
                        .theme
                        .bold(&format!("{}{version}", sanitize(&skill.name))),
                    state.theme.dim(&format!("[{}]", skill_label(skill)))
                ));
                crate::output::line(&format!("    {}", sanitize(&skill.description)));
                crate::output::line(&state.theme.dim(&format!(
                    "    allowed-tools: {} · referensi: {}",
                    if skill.allowed_tools.is_empty() {
                        "(kosong)".to_string()
                    } else {
                        sanitize(&skill.allowed_tools.join(", "))
                    },
                    skill.references.len()
                )));
            }

            for invalid in &state.skills.invalid {
                crate::output::error_line(&state.theme.paint(
                    Color::Warning,
                    &format!(
                        "Skill tidak valid ({}) {}: {}",
                        invalid.source.as_str(),
                        sanitize(&invalid.path),
                        sanitize(&invalid.reason)
                    ),
                ));
            }

            crate::output::line("");
            crate::output::line(&state.theme.dim(
                "Skill hanya instruksi tambahan berlabel; tidak pernah dijalankan otomatis dan tidak mengubah policy inti, approval, atau batas workspace.",
            ));
        }
        Some("clear") => {
            state.selected_skills.clear();
            crate::output::line(&state.theme.dim("Semua skill terpilih dilepas."));
        }
        Some("use") => {
            let Some(name) = tokens.get(2) else {
                crate::output::error_line("Pemakaian: /skill use <nama>");
                return;
            };

            let Some(skill) = state.skills.skills.iter().find(|skill| &skill.name == name) else {
                crate::output::error_line(&format!(
                    "Skill tidak ditemukan: {} (lihat /skill)",
                    sanitize(name)
                ));
                return;
            };

            if !state.selected_skills.contains(&skill.name) {
                state.selected_skills.push(skill.name.clone());
            }

            crate::output::line(&format!(
                "Skill dipilih: {} [{}] · allowed-tools: {}",
                sanitize(&skill.name),
                skill_label(skill),
                if skill.allowed_tools.is_empty() {
                    "(kosong)".to_string()
                } else {
                    sanitize(&skill.allowed_tools.join(", "))
                }
            ));
            crate::output::line(&state.theme.dim(
                "Instruksi skill ditambahkan berlabel ke konteks; policy inti, approval, dan batas workspace tidak berubah.",
            ));
        }
        Some("show") => {
            let Some(name) = tokens.get(2) else {
                crate::output::error_line("Pemakaian: /skill show <nama>");
                return;
            };

            let Some(skill) = state.skills.skills.iter().find(|skill| &skill.name == name) else {
                crate::output::error_line(&format!(
                    "Skill tidak ditemukan: {} (lihat /skill)",
                    sanitize(name)
                ));
                return;
            };

            crate::output::line(
                &state
                    .theme
                    .bold(&format!("Skill: {}", sanitize(&skill.name))),
            );
            crate::output::line(&format!(
                "  {} {}",
                state.theme.dim("versi      "),
                skill.version.as_deref().unwrap_or("-")
            ));
            crate::output::line(&format!(
                "  {} {} · {}",
                state.theme.dim("sumber     "),
                skill.source.as_str(),
                sanitize(&skill.path)
            ));
            crate::output::line(&format!(
                "  {} {}",
                state.theme.dim("trust      "),
                skill_label(skill)
            ));
            crate::output::line(&format!(
                "  {} {}",
                state.theme.dim("deskripsi  "),
                sanitize(&skill.description)
            ));
            crate::output::line(&format!(
                "  {} {} {}",
                state.theme.dim("allowed    "),
                if skill.allowed_tools.is_empty() {
                    "(kosong)".to_string()
                } else {
                    sanitize(&skill.allowed_tools.join(", "))
                },
                state.theme.dim("(metadata; bukan pemberian izin)")
            ));
            crate::output::line("");
            crate::output::line(
                &state
                    .theme
                    .dim("Instruksi (ditambahkan berlabel ke konteks hanya bila dipilih):"),
            );
            for body_line in sanitize(&skill.body).split('\n') {
                crate::output::line(&format!("  {body_line}"));
            }
            if skill.body_truncated {
                crate::output::line(&state.theme.dim("  [... isi dipotong pada batas ukuran]"));
            }
        }
        Some(other) => {
            crate::output::error_line(&format!(
                "Perintah skill tidak dikenal: {} (gunakan /skill, /skill use <nama>, /skill show <nama>, /skill clear)",
                sanitize(other)
            ));
        }
    }
}

fn handle_effort(state: &mut Session, line: &str) {
    let requested = line.split_whitespace().nth(1).map(str::to_string);

    let Some(requested) = requested else {
        crate::output::line(&state.theme.bold("Effort agent"));
        for level in EFFORT_LEVELS {
            let marker = if level == state.effort {
                state.theme.paint(Color::Success, "*")
            } else {
                " ".to_string()
            };
            crate::output::line(&format!(
                "  {marker} {}{}",
                level.as_str(),
                if level == state.effort {
                    " (aktif)"
                } else {
                    ""
                }
            ));
        }
        crate::output::line(&state.theme.dim("Ubah: /effort low|medium|high|max"));
        return;
    };

    let Some(level) = EffortLevel::parse(&requested) else {
        crate::output::error_line(&format!(
            "{}: {} (pakai low, medium, high, max)",
            state.theme.paint(Color::Error, "Effort tidak dikenal"),
            sanitize(&requested)
        ));
        return;
    };

    state.effort = level;
    crate::output::line(&format!(
        "{}: {}{}",
        state.theme.paint(Color::Success, "Effort"),
        level.as_str(),
        state.theme.dim(" (berlaku pada instruksi berikutnya)")
    ));
}

fn handle_mode(state: &mut Session, line: &str) {
    let requested = line.split_whitespace().nth(1).map(str::to_string);

    let Some(requested) = requested else {
        crate::output::line(&state.theme.bold("Mode agent"));
        for mode in [AgentMode::Build, AgentMode::Plan] {
            let marker = if mode == state.mode {
                state.theme.paint(Color::Success, "*")
            } else {
                " ".to_string()
            };
            let note = if mode == AgentMode::Plan {
                "hanya membaca; tool yang mengubah file ditolak"
            } else {
                "boleh menulis file"
            };
            crate::output::line(&format!(
                "  {marker} {:<6} {}",
                mode.as_str(),
                state.theme.dim(note)
            ));
        }
        crate::output::line(&state.theme.dim("Ubah: /mode build | /mode plan"));
        return;
    };

    let Some(mode) = AgentMode::parse(&requested) else {
        crate::output::error_line(&format!(
            "{}: {} (pakai build atau plan)",
            state.theme.paint(Color::Error, "Mode tidak dikenal"),
            sanitize(&requested)
        ));
        return;
    };

    state.mode = mode;
    crate::output::line(&format!(
        "{}: {}{}",
        state.theme.paint(Color::Success, "Mode"),
        mode.as_str(),
        if mode == AgentMode::Plan {
            state
                .theme
                .dim(" (create/edit/delete/shell/git-write ditolak)")
        } else {
            String::new()
        }
    ));
}

fn handle_auto(state: &mut Session, line: &str) {
    let requested = line.split_whitespace().nth(1).map(str::to_string);

    let Some(requested) = requested else {
        crate::output::line(&format!(
            "{}: {}{}",
            state.theme.bold("Approval otomatis"),
            if state.auto_approve {
                "aktif"
            } else {
                "nonaktif"
            },
            state.theme.dim(" · ubah: /auto on | /auto off")
        ));
        return;
    };

    let enabled = match requested.to_lowercase().as_str() {
        "on" | "ya" | "yes" | "true" => true,
        "off" | "tidak" | "no" | "false" => false,
        other => {
            crate::output::error_line(&format!(
                "{}: {} (pakai on atau off)",
                state.theme.paint(Color::Error, "Nilai tidak dikenal"),
                sanitize(other)
            ));
            return;
        }
    };

    state.auto_approve = enabled;
    if enabled {
        crate::output::line(&state.theme.paint(
            Color::Warning,
            "Approval otomatis aktif: shell dan git-write di dalam workspace langsung dijalankan tanpa bertanya.",
        ));
        crate::output::line(&state.theme.dim(
            "  Path dipaksa relatif ke workspace; hapus file, tool eksternal, dan secret tetap butuh persetujuan/ditolak.",
        ));
    } else {
        crate::output::line(&format!(
            "{}: nonaktif{}",
            state.theme.paint(Color::Success, "Approval otomatis"),
            state.theme.dim(" (aksi berisiko kembali bertanya)")
        ));
    }
}

fn handle_agent(state: &mut Session, line: &str) {
    let requested = line.split_whitespace().nth(1).map(str::to_string);

    let Some(requested) = requested else {
        crate::output::line(&state.theme.bold("Agent tersedia"));
        for role in crate::ui::sidebar::AGENT_ROLES
            .iter()
            .filter_map(|role| AgentRole::parse(role))
        {
            let marker = if role == state.agent {
                state.theme.paint(Color::Success, "*")
            } else {
                " ".to_string()
            };
            crate::output::line(&format!(
                "  {marker} {:<9} {}",
                role.as_str(),
                state.theme.dim(role.description())
            ));
        }
        crate::output::line(&state.theme.dim("Ubah: /agent <nama>"));
        return;
    };

    let Some(role) = AgentRole::parse(&requested) else {
        crate::output::error_line(&format!(
            "{}: {} (pakai build, plan, lead, explorer, reviewer, editor)",
            state.theme.paint(Color::Error, "Agent tidak dikenal"),
            sanitize(&requested)
        ));
        return;
    };

    state.agent = role;

    // Agent yang hanya membaca memaksa mode plan supaya tidak ada tool yang
    // bisa menulis hanya karena pergantian agent.
    if is_read_only_agent(role) {
        state.mode = AgentMode::Plan;
    } else if role == AgentRole::Build {
        state.mode = AgentMode::Build;
    }

    crate::output::line(&format!(
        "{}: {}{}",
        state.theme.paint(Color::Success, "Agent"),
        role.as_str(),
        state.theme.dim(&format!(" · {}", role.description()))
    ));
    if state.mode == AgentMode::Plan {
        crate::output::line(
            &state
                .theme
                .paint(Color::Warning, "Mode plan aktif: file tidak akan diubah."),
        );
    }
    if let Some(profile) = role.profile() {
        crate::output::line(
            &state
                .theme
                .dim(&format!("Delegasi memakai profil subagent \"{profile}\".")),
        );
    }
}

fn handle_sidebar(state: &mut Session, line: &str) {
    if let Some(requested) = line.split_whitespace().nth(1) {
        let Some(page) = SidebarPage::parse(requested) else {
            crate::output::error_line(&format!(
                "{}: {} (pakai {})",
                state.theme.paint(Color::Error, "Halaman tidak dikenal"),
                sanitize(requested),
                SIDEBAR_PAGES.join(", ")
            ));
            return;
        };
        state.sidebar = page;
    }

    if state.tui.is_some() {
        state.refresh_tui();
        let (page, note) = match state.sidebar {
            SidebarPage::Sessions => ("sessions", "sesi · mode/effort/model dan daftar sesi"),
            SidebarPage::Agents => ("agents", "agent · peran aktif dan tugas subagent"),
        };
        crate::output::line(&state.theme.dim(&format!(
            "Sidebar: {page} ({note}) · /sidebar sessions|agents"
        )));
        return;
    }

    let active_id = state
        .session
        .lock()
        .map(|session| session.id.clone())
        .unwrap_or_default();

    let sessions = state
        .store
        .list()
        .into_iter()
        .take(12)
        .map(|entry| SidebarSession {
            active: entry.id == active_id,
            id: entry.id,
            event_count: entry.event_count as u64,
        })
        .collect::<Vec<_>>();

    let tasks = state
        .board
        .lock()
        .map(|board| {
            board
                .list()
                .into_iter()
                .map(|task| SidebarTask {
                    agent: task.agent,
                    objective: task.objective,
                })
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();

    let model = state
        .active
        .as_ref()
        .map(|active| format!("{}/{}", active.provider_id, active.model_id));

    let lines = render_sidebar(
        state.sidebar,
        &sessions,
        &crate::ui::sidebar::SidebarSettings {
            mode: state.mode.as_str().to_string(),
            effort: state.effort.as_str().to_string(),
            model,
            workspace: state.workspace.to_string_lossy().to_string(),
        },
        state.agent,
        state.columns.min(34),
        &tasks,
    );

    for line in lines {
        crate::output::line(&line);
    }
    crate::output::line(
        &state
            .theme
            .dim("Halaman: /sidebar sessions | /sidebar agents"),
    );
}

fn handle_attach(state: &mut Session, line: &str) {
    let mut parts = line.split_whitespace();
    let command = parts.next().unwrap_or("");
    let argument = parts.collect::<Vec<_>>().join(" ");

    if command == "/attach" && argument.is_empty() {
        if state.attachments.is_empty() {
            crate::output::line(&state.theme.dim("Belum ada lampiran."));
        } else {
            crate::output::line(&state.theme.bold("Lampiran menunggu instruksi"));
            for item in &state.attachments {
                crate::output::line(&format!(
                    "  {} {}",
                    sanitize(&item.name),
                    state
                        .theme
                        .dim(&format!("({}, {})", item.mime, format_bytes(item.bytes)))
                ));
            }
        }
        crate::output::line(
            &state
                .theme
                .dim("Tambah: /attach <file> · Hapus: /attach clear [nama] · Semua: /attach clear"),
        );
        return;
    }

    if argument == "clear" || argument.starts_with("clear ") {
        let target = argument.trim_start_matches("clear").trim();
        if target.is_empty() {
            state.attachments.clear();
            crate::output::line(&state.theme.dim("Semua lampiran dihapus."));
            return;
        }

        let before = state.attachments.len();
        state.attachments.retain(|item| item.name != target);
        crate::output::line(&state.theme.dim(&if before == state.attachments.len() {
            format!("Tidak ada lampiran bernama {}.", sanitize(target))
        } else {
            format!("Lampiran dihapus: {}", sanitize(target))
        }));
        return;
    }

    match inspect_attachment(&argument, &state.workspace) {
        Err(error) => {
            crate::output::error_line(&state.theme.paint(Color::Error, &sanitize(&error)))
        }
        Ok(attachment) => {
            if state
                .attachments
                .iter()
                .any(|item| item.path == attachment.path)
            {
                crate::output::line(
                    &state
                        .theme
                        .dim(&format!("Sudah terlampir: {}", sanitize(&argument))),
                );
                return;
            }

            crate::output::line(&format!(
                "{}: {} {}",
                state.theme.paint(Color::Success, "Lampiran"),
                sanitize(&attachment.name),
                state.theme.dim(&format!(
                    "{}, {}",
                    attachment.mime,
                    format_bytes(attachment.bytes)
                ))
            ));
            state.attachments.push(attachment);
        }
    }
}

fn print_sessions(state: &Session) {
    let entries = state.store.list();
    if entries.is_empty() {
        crate::output::line(&state.theme.dim("Belum ada sesi tersimpan."));
        return;
    }

    let active_id = state
        .session
        .lock()
        .map(|session| session.id.clone())
        .unwrap_or_default();

    crate::output::line(
        &state
            .theme
            .bold(&format!("Sesi tersimpan ({})", entries.len())),
    );
    for entry in entries.iter().take(15) {
        let marker = if entry.id == active_id {
            state.theme.paint(Color::Success, "*")
        } else {
            " ".to_string()
        };
        crate::output::line(&format!(
            "  {marker} {}  {}",
            sanitize(&entry.id),
            state.theme.dim(&format!(
                "{} event · {}",
                entry.event_count, entry.created_at
            ))
        ));
    }
    if entries.len() > 15 {
        crate::output::line(
            &state
                .theme
                .dim(&format!("  … {} sesi lain", entries.len() - 15)),
        );
    }
    crate::output::line(&state.theme.dim("Lanjutkan: velanawa --resume <id>"));
}

fn print_active_model(state: &Session) {
    let Some(active) = &state.active else {
        crate::output::line(
            &state
                .theme
                .dim("Belum ada run; model aktif belum di-resolve."),
        );
        return;
    };

    crate::output::line(&state.theme.bold("Model aktif"));
    crate::output::line(&format!(
        "  {}/{}",
        sanitize(&active.provider_id),
        sanitize(&active.model_id)
    ));

    let fallback = fallback_candidates(&state.paths, active);
    if fallback.is_empty() {
        crate::output::line(&state.theme.dim(
            "  fallback: (tidak ada; tambahkan dengan \"velanawa model fallback add <provider>/<model>\")",
        ));
        return;
    }

    crate::output::line(&state.theme.bold("Fallback"));
    for entry in fallback {
        crate::output::line(&format!(
            "  {}/{}",
            sanitize(&entry.provider_id),
            sanitize(&entry.model_id)
        ));
    }
}

fn print_preset_list(state: &Session) {
    crate::output::line(&state.theme.bold("Endpoint tersedia"));
    for preset in presets::PRESETS {
        let secret = if preset.env.is_empty() {
            "tanpa auth".to_string()
        } else if std::env::var(preset.env).unwrap_or_default().is_empty() {
            format!("{} (belum diset)", preset.env)
        } else {
            preset.env.to_string()
        };
        let protocol = match preset.protocol {
            Protocol::OpenAiChat => "openai-chat",
            Protocol::AnthropicMessages => "anthropic-messages",
        };
        crate::output::line(&format!(
            "  {:<11} {:<28} {}",
            preset.id,
            preset.name,
            state.theme.dim(&format!("{protocol} · {secret}"))
        ));
    }
    crate::output::line("");
    crate::output::line(&state.theme.dim("Hubungkan: /connect <nama>"));
    crate::output::line(
        &state
            .theme
            .dim("Endpoint lain: /connect custom <id> <protokol> <base-url> [NAMA_VARIABEL]"),
    );
}

/// `/connect`: mendaftarkan preset atau endpoint kustom, lalu discovery model.
fn handle_connect(state: &mut Session, line: &str) {
    let tokens: Vec<&str> = line.split_whitespace().collect();
    let Some(target) = tokens.get(1) else {
        print_preset_list(state);
        return;
    };

    if target.eq_ignore_ascii_case("custom") {
        let (Some(id), Some(protocol), Some(base_url)) =
            (tokens.get(2), tokens.get(3), tokens.get(4))
        else {
            crate::output::error_line(
                "Pemakaian: /connect custom <id> <openai-chat|anthropic-messages> <base-url> [NAMA_VARIABEL]",
            );
            return;
        };

        let Some(protocol) = Protocol::parse(protocol) else {
            crate::output::error_line(&format!(
                "Protokol tidak dikenal: {} (pakai openai-chat atau anthropic-messages)",
                sanitize(protocol)
            ));
            return;
        };

        let insecure = base_url.to_lowercase().starts_with("http://localhost")
            || base_url.to_lowercase().starts_with("http://127.")
            || base_url.to_lowercase().starts_with("http://[::1]");

        finish_connect(
            state,
            id,
            id,
            protocol,
            base_url,
            tokens.get(5).copied().unwrap_or(""),
            insecure,
            tokens.get(5).copied(),
        );
        return;
    }

    let Some(preset) = presets::find(target) else {
        crate::output::error_line(&format!("Endpoint tidak dikenal: {}", sanitize(target)));
        print_preset_list(state);
        return;
    };

    finish_connect(
        state,
        preset.id,
        preset.name,
        preset.protocol,
        preset.base_url,
        preset.env,
        preset.allow_insecure_http,
        tokens.get(2).copied(),
    );
}

#[allow(clippy::too_many_arguments)]
fn finish_connect(
    state: &mut Session,
    id: &str,
    name: &str,
    protocol: Protocol,
    base_url: &str,
    env_name: &str,
    allow_insecure_http: bool,
    env_override: Option<&str>,
) {
    let env_name = env_override.unwrap_or(env_name).to_string();

    let mut registry = match Registry::load(ConfigStore::new(&state.paths.config_dir)) {
        Ok(registry) => registry,
        Err(error) => {
            crate::output::error_line(&format!(
                "{}: {}",
                state.theme.paint(Color::Error, "Koneksi gagal"),
                sanitize(&error.message)
            ));
            return;
        }
    };

    if registry.find(id).is_some() {
        crate::output::error_line(&format!(
            "{}: Provider \"{id}\" sudah terdaftar. Hapus dulu: velanawa provider remove {id}",
            state.theme.paint(Color::Error, "Koneksi gagal")
        ));
        return;
    }

    let provider = crate::config::ProviderConfig {
        id: id.to_string(),
        name: name.to_string(),
        protocol,
        base_url: base_url.to_string(),
        api_key_ref: if env_name.is_empty() {
            String::new()
        } else {
            format!("env:{env_name}")
        },
        headers: Default::default(),
        timeout_ms: 30_000,
        models: Vec::new(),
        enabled: true,
        allow_insecure_http,
        // Endpoint kustom di localhost tetap diizinkan; host publik tidak.
        allow_private_network: allow_insecure_http,
    };

    let stored = match registry.add(provider) {
        Ok(provider) => provider,
        Err(error) => {
            crate::output::error_line(&format!(
                "{}: {}",
                state.theme.paint(Color::Error, "Koneksi gagal"),
                sanitize(&error.message)
            ));
            return;
        }
    };

    // Discovery model bersifat opsional; provider tetap bisa dipakai manual.
    let models = AdapterContext::from_provider(&stored).ok().map(|context| {
        block_on(async {
            match Adapter::for_protocol(stored.protocol) {
                Adapter::OpenAi => crate::provider::openai::list_models(&context).await,
                Adapter::Anthropic => crate::provider::anthropic::list_models(&context).await,
            }
        })
    });

    let listed = models
        .as_ref()
        .and_then(|result| result.as_ref().ok())
        .cloned()
        .flatten();
    let found = models.and_then(Result::ok).flatten().unwrap_or_default();
    for model in &found {
        let _ = registry.add_model(&stored.id, model.clone());
    }

    let mut default_model = None;
    if registry.config().default_model.is_none() {
        if let Some(first) = found.first().or_else(|| stored.models.first()) {
            let _ = registry.set_default_model(&stored.id, &first.id);
            default_model = Some(format!("{}/{}", stored.id, first.id));
        }
    }
    if default_model.is_none() {
        default_model = registry
            .config()
            .default_model
            .as_ref()
            .map(|model| format!("{}/{}", model.provider_id, model.model_id));
    }

    crate::output::line(&format!(
        "{}: {} ({})",
        state.theme.paint(Color::Success, "Terhubung"),
        sanitize(&stored.name),
        sanitize(&stored.base_url)
    ));
    if listed.is_none() {
        crate::output::line(&state.theme.dim(
            "  daftar model tidak tersedia; pilih manual dengan /connect atau \"velanawa model use\".",
        ));
    } else {
        crate::output::line(&format!("  model ditemukan: {}", found.len()));
    }
    if let Some(default) = &default_model {
        crate::output::line(&format!("  model default: {}", sanitize(default)));
    }

    if env_name.is_empty() {
        crate::output::line(&state.theme.dim("  autentikasi: tidak ada (endpoint lokal)"));
    } else if std::env::var(&env_name)
        .unwrap_or_default()
        .trim()
        .is_empty()
    {
        crate::output::line(
            &state
                .theme
                .paint(Color::Warning, &format!("  {env_name} belum diset.")),
        );
        crate::output::line(
            &state
                .theme
                .dim("Tempel API key lalu Enter (hanya di memory sesi ini):"),
        );
        let pasted = state.read_line().unwrap_or_default().trim().to_string();
        if pasted.is_empty() {
            crate::output::line(&state.theme.dim(&format!(
                "Lewati. Set {env_name} lalu jalankan ulang velanawa."
            )));
        } else {
            // Hanya hidup di proses ini; tidak pernah ditulis ke disk.
            std::env::set_var(&env_name, pasted);
            crate::output::line(
                &state
                    .theme
                    .dim("  key diterima untuk sesi ini (tidak ditulis ke disk)."),
            );
        }
    } else {
        crate::output::line(
            &state
                .theme
                .dim(&format!("  autentikasi: {env_name} (siap)")),
        );
    }

    // Nama model hanya ditanyakan bila belum ada default (paritas Node).
    if default_model.is_none() {
        crate::output::line(&state.theme.bold("Nama model"));
        if found.is_empty() {
            crate::output::line(
                &state
                    .theme
                    .dim("  endpoint tidak mengembalikan daftar model"),
            );
        } else {
            crate::output::line(&state.theme.dim(&format!(
                "  tersedia: {}",
                found
                    .iter()
                    .map(|model| model.id.clone())
                    .collect::<Vec<_>>()
                    .join(", ")
            )));
        }
        crate::output::line(
            &state
                .theme
                .dim("Ketik nama model lalu Enter (kosongkan untuk lewati):"),
        );

        let name = state.read_line().unwrap_or_default().trim().to_string();
        if name.is_empty() {
            crate::output::line(
                &state
                    .theme
                    .dim("Dilewati. Atur nanti: velanawa model use <provider>/<model>"),
            );
        } else {
            match registry.set_default_model(&stored.id, &name) {
                Ok(()) => crate::output::line(&format!(
                    "{}: {}/{}",
                    state.theme.paint(Color::Success, "Model default"),
                    sanitize(&stored.id),
                    sanitize(&name)
                )),
                Err(error) => crate::output::error_line(&format!(
                    "{}: {}",
                    state.theme.paint(Color::Error, "Model gagal disimpan"),
                    sanitize(&error.message)
                )),
            }
        }
    }

    state.summary = ProviderSummary::load(&state.paths.config_dir);
    state.active = resolve_active(&state.paths).ok();
}

/// Menjalankan satu instruksi lewat agent runtime.
fn run_instruction(state: &mut Session, line: &str) {
    let active = match resolve_active(&state.paths) {
        Ok(active) => active,
        Err(message) => {
            crate::output::line(&state.theme.paint(
                Color::Warning,
                &format!("Agent belum bisa dijalankan: {}", sanitize(&message)),
            ));
            return;
        }
    };

    let instruction = if state.attachments.is_empty() {
        line.to_string()
    } else {
        format!("{line}\n\n{}", render_attachments(&state.attachments))
    };

    if let Ok(mut session) = state.session.lock() {
        session.set_active_model(&active.provider_id, &active.model_id);
    }

    // Tool MCP selalu permission `external`; default policy menolak, jadi
    // sesi ini menaikkannya menjadi `ask` agar setiap panggilan disetujui.
    let mut overrides: Vec<(ToolPermission, PolicyAction)> = Vec::new();
    let has_mcp_tools = state
        .mcp
        .as_ref()
        .map(McpManager::has_tools)
        .unwrap_or(false);
    if has_mcp_tools {
        overrides.push((ToolPermission::External, PolicyAction::Ask));
    }
    if state.mode == AgentMode::Plan {
        overrides.extend(PLAN_MODE_POLICY);
    } else if state.auto_approve {
        // Mode auto: aksi yang tetap terkurung di dalam workspace disetujui
        // tanpa prompt. Path sudah dipaksa berada di workspace oleh
        // Workspace::resolve; External/Secret tetap memakai policy default.
        overrides.extend(auto_policy_overrides());
    }
    let policy = PolicyEngine::with_overrides(&overrides);

    crate::output::line(&state.theme.dim(&format!(
        "{}/{} · {} · effort {}",
        active.provider_id,
        active.model_id,
        state.mode.as_str(),
        state.effort.as_str()
    )));
    if state.mode == AgentMode::Plan {
        crate::output::line(&state.theme.paint(
            Color::Warning,
            "Mode plan: file tidak akan diubah; hanya baca dan analisis.",
        ));
    }

    let selected: Vec<SkillPromptEntry> = state
        .selected_skills
        .iter()
        .filter_map(|name| state.skills.skills.iter().find(|skill| &skill.name == name))
        .map(skill_prompt_entry)
        .collect();

    if !selected.is_empty() {
        crate::output::line(&state.theme.dim(&format!(
            "skill aktif: {}",
            selected
                .iter()
                .map(|skill| format!(
                    "{} [{}]",
                    sanitize(&skill.name),
                    match (skill.source, skill.trust) {
                        (_, crate::agent::context::SkillTrust::Trusted) => "tepercaya",
                        _ => "tidak tepercaya",
                    }
                ))
                .collect::<Vec<_>>()
                .join(", ")
        )));
    }

    if has_mcp_tools {
        crate::output::line(&state.theme.dim(
            "tool MCP eksternal tersedia: setiap panggilan wajib disetujui pengguna; skill tidak dapat menonaktifkan approval.",
        ));
    }

    let interactive = state.interactive;
    let tui = state.tui.clone();
    // Pada TUI, indikator tidak menulis langsung ke stderr/stdout: status kerja
    // dan output tool digambar di dalam layout layar penuh. Output command
    // dialirkan ke baris tool yang sedang berjalan supaya tetap terlihat hidup.
    let working = WorkingIndicator::new(interactive && tui.is_none());
    let mirror = Arc::new(Mutex::new(StreamMirror::new(interactive && tui.is_none())));
    let stream_sink: Option<OutputSink> = if let Some(tui) = &tui {
        let tui = tui.clone();
        Some(Arc::new(move |chunk: &str| tui.tool_chunk(chunk)))
    } else if interactive {
        let mirror = Arc::clone(&mirror);
        Some(Arc::new(move |chunk: &str| {
            if let Ok(mut mirror) = mirror.lock() {
                mirror.push(chunk);
            }
        }))
    } else {
        None
    };
    // Output command yang menggantung ditutup sebelum baris status berikutnya.
    let flush_stream = || {
        if let Ok(mut mirror) = mirror.lock() {
            mirror.flush();
        }
    };

    // Approval membaca dari pembaca baris yang sama dengan prompt utama.
    let approval_input: Arc<Mutex<Option<Input>>> = Arc::new(Mutex::new(state.lines.take()));
    let read_line: crate::ui::approval::LineSource = {
        let approval_input = Arc::clone(&approval_input);
        Arc::new(move || {
            let mut guard = approval_input.lock().ok()?;
            let input = guard.as_mut()?;
            match input.read_line("") {
                InputEvent::Line(line) => Some(line),
                _ => None,
            }
        })
    };
    let approve = build_approval_handler(&state.theme, state.stdin_is_tty, read_line);

    let system = format!(
        "Workspace: {}\nAgent: {} ({}).\n{}\
         Semua path tool relatif terhadap workspace. Baca file sebelum mengedit; \
         gunakan edit_file dengan konteks tepat dan tinjau diff yang dihasilkan. \
         Shell: utamakan command + args terpisah; shell:true hanya bila perlu. \
         Git tersedia read-only (git_status/git_diff/git_log/git_show). \
         Untuk tugas multi-langkah gunakan plan_create/plan_update; \
         catat verifikasi nyata dengan verify_record dan susun laporan dengan final_report.{}",
        state.workspace.to_string_lossy(),
        state.agent.as_str(),
        state.agent.description(),
        delegation_hint(state.agent)
            .map(|hint| format!("{hint}\n"))
            .unwrap_or_default(),
        if has_mcp_tools {
            " Tool MCP berawalan mcp_ adalah eksternal dan tidak tepercaya; setiap pemanggilan memerlukan approval pengguna dan tidak dapat melewati policy."
        } else {
            ""
        }
    );

    let fallback = fallback_candidates(&state.paths, &active);
    let mut options = AgentRunOptions::new(
        // Provider config lengkap dipakai agar adapter punya semua field.
        match Registry::load(ConfigStore::new(&state.paths.config_dir))
            .ok()
            .and_then(|registry| registry.find(&active.provider_id).cloned())
        {
            Some(provider) => provider,
            None => {
                crate::output::error_line(&state.theme.paint(
                    Color::Error,
                    "Provider aktif tidak ditemukan; jalankan velanawa model use.",
                ));
                return;
            }
        },
        active.model_id.clone(),
        state.workspace.clone(),
    );
    options.adapter = active.adapter;
    options.context = active.context.clone();
    options.tools = state.tools.duplicate();
    options.policy = policy;
    options.approve = Some(approve);
    options.budget = state.effort.budget();
    options.skills = selected;
    options.system = Some(system);
    options.fallback = fallback;
    options.session = Some(Arc::clone(&state.session));
    options.output_sink = stream_sink;
    options.project_instructions = true;

    // Subagent memakai provider aktif yang sama dan registry tool yang sama.
    if let Some(provider) = Registry::load(ConfigStore::new(&state.paths.config_dir))
        .ok()
        .and_then(|registry| registry.find(&active.provider_id).cloned())
    {
        if let Ok(context) = AdapterContext::from_provider(&provider) {
            let model = provider
                .models
                .first()
                .map(|model| model.id.clone())
                .unwrap_or_else(|| active.model_id.clone());
            let host = SubagentHost {
                options: AgentRunOptions::new(provider, model, state.workspace.clone()),
                tools: Arc::new(state.tools.duplicate()),
                board: Some(Arc::clone(&state.board)),
                stream: None,
            };
            let tool = create_subagent_tool(Arc::new(SubagentHost {
                options: host.options,
                tools: host.tools,
                board: host.board,
                stream: host.stream,
            }));
            let _ = options.tools.register(tool);
            // Provider aktif juga dipakai untuk subagent.
            let _ = context;
        }
    }

    if let Some(tui) = &tui {
        tui.set_working(Some(format!(
            "{} {} · berpikir",
            icon_for(state.agent.as_str()),
            state.agent.as_str()
        )));
    } else {
        working.start(state.agent.as_str(), "berpikir");
    }

    let (cancel_tx, mut cancel_rx) = tokio::sync::watch::channel(false);
    state
        .cancel
        .store(false, std::sync::atomic::Ordering::Relaxed);

    let mut printed = false;
    let mut stop_reason: Option<AgentStopReason> = None;
    let mut iterations = 0u32;
    let mut usage: Option<UsageSummary> = None;

    let result =
        block_on(async {
            crate::agent::loop_::run_agent(&instruction, options, &mut cancel_rx, &mut |event| {
                match event {
                    AgentEvent::TextDelta { text } => {
                        if let Some(tui) = &tui {
                            tui.assistant_delta(&text);
                            tui.set_working(Some(format!(
                                "{} {} · menulis",
                                icon_for(state.agent.as_str()),
                                state.agent.as_str()
                            )));
                        } else {
                            working.stop();
                            flush_stream();
                            printed = true;
                            crate::output::raw(&sanitize(&text));
                        }
                    }
                    AgentEvent::ToolCallStart { id, name } => {
                        if let Some(tui) = &tui {
                            tui.tool_start(&id, &name);
                            tui.set_working(Some(format!(
                                "{} {} · {}",
                                icon_for(state.agent.as_str()),
                                state.agent.as_str(),
                                if name == "subagent_run" {
                                    "mendelegasikan"
                                } else {
                                    "bekerja"
                                }
                            )));
                        } else {
                            working.stop();
                            flush_stream();
                            if printed {
                                crate::output::line("");
                                printed = false;
                            }
                            if name != "subagent_run" {
                                crate::output::error_line(
                                    &state.theme.dim(&format!("tool: {}", sanitize(&name))),
                                );
                            }
                            working.start(
                                state.agent.as_str(),
                                if name == "subagent_run" {
                                    "mendelegasikan"
                                } else {
                                    "bekerja"
                                },
                            );
                        }
                    }
                    AgentEvent::ToolCall {
                        id,
                        name,
                        arguments,
                    } => {
                        if let Some(tui) = &tui {
                            if name == "subagent_run" {
                                tui.tool_dispatch(
                                    &id,
                                    &describe_dispatch(state.agent.as_str(), &arguments),
                                );
                            }
                        } else if name == "subagent_run" {
                            working.stop();
                            if printed {
                                crate::output::line("");
                                printed = false;
                            }
                            crate::output::error_line(
                                &state
                                    .theme
                                    .dim(&describe_dispatch(state.agent.as_str(), &arguments)),
                            );
                        }
                    }
                    AgentEvent::ToolResult(result) => {
                        if let Some(tui) = &tui {
                            tui.tool_result(&result);
                            tui.set_working(Some(format!(
                                "{} {} · berpikir",
                                icon_for(state.agent.as_str()),
                                state.agent.as_str()
                            )));
                        } else {
                            working.stop();
                            flush_stream();
                            if printed {
                                crate::output::line("");
                                printed = false;
                            }

                            if result.ok {
                                crate::output::error_line(&state.theme.dim(&format!(
                                    "✓ {} ({} ms)",
                                    result.name, result.duration_ms
                                )));
                            } else {
                                let code = result
                                    .error
                                    .as_ref()
                                    .map(|error| {
                                        error.detail_code.as_deref().unwrap_or(error.code.as_str())
                                    })
                                    .unwrap_or("gagal");
                                crate::output::error_line(&state.theme.paint(
                                    Color::Warning,
                                    &format!("✗ {}: {}", result.name, code),
                                ));
                                if !result.output.trim().is_empty() {
                                    crate::output::error_line(&sanitize(&result.output));
                                } else if let Some(error) = &result.error {
                                    crate::output::error_line(&sanitize(&error.message));
                                }
                            }

                            let is_diff_tool = ["create_file", "edit_file", "apply_patch"]
                                .contains(&result.name.as_str());
                            if result.ok && is_diff_tool && result.output.contains("--- ") {
                                for line in result.output.split('\n') {
                                    crate::output::error_line(&sanitize(line));
                                }
                            }

                            if result.ok
                                && (result.name == "run_shell" || result.name == "final_report")
                            {
                                for line in result.output.split('\n') {
                                    crate::output::error_line(&sanitize(line));
                                }
                            }
                        }
                    }
                    AgentEvent::Notice { level, message } => {
                        if let Some(tui) = &tui {
                            tui.notice(level, &message);
                        } else {
                            if printed {
                                crate::output::line("");
                                printed = false;
                            }
                            let label = match level {
                                NoticeLevel::Warning => "warning",
                                NoticeLevel::Info => "info",
                            };
                            crate::output::error_line(
                                &state.theme.dim(&format!("{label}: {}", sanitize(&message))),
                            );
                        }
                    }
                    AgentEvent::Completed {
                        stop_reason: reason,
                        iterations: turns,
                        input_tokens,
                        output_tokens,
                        error,
                        ..
                    } => {
                        stop_reason = Some(reason);
                        iterations = turns;
                        usage = Some(UsageSummary {
                            input_tokens,
                            output_tokens,
                        });
                        if let Some(error) = error {
                            if let Some(tui) = &tui {
                                tui.push_error(&format!(
                                    "{}: {}",
                                    error.category,
                                    sanitize(&error.message)
                                ));
                            } else {
                                crate::output::error_line(&state.theme.paint(
                                    Color::Error,
                                    &format!("{}: {}", error.category, sanitize(&error.message)),
                                ));
                            }
                        }
                    }
                    _ => {}
                }
            })
            .await
        });

    working.stop();
    flush_stream();
    let _ = cancel_tx.send(false);

    if let Ok(mut guard) = approval_input.lock() {
        state.lines = guard.take();
    }

    if let Some(tui) = &tui {
        tui.finish_assistant();
        tui.set_working(None);
    }

    match result {
        Ok(()) => {}
        Err(error) => {
            if let Some(tui) = &tui {
                tui.push_error(&format!("Error: {}", sanitize(&error.message)));
                tui.finish_output();
                state.refresh_tui();
            } else {
                if printed {
                    crate::output::line("");
                }
                crate::output::error_line(&format!(
                    "{}: {}",
                    state.theme.paint(Color::Error, "Error"),
                    sanitize(&error.message)
                ));
            }
            return;
        }
    }

    if printed {
        crate::output::line("");
    }

    // Lampiran terpakai sekali: instruksi berikutnya mulai dari daftar kosong.
    state.attachments.clear();

    if let Some(tui) = &tui {
        let meta = tui_stop_meta(stop_reason, iterations, usage);
        let warning = matches!(stop_reason, Some(reason) if reason != AgentStopReason::Completed);
        tui.push_meta(&meta, warning);
        tui.finish_output();
    } else {
        match stop_reason {
            Some(AgentStopReason::Completed) => crate::output::line(&state.theme.dim("selesai")),
            Some(reason) => crate::output::line(
                &state
                    .theme
                    .paint(Color::Warning, &format!("berhenti: {}", reason.as_str())),
            ),
            None => {}
        }
        if stop_reason == Some(AgentStopReason::Completed) {
            crate::output::line(&state.theme.dim(&format!("{iterations} turn")));
        }

        crate::output::line(&state.theme.dim(&format_usage(usage)));
    }

    let session = state.session.lock().map(|session| session.clone());
    if let Ok(session) = session {
        if let Err(error) = state.store.save_meta(&session) {
            crate::output::error_line(&state.theme.paint(
                Color::Warning,
                &format!("Session tidak tersimpan: {}", sanitize(&error.message)),
            ));
        }
    }

    state.active = Some(active);
    state.refresh_tui();
}

/// Ringkasan akhir run untuk baris meta di kolom chat TUI.
fn tui_stop_meta(
    stop_reason: Option<AgentStopReason>,
    iterations: u32,
    usage: Option<UsageSummary>,
) -> String {
    let mut parts: Vec<String> = Vec::new();
    match stop_reason {
        Some(AgentStopReason::Completed) => {
            parts.push("selesai".to_string());
            parts.push(format!("{iterations} turn"));
        }
        Some(reason) => parts.push(format!("berhenti: {}", reason.as_str())),
        None => {}
    }
    parts.push(format_usage(usage));
    parts.join(" · ")
}

/// Dipakai test untuk memastikan konstanta tetap sinkron dengan Node.
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn workspace_hilang_ditolak_sebelum_sesi_dimulai() {
        let missing = std::env::temp_dir().join("vlnw-tidak-ada-9f3a");
        assert!(ensure_workspace(&missing).is_err());
        assert!(ensure_workspace(&std::env::temp_dir()).is_ok());
    }

    #[test]
    fn perintah_lokal_sama_dengan_node() {
        let names: Vec<&str> = LOCAL_COMMANDS.iter().map(|(name, _)| *name).collect();
        for expected in [
            "/help",
            "/about",
            "/version",
            "/config",
            "/doctor",
            "/skill",
            "/mcp",
            "/model",
            "/effort",
            "/mode",
            "/agent",
            "/attach",
            "/detach",
            "/sidebar",
            "/sessions",
            "/connect",
            "/update",
            "/clear",
            "/exit",
        ] {
            assert!(names.contains(&expected), "{expected} hilang");
        }
    }

    #[test]
    fn header_pakai_default_saat_belum_ada_instruksi() {
        let summary = ProviderSummary {
            count: 1,
            default_label: Some("lokal/m1".into()),
            error: None,
        };
        assert_eq!(
            header_model_label(None, &summary).as_deref(),
            Some("lokal/m1")
        );
        assert_eq!(
            header_model_label(Some(("p", "m")), &summary).as_deref(),
            Some("p/m")
        );
    }

    #[test]
    fn notice_jujur_saat_belum_ada_model() {
        let summary = ProviderSummary {
            count: 1,
            default_label: None,
            error: None,
        };
        assert!(free_instruction_notice(&summary).contains("Belum ada model default"));
    }

    #[test]
    fn connect_preset_dikenal() {
        assert_eq!(
            presets::find("ollama").map(|preset| preset.id),
            Some("ollama")
        );
        assert!(presets::find("tidak-ada").is_none());
    }

    #[test]
    fn preset_dipilih_dari_env_yang_terisi() {
        let preset = preset_from_env(presets::PRESETS, |name| match name {
            "OPENAI_API_KEY" => Some("  ".into()),
            "ANTHROPIC_API_KEY" => Some("sk-ant".into()),
            _ => None,
        })
        .expect("harus memilih preset yang env-nya terisi");
        assert_eq!(preset.id, "claude");
    }

    #[test]
    fn preset_dilewati_tanpa_env() {
        assert!(preset_from_env(presets::PRESETS, |_| None).is_none());
    }

    #[test]
    fn mode_auto_tidak_membuka_secret_dan_external() {
        let engine = PolicyEngine::with_overrides(&auto_policy_overrides());
        assert_eq!(
            engine.evaluate(ToolPermission::Shell).action,
            PolicyAction::Allow
        );
        assert_eq!(
            engine.evaluate(ToolPermission::Secret).action,
            PolicyAction::Deny
        );
        assert_eq!(
            engine.evaluate(ToolPermission::External).action,
            PolicyAction::Deny
        );
        assert_eq!(
            engine.evaluate(ToolPermission::Delete).action,
            PolicyAction::Ask
        );
    }
}
