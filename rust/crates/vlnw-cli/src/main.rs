// © 2026 Velanawa · Dibuat oleh Xavier · MIT License · VLNW-XVR-20261214

//! Titik masuk biner Velanawa (Rust).
//!
//! F0: identitas, `--version`, `--version --json`, `--help`.
//! F1: resolusi direktori per OS, `about`, `config`, `doctor`, dan
//! baca/tulis `config.json` yang kompatibel dengan versi Node.
//! Perintah lain sengaja ditolak dengan pesan jelas, bukan panic atau
//! diam-diam tidak melakukan apa pun — paritas menyusul per fase.

// Wire ke CLI/TUI baru terjadi di F3 (tools) dan F6 (TUI); sampai itu modul
// ini hanya dipakai unit test, jadi dead_code diizinkan di level modul.
#[allow(dead_code)]
mod agent;
mod banner;
mod commands;
mod config;
mod config_store;
mod errors;
mod identity;
mod interactive;
mod mcp;
mod mcp_cli;
mod migrate;
mod output;
// TUI dan loop dipakai biner di F6; sampai itu unit test saja.
mod paths;
mod provider;
mod provider_cli;
mod session_cli;
mod skill_cli;
mod skills;
mod terminal;
mod theme;
#[allow(dead_code)]
mod tools;
mod ui;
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
enum McpCommand {
    /// Tambahkan server MCP (default belum aktif).
    Add {
        #[arg(value_name = "ID")]
        id: String,
        #[arg(long, value_name = "CMD")]
        command: String,
        #[arg(long = "arg", value_name = "ARG")]
        arg: Vec<String>,
        #[arg(long = "env", value_name = "NAME=env:VAR")]
        env: Vec<String>,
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

    let code = match cli.command {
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
                    command,
                    arg,
                    env: env_flags,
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
                            command,
                            args: arg,
                            env: env_flags,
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
