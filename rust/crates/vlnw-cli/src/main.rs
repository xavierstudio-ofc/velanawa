// © 2026 Velanawa · Dibuat oleh Xavier · MIT License · VLNW-XVR-20261214

//! Titik masuk biner Velanawa: parsing argumen, dispatch perintah, dan exit code.
//! Semua perintah CLI, sesi interaktif, MCP, skill, dan session ada di modul ini.

#[allow(dead_code)]
mod agent;
mod banner;
mod bridge;
mod commands;
mod config;
mod config_store;
mod db;
mod env_config;
mod errors;
mod history_cli;
mod identity;
mod interactive;
mod mcp;
mod mcp_cli;
mod migrate;
mod output;
mod paths;
mod provider;
mod provider_cli;
mod run_cli;
mod session_cli;
mod skill_cli;
mod skills;
mod terminal;
mod theme;
#[allow(dead_code)]
mod tools;
mod ui;
mod update;
mod version;

use std::process::ExitCode;

use clap::{Parser, Subcommand};

use theme::Theme;

#[derive(Parser, Debug)]
#[command(
    name = "velanawa",
    about = "Velanawa - AI coding agent untuk terminal",
    after_help = identity::COPYRIGHT_NOTICE,
    version = version::VERSION,
    disable_version_flag = true
)]
struct Cli {
    /// Direktori workspace (default: direktori saat ini).
    #[arg(value_name = "WORKSPACE")]
    workspace: Option<String>,

    /// Banner, versi, dan notice kepemilikan.
    #[arg(short = 'V', long = "version")]
    version: bool,

    /// Keluaran JSON stabil.
    #[arg(long, global = true)]
    json: bool,

    /// Lanjutkan session tersimpan.
    #[arg(long, value_name = "ID")]
    resume: Option<String>,

    /// Pilih skill untuk sesi ini (boleh diulang).
    #[arg(long, value_name = "NAME")]
    skill: Vec<String>,

    #[command(subcommand)]
    command: Option<Command>,
}

#[derive(Subcommand, Debug)]
enum Command {
    /// Sesi interaktif responsif (streaming, highlight kode, indikator tool/MCP).
    Chat,
    /// Eksekusi non-interaktif/automation menggunakan Deterministic State Router.
    Run {
        /// Tugas coding atau pekerjaan yang harus dijalankan.
        #[arg(value_name = "TASK")]
        task: String,
        /// Pilih model `<provider>/<model>`.
        #[arg(long, value_name = "SELECTOR")]
        model: Option<String>,
        /// ID sesi SQLite untuk melanjutkan konteks.
        #[arg(long, value_name = "ID")]
        session: Option<String>,
        /// Batas maksimum iterasi state router.
        #[arg(long = "max-iterations", value_name = "N")]
        max_iterations: Option<u32>,
        /// Izinkan eksekusi shell pada mode non-interaktif.
        #[arg(long = "allow-shell")]
        allow_shell: bool,
    },
    /// Manajemen riwayat chat persisten berbasis SQLite.
    History {
        #[command(subcommand)]
        command: HistoryCommand,
    },
    /// Kontrol adapter messaging terisolasi (telegram, discord, whatsapp).
    Bridge {
        /// Platform messaging: telegram, discord, atau whatsapp.
        #[arg(value_name = "PLATFORM")]
        platform: String,
        /// Aksi kontrol: start, stop, atau status.
        #[arg(value_name = "ACTION")]
        action: String,
    },
    /// Project baru wajib folder.
    New {
        #[arg(value_name = "FOLDER")]
        folder: String,
    },
    /// Identitas, versi, lisensi, dan lokasi data.
    About,
    /// Lokasi direktori konfigurasi/data/cache/log.
    Config,
    /// Periksa lingkungan dan direktori lokal.
    Doctor,
    /// Kelola endpoint provider.
    Provider {
        #[command(subcommand)]
        command: ProviderCommand,
    },
    /// Pilih model default dan lihat daftar model.
    Model {
        #[command(subcommand)]
        command: ModelCommand,
    },
    /// Kelola session tersimpan.
    Session {
        #[command(subcommand)]
        command: SessionCommand,
    },
    /// Skills tambahan: instruksi berlabel, bukan executable otomatis.
    Skill {
        #[command(subcommand)]
        command: SkillCommand,
    },
    /// Kelola server MCP.
    Mcp {
        #[command(subcommand)]
        command: McpCommand,
    },
}

#[derive(Subcommand, Debug)]
enum SkillCommand {
    /// Temukan dan validasi skill (project tidak tepercaya, user tepercaya).
    List {
        #[arg(value_name = "WORKSPACE")]
        workspace: Option<String>,
    },
    /// Tampilkan metadata, sumber/trust, dan isi satu skill.
    Show {
        #[arg(value_name = "NAME")]
        name: String,
        #[arg(value_name = "WORKSPACE")]
        workspace: Option<String>,
    },
}

#[derive(Subcommand, Debug)]
enum HistoryCommand {
    /// Daftar sesi riwayat chat dari SQLite.
    List {
        #[arg(long, default_value_t = 30)]
        limit: usize,
    },
    /// Buka dan tampilkan isi lengkap satu sesi.
    Open {
        #[arg(value_name = "ID")]
        id: String,
    },
    /// Lanjutkan sesi lama secara interaktif.
    Resume {
        #[arg(value_name = "ID")]
        id: String,
    },
    /// Cari kata kunci di judul maupun isi percakapan.
    Search {
        #[arg(value_name = "QUERY")]
        query: String,
        #[arg(long, default_value_t = 20)]
        limit: usize,
    },
    /// Hapus satu atau beberapa sesi sekaligus.
    Delete {
        #[arg(value_name = "ID", required = true)]
        ids: Vec<String>,
        /// Lewati konfirmasi interaktif.
        #[arg(short = 'y', long)]
        yes: bool,
    },
    /// Bersihkan seluruh riwayat chat SQLite.
    Clear {
        /// Lewati konfirmasi interaktif.
        #[arg(short = 'y', long)]
        yes: bool,
    },
}

#[derive(Subcommand, Debug)]
enum McpCommand {
    /// Tambahkan server MCP (stdio, sse, atau streamable-http).
    Add {
        #[arg(value_name = "ID")]
        id: String,
        /// Transport MCP: stdio, sse, atau streamable-http.
        #[arg(long, value_name = "TRANSPORT")]
        transport: Option<String>,
        /// Perintah executable untuk transport stdio.
        #[arg(long, value_name = "CMD")]
        command: Option<String>,
        /// URL endpoint untuk transport sse atau streamable-http.
        #[arg(long, value_name = "URL")]
        url: Option<String>,
        #[arg(long = "arg", value_name = "ARG")]
        arg: Vec<String>,
        #[arg(long = "env", value_name = "NAME=env:VAR")]
        env: Vec<String>,
        /// Header HTTP untuk sse/streamable-http (format Nama=env:VAR).
        #[arg(long = "header", value_name = "NAME=env:VAR")]
        header: Vec<String>,
        #[arg(long = "allow-insecure-http")]
        allow_insecure_http: bool,
        #[arg(long = "allow-private-network")]
        allow_private_network: bool,
        #[arg(long, value_name = "NAME")]
        name: Option<String>,
        #[arg(long, value_name = "PERMISSION")]
        permission: Option<String>,
        #[arg(long, value_name = "MS")]
        timeout: Option<String>,
        #[arg(long)]
        enable: bool,
    },
    /// Daftar server MCP tanpa menghubungkannya.
    List,
    /// Hubungkan, tampilkan tool, lalu putus.
    Inspect {
        #[arg(value_name = "ID")]
        id: String,
    },
    /// Uji initialize + tools/list lalu putus.
    Test {
        #[arg(value_name = "ID")]
        id: String,
    },
    /// Health-check & auto-discovery tool untuk semua server MCP aktif.
    Sync,
    /// Hapus konfigurasi server.
    Remove {
        #[arg(value_name = "ID")]
        id: String,
    },
    /// Aktifkan server untuk sesi interaktif.
    Enable {
        #[arg(value_name = "ID")]
        id: String,
    },
    /// Nonaktifkan server.
    Disable {
        #[arg(value_name = "ID")]
        id: String,
    },
}

#[derive(Subcommand, Debug)]
enum ProviderCommand {
    /// Tambahkan provider; API key disimpan sebagai referensi environment.
    Add {
        #[arg(value_name = "ID")]
        id: String,
        #[arg(long, value_name = "PROTOCOL")]
        protocol: Option<String>,
        #[arg(long = "base-url", value_name = "URL")]
        base_url: Option<String>,
        #[arg(long = "api-key-env", value_name = "NAME")]
        api_key_env: Option<String>,
        /// Endpoint tanpa API key (Ollama, LM Studio, gateway lokal).
        #[arg(long = "no-auth")]
        no_auth: bool,
        #[arg(long, value_name = "LABEL")]
        name: Option<String>,
        #[arg(long, value_name = "MS")]
        timeout: Option<String>,
        /// Header kustom "Nama: Nilai" (boleh diulang).
        #[arg(long, value_name = "HEADER")]
        header: Vec<String>,
        /// Model awal (boleh diulang).
        #[arg(long, value_name = "ID")]
        model: Vec<String>,
        #[arg(long = "allow-insecure-http")]
        allow_insecure_http: bool,
        #[arg(long = "allow-private-network")]
        allow_private_network: bool,
    },
    /// Daftar provider yang tersimpan.
    List,
    /// Detail konfigurasi satu provider.
    Inspect {
        #[arg(value_name = "ID")]
        id: String,
    },
    /// Kirim satu permintaan kecil untuk membuktikan koneksi.
    Test {
        #[arg(value_name = "ID")]
        id: String,
        #[arg(long, value_name = "ID")]
        model: Option<String>,
    },
    /// Ambil daftar model dari endpoint (bila didukung).
    Models {
        #[arg(value_name = "ID")]
        id: String,
        /// Simpan model yang ditemukan ke konfigurasi.
        #[arg(long)]
        save: bool,
    },
    /// Hapus provider dari konfigurasi.
    Remove {
        #[arg(value_name = "ID")]
        id: String,
    },
}

#[derive(Subcommand, Debug)]
enum ModelCommand {
    /// Jadikan model default, format <provider>/<model>.
    Use {
        #[arg(value_name = "SELECTOR")]
        selector: String,
        #[arg(long, value_name = "LABEL")]
        label: Option<String>,
    },
    /// Daftar model per provider.
    List {
        #[arg(long, value_name = "ID")]
        provider: Option<String>,
    },
    /// Kelola fallback model.
    Fallback {
        #[command(subcommand)]
        command: FallbackCommand,
    },
}

#[derive(Subcommand, Debug)]
enum FallbackCommand {
    /// Tambahkan model fallback, format <provider>/<model>.
    Add {
        #[arg(value_name = "SELECTOR")]
        selector: String,
        #[arg(long, value_name = "N")]
        priority: Option<u32>,
    },
    /// Hapus satu fallback.
    Remove {
        #[arg(value_name = "SELECTOR")]
        selector: String,
    },
    /// Daftar fallback terurut prioritas.
    List,
    /// Hapus semua fallback.
    Clear,
}

#[derive(Subcommand, Debug)]
enum SessionCommand {
    /// Daftar session tersimpan.
    List,
    /// Tampilkan detail satu session.
    Show {
        #[arg(value_name = "ID")]
        id: String,
    },
    /// Hapus satu session (tidak menyentuh workspace).
    Delete {
        #[arg(value_name = "ID")]
        id: String,
    },
    /// Hapus semua session.
    Clear,
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    let theme = Theme::detect(output::stdout_is_tty());
    let columns = commands::columns();

    if cli.version {
        return exit(version::run(&theme, cli.json, columns));
    }

    // Path dihitung sekali; semua perintah memakai sumber yang sama.
    let app_paths = match paths::resolve(paths::Platform::current()) {
        Ok(resolved) => resolved,
        Err(error) => {
            // Sama seperti versi Node: `Error: <pesan>` ke stderr, exit 1.
            output::error_line(&format!("Error: {}", error.message));
            return exit(1);
        }
    };

    let cwd = match &cli.workspace {
        Some(workspace) => std::path::PathBuf::from(workspace),
        None => commands::current_dir(),
    };

    // Muat secret dari `.env` tanpa menimpa env yang sudah diset OS.
    env_config::load_dotenv(&cwd, &app_paths.config_dir);

    let code = match cli.command {
        Some(Command::Chat) => {
            if cli.json {
                output::error_line("--json hanya berlaku untuk perintah non-interaktif.");
                return exit(2);
            }
            interactive::run(
                &theme,
                &app_paths,
                cwd.clone(),
                cli.resume.as_deref(),
                &cli.skill,
                false,
            )
        }
        Some(Command::Run {
            task,
            model,
            session,
            max_iterations,
            allow_shell,
        }) => run(async {
            run_cli::run_task(
                &theme,
                &app_paths,
                &cwd,
                run_cli::RunOptions {
                    task,
                    model_selector: model,
                    session_id: session,
                    max_iterations,
                    allow_shell,
                    json_output: cli.json,
                },
            )
            .await
        }),
        Some(Command::History { command }) => match command {
            HistoryCommand::List { limit } => {
                history_cli::run_list(&theme, &app_paths, &cwd, limit, cli.json)
            }
            HistoryCommand::Open { id } => {
                history_cli::run_open(&theme, &app_paths, &cwd, &id, cli.json)
            }
            HistoryCommand::Resume { id } => {
                history_cli::run_resume(&theme, &app_paths, &cwd, &id, &cli.skill)
            }
            HistoryCommand::Search { query, limit } => {
                history_cli::run_search(&theme, &app_paths, &cwd, &query, limit, cli.json)
            }
            HistoryCommand::Delete { ids, yes } => {
                history_cli::run_delete(&theme, &app_paths, &cwd, &ids, yes, cli.json)
            }
            HistoryCommand::Clear { yes } => {
                history_cli::run_clear(&theme, &app_paths, &cwd, yes, cli.json)
            }
        },
        Some(Command::Bridge { platform, action }) => {
            let Some(plat) = bridge::BridgePlatform::parse(&platform) else {
                output::error_line(&format!(
                    "Error: platform bridge tidak dikenal \"{platform}\" (gunakan telegram, discord, atau whatsapp)."
                ));
                return exit(2);
            };
            match action.trim().to_ascii_lowercase().as_str() {
                "start" => run(async {
                    Ok(bridge::run_start(&theme, &app_paths, &cwd, plat, cli.json).await)
                }),
                "stop" => bridge::run_stop(&theme, &app_paths, plat, cli.json),
                "status" => bridge::run_status(&theme, &app_paths, plat, cli.json),
                other => {
                    output::error_line(&format!(
                        "Error: aksi bridge tidak dikenal \"{other}\" (gunakan start, stop, atau status)."
                    ));
                    2
                }
            }
        }
        Some(Command::About) => commands::about(&theme, &app_paths, &cwd, cli.json, columns),
        Some(Command::Config) => commands::config(&theme, &app_paths, cli.json),
        Some(Command::Doctor) => commands::doctor(&theme, &app_paths, &cwd, cli.json, columns),
        Some(Command::Provider { command }) => {
            run(async { provider_cli::run_provider(&theme, &app_paths, command, cli.json).await })
        }
        Some(Command::Model { command }) => {
            run(async { provider_cli::run_model(&theme, &app_paths, command, cli.json).await })
        }
        Some(Command::Mcp { command }) => run(async {
            let env = std::env::vars().collect::<std::collections::HashMap<_, _>>();
            match command {
                McpCommand::Add {
                    id,
                    transport,
                    command,
                    url,
                    arg,
                    env: env_flags,
                    header,
                    allow_insecure_http,
                    allow_private_network,
                    name,
                    permission,
                    timeout,
                    enable,
                } => {
                    mcp_cli::run_add(
                        &theme,
                        &app_paths.config_dir,
                        &id,
                        mcp_cli::AddOptions {
                            transport,
                            command,
                            url,
                            args: arg,
                            env: env_flags,
                            headers: header,
                            allow_insecure_http,
                            allow_private_network,
                            name,
                            permission,
                            timeout,
                            enable,
                        },
                        cli.json,
                    )
                    .await
                }
                McpCommand::List => mcp_cli::run_list(&theme, &app_paths.config_dir, cli.json),
                McpCommand::Inspect { id } => {
                    mcp_cli::run_inspect(&theme, &app_paths.config_dir, &cwd, &id, env, cli.json)
                        .await
                }
                McpCommand::Test { id } => {
                    mcp_cli::run_test(&theme, &app_paths.config_dir, &cwd, &id, env, cli.json).await
                }
                McpCommand::Sync => {
                    mcp_cli::run_sync(&theme, &app_paths.config_dir, &cwd, env, cli.json).await
                }
                McpCommand::Remove { id } => {
                    mcp_cli::run_remove(&theme, &app_paths.config_dir, &id, cli.json)
                }
                McpCommand::Enable { id } => {
                    mcp_cli::run_set_enabled(&theme, &app_paths.config_dir, &id, true, cli.json)
                }
                McpCommand::Disable { id } => {
                    mcp_cli::run_set_enabled(&theme, &app_paths.config_dir, &id, false, cli.json)
                }
            }
        }),
        Some(Command::Skill { command }) => match command {
            SkillCommand::List { workspace } => {
                let root = workspace_root(&cwd, workspace.as_deref());
                skill_cli::run_list(&theme, &root, &app_paths.config_dir, cli.json)
            }
            SkillCommand::Show { name, workspace } => {
                let root = workspace_root(&cwd, workspace.as_deref());
                skill_cli::run_show(&theme, &root, &app_paths.config_dir, &name, cli.json)
            }
        },
        Some(Command::Session { command }) => match command {
            SessionCommand::List => session_cli::run_list(&theme, &app_paths, cli.json),
            SessionCommand::Show { id } => session_cli::run_show(&theme, &app_paths, &id, cli.json),
            SessionCommand::Delete { id } => {
                session_cli::run_delete(&theme, &app_paths, &id, cli.json)
            }
            SessionCommand::Clear => session_cli::run_clear(&theme, &app_paths, cli.json),
        },
        Some(Command::New { folder }) => {
            commands::new_project(&theme, &app_paths, &cwd, &folder, &cli.skill)
        }
        None => {
            if cli.json {
                output::error_line("--json hanya berlaku untuk perintah informasi.");
                return exit(2);
            }

            interactive::run(
                &theme,
                &app_paths,
                cwd.clone(),
                cli.resume.as_deref(),
                &cli.skill,
                false,
            )
        }
    };

    exit(code)
}

/// Workspace perintah skill: argumen eksplisit di-resolve dari cwd.
fn workspace_root(cwd: &std::path::Path, argument: Option<&str>) -> std::path::PathBuf {
    match argument {
        Some(value) if !value.trim().is_empty() => {
            let path = std::path::PathBuf::from(value);
            if path.is_absolute() {
                path
            } else {
                cwd.join(path)
            }
        }
        _ => cwd.to_path_buf(),
    }
}

/// Menjalankan future di runtime Tokio dan menerjemahkan error ke gaya Node.
fn run(future: impl std::future::Future<Output = Result<i32, errors::VelanawaError>>) -> i32 {
    match runtime().block_on(future) {
        Ok(code) => code,
        Err(error) => {
            output::error_line(&format!("Error: {}", error.message));
            1
        }
    }
}

fn runtime() -> tokio::runtime::Runtime {
    tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .expect("runtime Tokio harus dapat dibuat")
}

fn exit(code: i32) -> ExitCode {
    ExitCode::from(u8::try_from(code).unwrap_or(1))
}
