// © 2026 Velanawa · Dibuat oleh Xavier · MIT License · VLNW-XVR-20261214

//! Loopback IPC server (TCP JSON-lines, terautentikasi token) untuk sidecar
//! WhatsApp Node.js (`bridges/whatsapp/index.mjs` berbasis Baileys).
//!
//! Hanya mendengarkan di alamat loopback (`127.0.0.1` / `localhost`).

use std::path::Path;

use serde::{Deserialize, Serialize};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::net::TcpListener;

use crate::bridge::{
    chunk_message, handle_quick_command, is_user_allowed, parse_quick_command, BridgePlatform,
    QuickCommand,
};
use crate::errors::{Result, VelanawaError};
use crate::paths::AppPaths;

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct IpcRequest {
    token: String,
    user_id: String,
    #[serde(default)]
    session_id: String,
    text: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct IpcResponse {
    ok: bool,
    chunks: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    error: Option<String>,
}

/// Menjalankan server IPC lokal untuk WhatsApp sidecar.
pub async fn run_loopback_ipc(
    host: &str,
    port: u16,
    secret: &str,
    whitelist: &[String],
    paths: &AppPaths,
    workspace: &Path,
) -> Result<()> {
    if host != "127.0.0.1" && host != "localhost" {
        return Err(VelanawaError::new(
            "ERR_BRIDGE_HOST_UNSAFE",
            "IPC bridge wajib di-bind ke 127.0.0.1 atau localhost.",
        ));
    }
    if secret.trim().len() < 12 {
        return Err(VelanawaError::new(
            "ERR_BRIDGE_SECRET_WEAK",
            "WHATSAPP_BRIDGE_SECRET wajib minimal 12 karakter.",
        ));
    }

    let addr = format!("{host}:{port}");
    let listener = TcpListener::bind(&addr).await.map_err(|err| {
        VelanawaError::new("ERR_BRIDGE_BIND", format!("Gagal bind {addr}: {err}"))
    })?;

    loop {
        let (stream, _) = listener.accept().await.map_err(|err| {
            VelanawaError::new("ERR_BRIDGE_ACCEPT", format!("Accept IPC gagal: {err}"))
        })?;

        let secret = secret.to_string();
        let whitelist = whitelist.to_vec();
        let paths = paths.clone();
        let workspace = workspace.to_path_buf();

        tokio::spawn(async move {
            let (reader, mut writer) = stream.into_split();
            let mut lines = BufReader::new(reader).lines();

            while let Ok(Some(line)) = lines.next_line().await {
                let response = process_ipc_line(&line, &secret, &whitelist, &paths, &workspace);
                if let Ok(mut json) = serde_json::to_string(&response) {
                    json.push('\n');
                    if writer.write_all(json.as_bytes()).await.is_err() {
                        break;
                    }
                    let _ = writer.flush().await;
                }
            }
        });
    }
}

fn process_ipc_line(
    raw: &str,
    secret: &str,
    whitelist: &[String],
    paths: &AppPaths,
    workspace: &Path,
) -> IpcResponse {
    let req: IpcRequest = match serde_json::from_str(raw) {
        Ok(parsed) => parsed,
        Err(err) => {
            return IpcResponse {
                ok: false,
                chunks: vec![],
                error: Some(format!("JSON tidak valid: {err}")),
            };
        }
    };

    if req.token != secret {
        return IpcResponse {
            ok: false,
            chunks: vec![],
            error: Some("Token IPC tidak valid.".to_string()),
        };
    }

    if !is_user_allowed(&req.user_id, whitelist) {
        return IpcResponse {
            ok: false,
            chunks: vec![],
            error: Some("User ID tidak ada di whitelist.".to_string()),
        };
    }

    let cmd = parse_quick_command(&req.text);
    let session_id = if req.session_id.trim().is_empty() {
        "wa-default"
    } else {
        req.session_id.trim()
    };

    if let Some(reply) =
        handle_quick_command(&cmd, BridgePlatform::Whatsapp, paths, workspace, session_id)
    {
        return IpcResponse {
            ok: true,
            chunks: chunk_message(&reply, BridgePlatform::Whatsapp.default_chunk_limit()),
            error: None,
        };
    }

    let QuickCommand::Prompt(prompt) = cmd else {
        return IpcResponse {
            ok: false,
            chunks: vec![],
            error: Some("Perintah tidak dikenali.".to_string()),
        };
    };

    // Catat prompt ke SQLite agar riwayat WhatsApp & CLI tetap terpadu.
    let runtime = crate::env_config::RuntimeConfig::load(workspace, &paths.config_dir)
        .unwrap_or_default();
    if let Ok(db) = crate::db::HistoryDb::open(runtime.db_path(&paths.data_dir), runtime.database.wal_mode) {
        let _ = db.ensure_session(session_id, "", &workspace.to_string_lossy(), "bridge", "whatsapp");
        let _ = db.append_message(session_id, "user", &prompt, 0, 0);
    }

    let reply = format!(
        "Diterima oleh Velanawa Core (sesi `{session_id}`). Untuk eksekusi coding penuh dari WhatsApp, pastikan provider LLM aktif di config.json dan jalankan perintah cepat `/status`, `/history`, `/mcp`, `/new`, atau `/stop`."
    );
    IpcResponse {
        ok: true,
        chunks: chunk_message(&reply, BridgePlatform::Whatsapp.default_chunk_limit()),
        error: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ipc_menolak_token_salah_dan_user_asing() {
        let paths = crate::paths::resolve(crate::paths::Platform::current()).unwrap();
        let wl = vec!["628123".to_string()];

        let bad_tok = process_ipc_line(
            r#"{"token":"wrong","userId":"628123","text":"/status"}"#,
            "secret-token-123",
            &wl,
            &paths,
            Path::new("."),
        );
        assert!(!bad_tok.ok);

        let bad_user = process_ipc_line(
            r#"{"token":"secret-token-123","userId":"99999","text":"/status"}"#,
            "secret-token-123",
            &wl,
            &paths,
            Path::new("."),
        );
        assert!(!bad_user.ok);

        let ok = process_ipc_line(
            r#"{"token":"secret-token-123","userId":"628123@s.whatsapp.net","text":"/mcp"}"#,
            "secret-token-123",
            &wl,
            &paths,
            Path::new("."),
        );
        assert!(ok.ok);
        assert!(!ok.chunks.is_empty());
    }
}
