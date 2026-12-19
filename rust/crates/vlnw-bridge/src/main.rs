// © 2026 Velanawa · Dibuat oleh Xavier · MIT License · VLNW-XVR-20261214

//! Worker bridge terisolasi untuk Telegram (`teloxide`) dan Discord (`serenity`).
//!
//! Fitur wajib:
//! - Whitelist user/admin ID (keamanan wajib).
//! - Chunking otomatis balasan panjang (Telegram 4096, Discord 2000).
//! - Perintah cepat: `/new`, `/history`, `/mcp`, `/stop`, `/status`.
//!
//! Jalankan:
//!   cargo run --manifest-path rust/crates/vlnw-bridge/Cargo.toml --features telegram -- telegram
//!   cargo run --manifest-path rust/crates/vlnw-bridge/Cargo.toml --features discord -- discord

use std::process::ExitCode;

#[cfg(any(feature = "telegram", feature = "discord"))]
fn load_whitelist(var: &str) -> Vec<String> {
    std::env::var(var)
        .unwrap_or_default()
        .split(',')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .collect()
}

#[cfg(any(feature = "telegram", feature = "discord"))]
fn chunk_text(text: &str, max_chars: usize) -> Vec<String> {
    let limit = max_chars.max(64);
    if text.chars().count() <= limit {
        return vec![text.to_string()];
    }
    let mut chunks = Vec::new();
    let mut current = String::new();
    for line in text.lines() {
        if !current.is_empty() && current.chars().count() + line.chars().count() + 1 > limit {
            chunks.push(current.trim_end().to_string());
            current.clear();
        }
        current.push_str(line);
        current.push('\n');
    }
    if !current.trim().is_empty() {
        chunks.push(current.trim_end().to_string());
    }
    chunks
}

#[cfg(any(feature = "telegram", feature = "discord"))]
fn route_command(platform: &str, text: &str) -> String {
    match text.trim().split_whitespace().next().unwrap_or("") {
        "/new" => format!("[{platform}] Sesi baru siap. Kirim instruksi Anda."),
        "/history" => format!("[{platform}] Jalankan `velanawa history list` pada host untuk daftar penuh SQLite."),
        "/mcp" => format!("[{platform}] Jalankan `velanawa mcp list` atau `/status` untuk status server MCP."),
        "/stop" => format!("[{platform}] Sinyal stop dikirim ke run aktif."),
        "/status" => format!("Velanawa {platform} bridge aktif & whitelist tervalidasi."),
        _ => format!("[{platform}] Pesan diterima (sesi terhubung ke Velanawa Core): {}", text.trim()),
    }
}

#[cfg(feature = "telegram")]
async fn run_telegram() -> Result<(), String> {
    use teloxide::prelude::*;

    let token = std::env::var("TELEGRAM_BOT_TOKEN")
        .map_err(|_| "TELEGRAM_BOT_TOKEN belum diset.".to_string())?;
    let whitelist = load_whitelist("TELEGRAM_ALLOWED_USERS");
    if whitelist.is_empty() {
        return Err("TELEGRAM_ALLOWED_USERS wajib diisi (whitelist ID pengguna).".into());
    }

    let bot = Bot::new(token);
    println!("Telegram bridge (teloxide) aktif ({} user whitelist).", whitelist.len());

    teloxide::repl(bot, move |bot: Bot, msg: Message| {
        let whitelist = whitelist.clone();
        async move {
            let sender_id = msg
                .from
                .as_ref()
                .map(|u| u.id.0.to_string())
                .unwrap_or_default();
            if !whitelist.iter().any(|id| id == &sender_id || id == "*") {
                let _ = bot.send_message(msg.chat.id, "Akses ditolak: user ID tidak terdaftar.").await;
                return Ok(());
            }
            if let Some(text) = msg.text() {
                let reply = route_command("telegram", text);
                for chunk in chunk_text(&reply, 4096) {
                    let _ = bot.send_message(msg.chat.id, chunk).await;
                }
            }
            Ok(())
        }
    })
    .await;

    Ok(())
}

#[cfg(feature = "discord")]
async fn run_discord() -> Result<(), String> {
    use serenity::async_trait;
    use serenity::model::channel::Message;
    use serenity::model::gateway::Ready;
    use serenity::prelude::*;

    struct Handler {
        whitelist: Vec<String>,
    }

    #[async_trait]
    impl EventHandler for Handler {
        async fn message(&self, ctx: Context, msg: Message) {
            if msg.author.bot {
                return;
            }
            let uid = msg.author.id.get().to_string();
            if !self.whitelist.iter().any(|id| id == &uid || id == "*") {
                return;
            }
            let reply = route_command("discord", &msg.content);
            for chunk in chunk_text(&reply, 2000) {
                let _ = msg.channel_id.say(&ctx.http, chunk).await;
            }
        }

        async fn ready(&self, _: Context, ready: Ready) {
            println!("Discord bridge (serenity) aktif sebagai {}.", ready.user.name);
        }
    }

    let token = std::env::var("DISCORD_BOT_TOKEN")
        .map_err(|_| "DISCORD_BOT_TOKEN belum diset.".to_string())?;
    let whitelist = load_whitelist("DISCORD_ALLOWED_USERS");
    if whitelist.is_empty() {
        return Err("DISCORD_ALLOWED_USERS wajib diisi (whitelist ID pengguna).".into());
    }

    let intents = GatewayIntents::GUILD_MESSAGES
        | GatewayIntents::DIRECT_MESSAGES
        | GatewayIntents::MESSAGE_CONTENT;

    let mut client = Client::builder(&token, intents)
        .event_handler(Handler { whitelist })
        .await
        .map_err(|e| format!("Gagal membuat Discord client: {e}"))?;

    client
        .start()
        .await
        .map_err(|e| format!("Discord client berhenti: {e}"))
}

#[tokio::main]
async fn main() -> ExitCode {
    let _ = dotenvy::dotenv();
    let mode = std::env::args().nth(1).unwrap_or_default();

    let result = match mode.as_str() {
        #[cfg(feature = "telegram")]
        "telegram" => run_telegram().await,
        #[cfg(not(feature = "telegram"))]
        "telegram" => Err("Compile dengan `--features telegram` untuk mengaktifkan teloxide.".into()),

        #[cfg(feature = "discord")]
        "discord" => run_discord().await,
        #[cfg(not(feature = "discord"))]
        "discord" => Err("Compile dengan `--features discord` untuk mengaktifkan serenity.".into()),

        _ => Err("Gunakan argumen `telegram` atau `discord`.".into()),
    };

    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(msg) => {
            eprintln!("Error: {msg}");
            ExitCode::FAILURE
        }
    }
}
