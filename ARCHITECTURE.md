# Velanawa Enterprise Architecture

Clean, modular, zero-bloat AI agent architecture designed for coding, professional workflows, and enterprise scale.

## Design Principles

1. **Zero Bloated System Prompt:** Static prompt header stays compact (`AGENT_POLICY_COMPACT`, ~300 chars). Reliability comes from code-level controls:
   - Strict JSON Schema tool contracts (`agent::tool_call` + `mcp::schema`)
   - Deterministic State Router (`agent::router`): `plan -> validate -> execute_tool -> verify -> respond`
   - Minimal Task Context Injection (bounded snippets, last tool result, compact session summary)
   - Output Guard & Self-Check (exit code, compiler/test status, MCP error check, secret redaction)
   - Hard Scope Enforcement (unknown tool / missing required params return concise structured errors or ask clarification)
2. **Core Engine Isolation:** CLI/TUI (`vlnw-cli`), universal MCP client (`mcp`), SQLite persistence (`db`), and multi-platform bridges (`bridge` + `vlnw-bridge` + `bridges/whatsapp`) are decoupled. A dropped MCP server or messaging bridge never stops the CLI or coding engine.
3. **Secret Hygiene:** All credentials live in `.env` (referenced via `env:VAR_NAME`), non-secrets in `config.toml` / `mcp.json`, and all outputs/logs pass through `provider::redact`.

## Module & Crate Layout

```mermaid
flowchart TD
    CLI["velanawa CLI / TUI (vlnw-cli)"] --> CORE["Core Agent Engine (agent::loop_, agent::router)"]
    TG["Telegram Bridge (vlnw-bridge · teloxide)"] --> BC["Bridge Core (whitelist, chunking, /cmds)"]
    DC["Discord Bridge (vlnw-bridge · serenity)"] --> BC
    WA["WhatsApp Sidecar (bridges/whatsapp · Baileys)"] <-->|"Loopback JSON IPC"| BC
    BC --> CORE
    CORE --> COORD["Tool Coordinator (schema -> policy -> approval -> timeout)"]
    COORD --> LOCAL["Local Tools (fs, editor, git, shell, browser)"]
    COORD --> MCP["Universal MCP Manager (stdio, SSE, Streamable HTTP)"]
    MCP --> RISK["Destructive Action Risk Guard"]
    MCP --> EXT["Enterprise MCP Servers (vendor/mcp-servers, Gmail, Drive, GitHub, Slack, DB)"]
    CORE --> DB["SQLite Persistence (rusqlite WAL + FTS5)"]
    BC --> DB
    CLI --> DB
```

## Deterministic State Router

```mermaid
stateDiagram-v2
    [*] --> Plan
    Plan --> Validate: tool_calls or draft
    Validate --> ExecuteTool: schema & scope valid
    Validate --> Blocked: unknown tool / missing params / denied
    ExecuteTool --> Verify: tool result + exit code
    Verify --> Plan: needs fix / follow-up
    Verify --> Respond: checks pass & redacted
    Blocked --> Respond: concise error / clarification
    Respond --> [*]
```

## Persistent History (SQLite)

- Path: `<dataDir>/velanawa.db` (overridable via `config.toml` `[database].path` or `VELANAWA_DB_PATH`).
- Mode: WAL + foreign keys + `messages_fts` (FTS5 full-text search index over session titles and message bodies, kept in sync by SQLite triggers).
- Tables:
  - `sessions` — `id`, `title`, `workspace`, `provider`, `model`, `summary`, `input_tokens`, `output_tokens`, `tool_call_count`, `created_at`, `updated_at`
  - `messages` — `id`, `session_id`, `seq`, `role`, `content`, `input_tokens`, `output_tokens`, `created_at`
  - `tool_calls` — `id`, `session_id`, `call_id`, `name`, `arguments`, `ok`, `error_code`, `duration_ms`, `output_bytes`, `created_at`
- Legacy `<dataDir>/sessions/*.jsonl` files can be imported safely via `migrate_from_jsonl` (idempotent).

## Universal MCP Client

- Config file: `<configDir>/mcp.json` (`schemaVersion: 1`).
- Supported transports:
  - `stdio` — hardened process spawn (`env_clear` + allowlist + `env:VAR` refs, newline-delimited JSON-RPC 2.0, graceful shutdown + kill tree)
  - `sse` — legacy HTTP+SSE transport (`GET` event stream + `POST` message endpoint)
  - `streamable-http` — MCP Streamable HTTP (`POST` JSON-RPC with `Mcp-Session-Id` header, JSON or SSE response decoding)
- Resilience: `health_check_all()`, safe timeouts, exponential-backoff auto-reconnect (`sync`).
- Safety: `mcp::risk` classifies destructive/high-risk tool names and arguments (send email, delete, drop table, git force push, publish, billing/payment, etc.) and always enforces interactive approval.

## Multi-Platform Messaging Bridges

- Isolated from Core Engine; status & PID stored under `<dataDir>/bridges/<platform>.json`.
- Mandatory user/admin ID whitelist check before forwarding any message to the Core Engine.
- Automatic chunking respecting platform limits (Telegram 4096, Discord 2000, WhatsApp 4000 chars), preserving fenced code blocks.
- Unified quick commands: `/new`, `/history`, `/mcp`, `/stop`, `/status`.
- Platforms:
  - **Telegram:** Rust `vlnw-bridge` crate using `teloxide`.
  - **Discord:** Rust `vlnw-bridge` crate using `serenity`.
  - **WhatsApp:** Node.js sidecar `bridges/whatsapp/index.mjs` using `@whiskeysockets/baileys` connected over authenticated loopback IPC (`127.0.0.1`).

## CLI Surface

| Command | Purpose |
|---|---|
| `velanawa chat` (or `velanawa`) | Interactive TUI session with streaming output, syntax highlighting, and active MCP/tool status |
| `velanawa run "<task>"` | Non-interactive automation mode driven by the deterministic State Router |
| `velanawa history [list\|open\|resume\|search\|delete\|clear]` | Full SQLite chat history management |
| `velanawa mcp [add\|remove\|list\|test\|sync\|inspect\|enable\|disable]` | Plug-and-play MCP server management across `stdio`, `sse`, `streamable-http` |
| `velanawa bridge [telegram\|discord\|whatsapp] [start\|stop\|status]` | Control isolated messaging adapters |
| `velanawa provider\|model\|config\|doctor\|skill\|about\|new` | Existing management commands (retained for compatibility) |
