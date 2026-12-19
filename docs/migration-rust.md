<!-- © 2026 Velanawa · Dibuat oleh Xavier · MIT License · VLNW-XVR-20261214 -->

# Rencana migrasi Velanawa: Node/TypeScript → Rust

Status: **berjalan** — F0–F6 sudah ada dan lulus test; distribusi npm (F7) belum.
Kode Node tetap utuh dan tetap menjadi paket npm resmi sampai parity penuh.

Diverifikasi ulang 2026-12-19: `npm run parity` → `PARITY OK` (44 kasus, termasuk
sesi interaktif non-TTY dan `new <folder>`), binary `rust/target/release/velanawa.exe`
3,3 MB, dan `cargo test` → **324 lulus, 0 gagal**.
Semua 19 tool sudah diimplementasikan di Rust dan terdaftar lewat `tools::register`.

Toolchain: target `x86_64-pc-windows-gnu` + mingw dari WinLibs. Mesin ini tidak punya
MSVC `link.exe`, dan `dlltool` bawaan rustup butuh `as.exe` yang tidak disertakan —
karena itu `scripts/rust-toolchain.ps1` memasang WinLibs lewat winget lalu menaruh
`mingw64\bin` di depan PATH. Jalankan skrip itu dulu di mesin/shell baru.

## 1. Analisis kode saat ini

| Aspek              | Fakta                                                                                                 |
| ------------------ | ----------------------------------------------------------------------------------------------------- |
| Ukuran             | 85 file TypeScript, ±17.300 baris di `src/`; 57 file test, ±10.700 baris                              |
| Runtime            | Node ≥ 22, ESM (`"type": "module"`), target `dist/`                                                   |
| Dependency runtime | hanya `commander` + `zod` (sisanya stdlib: `node:fs`, `node:child_process`, `node:readline`, `fetch`) |
| Entry              | `dist/cli/main.js` → `src/cli/main.ts` → `program.ts` (commander)                                     |
| Distribusi         | npm global, `bin: velanawa`, `files: [dist, LICENSE…]`, publikasi OIDC/GitHub Release                 |
| Identitas          | `src/shared/identity.ts` (wajib dipertahankan literal, termasuk `VLNW-XVR-20261214`)                  |

### 1.1 Perintah CLI

Root: `[workspace]`, `-V/--version`, `--json`, `--resume <id>`, `--skill <name>` (berulang), `--help`.

| Grup                        | Subperintah                                                     |
| --------------------------- | --------------------------------------------------------------- |
| `new`                       | `new <folder>`                                                  |
| `about`, `config`, `doctor` | masing-masing `--json`                                          |
| `provider`                  | `add`, `list`, `inspect`, `test`, `models`, `remove`            |
| `model`                     | `use`, `list`, `fallback add\|remove\|list\|clear`              |
| `session`                   | `list`, `show`, `delete`, `clear`                               |
| `skill`                     | `list`, `show`                                                  |
| `mcp`                       | `add`, `list`, `inspect`, `test`, `remove`, `enable`, `disable` |

Semua perintah punya `--json` (skema stabil, tanpa ANSI) dan teks diagnostik ke **stderr**.

### 1.2 Konfigurasi & data

- `config.json` (+ `schemaVersion: 1`), tulis atomik (temp + rename), `migrate.ts` untuk versi lama.
- Path per OS: Windows `%APPDATA%\Velanawa`, `%LOCALAPPDATA%\Velanawa`; macOS `~/Library/Application Support/Velanawa`; Linux XDG (`~/.config/velanawa`, dst).
- Override `VELANAWA_CONFIG_DIR|DATA_DIR|CACHE_DIR|LOG_DIR` (harus absolut).
- Session = JSONL append-only: baris pertama `{type:'meta',…}`, lalu event; meta ditulis atomik.
- MCP store terpisah; skill di `.velanawa/skills/<nama>/SKILL.md` (project, untrusted) dan `<configDir>/skills` (user, trusted).

### 1.3 Provider & streaming

- Protokol: `openai-chat` (`POST /chat/completions`, `Bearer`), `anthropic-messages` (`POST /messages`, `x-api-key` + `anthropic-version`, `system` sebagai field terpisah).
- Secret hanya referensi `env:NAMA`; key tanpa auth didukung (`apiKeyRef: ""`, `--no-auth`).
- SSE parser sendiri: buffer per baris, abaikan komentar `:`, batas byte respons, toleran tanpa baris kosong penutup.
- Event ternormalisasi: `message_start`, `text_delta`, `tool_call_start/delta/end`, `usage`, `message_end`, `provider_error`.
- Fallback berurutan + cooldown 429; error tak-retryable (auth/request invalid/cancel) tidak di-fallback.
- `url-policy.ts`: HTTPS-only (kecuali loopback + flag), blokir IP private/metadata (anti-SSRF), validasi DNS.

### 1.4 Agent loop & tool

Budget default: 8 iterasi, 16 tool/turn, 120 s/turn, 30 s/tool, output 32 KB, 3 error beruntun, 2 retry, 3 panggilan identik. `/effort` memetakan `low|medium|high|max` (4/16/32 iterasi, timeout 60/300/600 s).

19 tool (nama + permission wajib sama):

`list_files`, `read_file`, `search_text` (read) · `create_file` (create) · `edit_file`, `apply_patch` (edit) · `delete_file` (delete) · `run_shell` (shell) · `git_status`, `git_diff`, `git_log`, `git_show` (git-read) · `fetch_url` (network) · `open_in_vscode` (shell, hanya di terminal VS Code) · `plan_create`, `plan_update`, `plan_list`, `verify_record`, `final_report` (read) · `subagent_run` (read, profil `explorer|reviewer|editor`).

Policy: `delete/shell/network: ask`, `external: deny`; mode `plan` men-deny semua yang menulis; approval fail-closed tanpa TTY; hapus file wajib ketik ulang path persis.

### 1.5 UI

Layar alternatif (`?1049h/l`), baris status, prompt readline, menu `/` popup (keypress), sidebar 2 halaman, indikator kerja berputar (stderr), mirror output `run_shell` (`│ `), banner ASCII, tema warna, sanitasi escape dari teks tak tepercaya. **Non-TTY: nol escape sequence.**

## 2. Parity checklist (gate per fase)

Aturan: satu item baru dicentang bila ada bukti (test atau perintah nyata), bukan klaim.

### F0 - Fondasi

- [x] `velanawa --version` + notice kepemilikan identik (`Velanawa <versi> · © 2026 Velanawa · Dibuat oleh Xavier · MIT License · VLNW-XVR-20261214`) — `npm run parity`
- [x] `--version --json` dengan kunci sama dan urutan sama (`product`, `version`, `executable`, `owner`, `licenseId`, `notice`, `copyright`) — byte-identik dengan Node
- [x] `--help` memuat semua perintah inti (format clap ≠ commander, jadi setara semantik, bukan byte-identik)
- [x] Exit code: 0 sukses; perintah yang belum diporting → 70 dengan pesan jelas
- [x] Output tanpa ANSI saat dipipe (dicek `scripts/parity-rust.mjs`)
- [x] Binary rilis 3,1 MB (target windows-gnu), `opt-level = "z"` + LTO + `strip`

### F1 - Config & path

- [x] Baca/tulis `config.json` yang sudah ada (kompatibel mundur, schemaVersion 1) — uji round-trip lewat disk
- [x] Tulis atomik (temp + rename); JSON rusak → error, file tidak ditimpa — `config_store` test
- [x] Path Windows/macOS/Linux + 4 override env (harus absolut) — diuji untuk ketiga platform dari satu mesin
- [x] `config`, `doctor`, `about` (teks + `--json`) — `about`/`config` byte-identik; `doctor` berbeda 1 baris (Runtime vs Node.js) secara sengaja
- [x] Migrasi schema 0 → 1 dengan backup `.bak-*` sebelum menulis
- [x] Validasi konfigurasi (id, header terlarang, secret `env:`, fallback) tanpa menulis apa pun

### F2 - Provider (inti)

- [x] `provider add|list|inspect|remove` dengan semua flag (`--protocol`, `--base-url`, `--api-key-env`, `--no-auth`, `--header`, `--model`, `--timeout`, `--allow-insecure-http`, `--allow-private-network`) — keluaran teks/JSON dan kode exit dibandingkan lewat `npm run parity`
- [x] `provider test`, `provider models` (+ `--save`) — diuji ke server mock lokal, termasuk SSE yang dipotong tiap 7 byte
- [x] `model use|list`, `model fallback …`
- [x] Preset `/connect` (deepseek, claude, openai, 9router, openrouter, groq, mistral, xai, gemini, ollama) — data siap; pemakaian di TUI menyusul F6
- [x] Streaming SSE OpenAI-compatible + Anthropic (teks + tool call terpecah antar chunk; argumen rusak dilaporkan sebagai `malformed_tool_call`)
- [x] Non-streaming (`stream: false`) sebagai fallback
- [x] Fallback berurutan + cooldown 429; tidak fallback untuk auth/invalid/cancel — ada di `agent/loop.rs` + test-nya (belum terjangkau dari CLI karena TUI = F6)
- [x] Anti-SSRF: tolak IP private/metadata, HTTP hanya loopback + flag; DNS di-resolve lalu di-pin (lebih ketat dari Node)
- [x] Secret tidak pernah ditulis ke disk/log; redaksi di pesan error

### F3 — Agent loop & tool

- [x] Budget & `/effort` (nilai identik) — `agent::effort` test (low/medium/high/max, plan menolak mutasi)
- [x] 19 tool dengan nama, skema input, dan permission identik — `tools/{filesystem,shell,git,browser,editor,planner}.rs` + `agent/subagent.rs`; `tools::register` memastikan 19 nama & permission, test per tool (283 lulus)
- [~] Approval: `ask` per permission, fail-closed tanpa handler — `agent::coordinator` test; `delete_file` kini ada, tetapi **ketik-ulang path belum di-wire ke TUI** (menyusul F6)
- [x] Mode `build|plan` + policy engine (alasan identik Node) — `agent::policy` test; override MCP `external` menyusul F5
- [x] Retry/backoff, batas panggilan identik, batas error beruntun — `agent::retry` + `agent::loop_` test
- [x] Batas output tool + truncation UTF-8 aman — `agent::bytes` + `coordinator::output_dipotong_sesuai_budget` test
- [x] Compaction konteks + ringkasan sesi — `agent::compaction` test (`compact_session`, `should_compact`)
- [x] Subagent (`subagent_run`) + papan tugas (1 agent 1 tugas) — `agent::subagent` test: allowlist per profil, tolak tugas ganda, budget lebih kecil, tool diklon asli
- [ ] Skills: discovery, frontmatter, trust dari lokasi, `/skill use|clear|show`

### F4 — Sesi

- [x] JSONL append-only, format sama, bisa dibaca versi Node — `scripts/parity-rust.mjs` menulis file sesi yang sama di kedua sisi lalu membandingkan `session list|show`
- [x] `session list|show|delete|clear` — 9 kasus paritas PASS (termasuk id tidak aman); `--resume <id>` menyusul di F6 (butuh TUI)
- [x] Meta atomik; kegagalan disk dilaporkan, sesi tidak crash — `agent::session` test (11)

### F5 — MCP

- [x] Transport stdio, protokol `2025-06-18` (initialize → tools/list → tools/call) — `mcp::client` + `mcp::protocol` test; handshake diuji ke server mock (`mcp test`)
- [x] `mcp add|list|inspect|test|remove|enable|disable` — 13 kasus paritas PASS
- [x] Tool MCP = permission `external`, approval wajib, sanitasi schema — `mcp::tools` test; schema dibatasi depth/node/property/enum
- [x] Server tidak pernah dihubungkan diam-diam — `enabled: false` default, `permission: deny` tidak pernah dihubungkan (`mcp::manager` test)

### F6 — TUI

- [x] Layar alternatif + restore saat exit/Ctrl-C — `ui::screen` (`Drop` idempoten, no-op non-TTY)
- [x] Baris status, prompt, slash menu popup — `ui::{screen,slash_menu,input}`; menu 8 baris + `… n perintah lain`
- [x] Sidebar 2 halaman (sesi+setting / agent + `◐` tugas) — `ui::sidebar` (5 test)
- [x] Indikator kerja + delegasi `✦ lead → ⌕ explorer · …` — `ui::activity` (5 test)
- [x] Mirror output `run_shell` (`│ `) di TTY — `StreamMirror` + `ProcessRequest.stream`/`ToolContext.output_sink`
- [x] Banner, tema, sanitasi terminal — dipakai ulang dari F0/F1
- [x] Non-TTY: nol escape sequence — 4 kasus parity `interactive …` + cek `\u001b` di semua kasus
- [x] Approval ber-wire ke TUI, `delete_file` wajib ketik-ulang path — `ui::approval` (3 test)
- [x] `/connect` preset + prompt nama model + tempel API key (hanya memori) — `interactive::finish_connect`
- [x] `--resume <id>`, `--skill <nama>`, `velanawa new <folder>` — `interactive::run`, `commands::new_project`
- [x] Lampiran semua tipe (termasuk mp4) — `ui::attachment` (4 test)

### F7 — Distribusi

- [ ] `npm install -g velanawa` menjalankan binary Rust
- [ ] `npx velanawa`
- [ ] Deteksi OS/arch (win32-x64, linux-x64, + arm64/darwin bila dibangun)
- [ ] Binary hilang → pesan jelas + cara build, bukan stack trace
- [ ] `--version` dari npm = versi `Cargo.toml` = `package.json`

## 3. Struktur Rust

```
rust/
  Cargo.toml            # workspace root
  crates/
    vlnw-core/          # config, path, session, provider, agent, tools, policy
    vlnw-cli/           # clap, TUI, bin `velanawa`
npm/
  bin/cli.js            # launcher (spawn binary, stdio inherit)
  package.json          # opsional; root package.json tetap dipakai dulu
```

Crate: `tokio` (rt-multi-thread, macros, process, time, signal), `reqwest` (json, stream, rustls-tls — hindari OpenSSL), `serde`/`serde_json`, `clap` (derive), `owo-colors` (lebih ringan dari `colored`), `futures-util`, `dirs`, `regex`, `unicode-width`, `anyhow`/`thiserror`.

Profil rilis: `lto = "fat"`, `codegen-units = 1`, `panic = "abort"`, `strip = true`, `opt-level = "z"` untuk CLI (≈ 4–8 MB), tanpa `alloc` berlebih: streaming per baris, bukan buffer seluruh respons.

## 4. Fase kerja

| Fase | Isi                                                      | Bukti lulus                                      |
| ---- | -------------------------------------------------------- | ------------------------------------------------ |
| F0   | Skeleton workspace, `--version/--help/--json`, identitas | unit + snapshot teks                             |
| F1   | Path & config store                                      | round-trip `config.json` nyata                   |
| F2   | Provider + SSE + routing + url-policy                    | uji ke endpoint mock lokal (SSE pecah per chunk) |
| F3   | Tool + loop + policy + approval                          | test per tool, test policy/approval              |
| F4   | Sesi & compaction                                        | baca sesi lama yang dibuat Node                  |
| F5   | MCP stdio                                                | server uji echo tools                            |
| F6   | TUI                                                      | uji manual TTY + assert non-TTY bebas escape     |
| F7   | npm wrapper + CI build                                   | `npm pack` → install global → `--version`        |

Urutan tidak boleh dibalik: TUI sesudah loop, rilis sesudah parity.

## 5. npm wrapper

`npm/bin/cli.js`:

- tentukan `process.platform`/`process.arch` → `rust/target/release/velanawa[.exe]` (dev) atau `vendor/<os>-<arch>/velanawa[.exe]` (rilis);
- `spawn(bin, process.argv.slice(2), { stdio: 'inherit' })`;
- teruskan exit code/signal; binary hilang → pesan actionable;
- tanpa dependency (hanya `node:child_process`).

Distribusi: `optionalDependencies` per platform (`@velanawa/win32-x64`, `@velanawa/linux-x64`, …) supaya `npm install -g` tidak mengunduh semua arsitektur.

## 6. Risiko

| Risiko                                | Mitigasi                                                       |
| ------------------------------------- | -------------------------------------------------------------- |
| TUI readline/keypress tidak 1:1       | pakai `crossterm`+manual line editor; uji manual sebelum rilis |
| Perbedaan prompt/approval             | test snapshot teks approval                                    |
| JSON config/sesi tidak kompatibel     | uji dua arah dengan fixture dari versi Node                    |
| Binary tidak tersedia untuk arch user | fallback pesan jelas + daftar platform didukung                |
| Dua implementasi menyimpang           | Node dibekukan (bugfix saja) sampai Rust 1.0                   |

## 7. Langkah berikutnya

F0 saja: `rust/` + `--version` + `--help` + `--json` + test, tanpa menyentuh `src/`.
