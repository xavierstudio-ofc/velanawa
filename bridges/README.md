# Velanawa Multi-Platform Messaging Bridges

Isolated adapters connected to the same Velanawa Core Engine and SQLite history database.

## Setup Secrets (`.env`)

Copy `.env.example` to `.env` and fill in only the platforms you use:

- **Telegram (`teloxide`):** `TELEGRAM_BOT_TOKEN`, `TELEGRAM_ALLOWED_USERS` (comma-separated numeric IDs)
- **Discord (`serenity`):** `DISCORD_BOT_TOKEN`, `DISCORD_ALLOWED_USERS` (comma-separated numeric IDs)
- **WhatsApp (`Baileys`):** `WHATSAPP_ALLOWED_USERS`, `WHATSAPP_BRIDGE_SECRET` (min 12 chars), `WHATSAPP_BRIDGE_PORT`

Whitelist IDs are **mandatory**; empty whitelists refuse to start.

## Quick Commands (All Platforms)

- `/new` — start a new conversation session
- `/history` — show recent SQLite sessions
- `/mcp` — list registered MCP servers
- `/stop` — cancel active run
- `/status` — bridge & session health status

## Running

```bash
# Check status / start IPC / stop
velanawa bridge telegram status
velanawa bridge discord status
velanawa bridge whatsapp start

# Run isolated Telegram / Discord Rust worker
cargo run --manifest-path rust/crates/vlnw-bridge/Cargo.toml --features telegram -- telegram
cargo run --manifest-path rust/crates/vlnw-bridge/Cargo.toml --features discord -- discord

# Run WhatsApp Baileys Node.js sidecar (in another terminal)
cd bridges/whatsapp
npm install
node index.mjs
```
