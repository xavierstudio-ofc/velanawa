<!-- © 2026 Velanawa · Dibuat oleh Xavier · MIT License · VLNW-XVR-20261214 · Lihat LICENSE.md -->

# Changelog — Velanawa

Format mengikuti [Keep a Changelog](https://keepachangelog.com/); versi mengikuti
Semantic Versioning.

## [Unreleased]

## [1.9.0] — 2026-12-19

### Ditambahkan

- **`velanawa run "<task>"`** — eksekusi non-interaktif lewat Deterministic State
  Router (`agent::router`): `plan → validate → execute_tool → verify → respond`,
  dengan batas iterasi (`--max-iterations`) dan `--allow-shell` eksplisit.
- **`velanawa history list|open|resume|search|delete|clear`** — riwayat chat
  persisten di SQLite (`<dataDir>/velanawa.db`) dengan WAL + FTS5, plus migrasi
  idempoten dari `sessions/*.jsonl` lama.
- **`velanawa bridge telegram|discord|whatsapp start|stop|status`** — adapter
  messaging terisolasi dengan whitelist user, chunking per platform, dan IPC
  loopback untuk sidecar WhatsApp.
- **MCP transport `sse` dan `streamable-http`** di samping `stdio`, dengan
  health check dan reconnect. `mcp::risk` menandai aksi destruktif dan selalu
  meminta approval.
- **Syntax highlight** di kolom chat (`ui::highlight`) dan Output Guard
  (status compiler/test, redaksi secret).
- `ARCHITECTURE.md`, `.env.example`, `config.toml.example`, `mcp.example.json`,
  dan `bridges/` sebagai contoh konfigurasi.

### Catatan

- `vendor/mcp-servers/` adalah checkout pihak ketiga (modelcontextprotocol/servers)
  dan tidak dikomit; ambil sendiri bila memakai contoh `mcp.example.json`.

## [1.8.0] — 2026-12-19

### Diubah

- **Satu agent, tanpa pembagian peran.** Perintah `/agent`, halaman sidebar
  `agents`, profil subagent, dan tool `subagent_run` dihapus. Sesi sekarang
  memakai satu agent yang membaca, mengedit, menjalankan command, dan
  memverifikasi hasilnya sendiri — tidak ada tugas yang tertahan menunggu
  delegasi. Kode yang dihapus: `agent/subagent.rs`, `AgentRole`,
  `TaskBoard`, dan jalur event dispatch.
- Sidebar kini satu halaman: mode, effort, model aktif, dan daftar sesi.
- Bar status memakai label netral (`✦ berpikir`, `✦ run_shell`) tanpa nama peran.
- Header menampilkan penanda `auto` saat `/auto on` aktif.

### Ditambahkan

- Blok kode berpagar (```fence) di balasan agent dirender dengan gutter `▏`
  dan warna redup; pagar tidak ikut tampil.

## [1.7.1] — 2026-12-19

### Ditambahkan

- **Provider otomatis dari environment.** Kalau `config.json` belum ada dan salah
  satu API key sudah diset (`DEEPSEEK_API_KEY`, `ANTHROPIC_API_KEY`,
  `OPENAI_API_KEY`, `GROQ_API_KEY`, `OPENROUTER_API_KEY`, `MISTRAL_API_KEY`,
  `XAI_API_KEY`, `GEMINI_API_KEY`, `NINE_ROUTER_API_KEY`), sesi pertama langsung
  siap: provider didaftarkan, model diambil dari endpoint, model default dipilih.
  Discovery berjalan sebelum config ditulis, jadi endpoint yang gagal tidak
  meninggalkan config setengah jadi.
- **`/auto on|off`** — approval otomatis untuk `run_shell`, `git_write`, dan
  `network` selama path tetap di dalam workspace. `delete_file` tetap meminta
  ketik-ulang path, `external` dan `secret` tetap ditolak.

## [1.7.0] — 2026-12-19

### Ditambahkan

- TUI layar penuh dengan kolom chat: header (nama, versi, mode · effort · model,
  workspace), sidebar kiri yang bisa berganti halaman (`/sidebar sessions|agents`),
  panel **Chat** berbingkai, kotak **Input** berbingkai, dan bar status bawah.
- Transkrip chat memuat pesan Anda (`› kamu`), balasan agent yang mengalir
  (`✦ Velanawa`), tool yang berjalan (`⚒`) dan hasilnya (`✓`/`✗` beserta kode
  error), notice, serta ringkasan turn/usage.
- Menu slash muncul di dalam kotak input; kursor mengikuti input panjang
  (menampilkan ekor baris), dan `PgUp`/`PgDn`/panah/`Home`/`End` menggulir
  transkrip.
- Output command (`run_shell`) mengalir ke baris tool yang sedang berjalan,
  lalu diganti hasil lengkap saat tool selesai.
- Semua output startup, perintah lokal, dan approval masuk ke kolom chat;
  prompt approval memakai kotak input yang sama dengan label `jawab ›`.
- Terminal yang di-resize langsung menggambar ulang layout (sidebar
  disembunyikan di bawah 64 kolom, mode kompak di bawah 12 baris).

### Diperbaiki

- `read_file` untuk file yang tidak ada kini memberi kode `ERR_PATH_NOT_FOUND`
  beserta saran `list_files`/`search_text` dan pengingat path relatif; direktori
  memberi `ERR_NOT_A_FILE`.
- Kegagalan tool yang dapat dipulihkan tidak lagi menambah hitungan
  `consecutive_errors`; panggilan identik yang berulang berhenti sebagai
  `repeated_tool_call`, bukan `berhenti: consecutive_errors`.
- Info approval tidak lagi digambar sebagai error (`✗`) di kolom chat.

## [1.6.1] — 2026-12-19

### Diperbaiki

- Startup TUI tidak lagi kosong: alternate screen dibuka **sebelum** banner,
  info provider, notice update, dan petunjuk dicetak; sebelumnya semuanya
  dicetak lebih dulu lalu terhapus saat masuk alternate screen.
- Header status kini tampil sejak prompt pertama memakai model default dari
  konfigurasi (sebelumnya kosong sampai instruksi pertama dikirim).
- Ketikan ganda di Windows (`hhaaS`) diperbaiki: event `KeyEventKind::Release`
  diabaikan sehingga satu tombol tidak diproses dua kali dan Enter tidak
  me-submit dua kali.
- `Screen::open` mengirim clear + home eksplisit setelah masuk alternate
  screen agar banner selalu mulai dari kiri-atas.

## [1.6.0] — 2026-12-19

### Ditambahkan

- `/update` di sesi interaktif: menanyakan `registry.npmjs.org/velanawa/latest`,
  menampilkan `Versi X (terbaru)` bila sudah mutakhir, atau
  `Update tersedia A → B` lalu menjalankan `npm install -g velanawa@latest`.
  Bila npm gagal, pesan errornya ditampilkan beserta perintah pasang manual.
- Notice update di startup: baris
  `Update tersedia: <versi> → <versi> · ketik /update` muncul setelah banner
  ketika registry melaporkan versi lebih baru.
- Cache cek versi di `data/update-check.json` (TTL 24 jam) supaya startup tidak
  menunggu jaringan; `/update` selalu menanyakan registry dan memakai cache
  hanya sebagai cadangan saat offline. Output yang dipipe tidak pernah
  menyentuh jaringan.

## [1.5.1] — 2026-12-19

### Diperbaiki

- Workspace yang tidak ada (mis. `velanawa folder-salah`) dulu tetap masuk sesi
  dengan registry tool kosong, lalu setiap panggilan tool berakhir
  `unknown_tool` seolah-olah tool-nya tidak ada. Sekarang berhenti di depan
  dengan pesan `Workspace tidak dapat diakses: <path>` dan exit 1.
- Dokumen rilis masih menyebut `dist/` dan build JavaScript; bagian itu
  disesuaikan dengan paket launcher + biner Rust.
- Komentar "F0/F1/F2/F6" dan rujukan `src/cli/*.ts` yang sudah tidak ada
  dihapus dari `main.rs`, `version.rs`, dan `config.rs`.

## [1.5.0] — 2026-12-19

Implementasi Node/TypeScript lama dihapus. Repo ini sekarang hanya berisi Rust
plus launcher npm; paket npm tidak lagi membawa JavaScript CLI maupun dependency
npm runtime.

### Berubah

- `src/`, `tests/`, `dist/`, `tsconfig*`, `eslint.config.js`, `vitest.config.ts`,
  `scripts/postbuild.mjs`, `scripts/smoke.mjs`, `scripts/debug.mjs`, dan
  `scripts/parity-rust.mjs` dihapus. Satu-satunya sumber kebenaran: `rust/`.
- Dependency npm runtime (`commander`, `zod`) dan devDependency TypeScript,
  ESLint, Vitest dihapus; `prettier` tetap untuk cek format.
- Paket npm turun dari 348 entri menjadi 8: `npm/bin/cli.js`, biner per
  platform, `package.json`, `README.md`, `LICENSE`, `LICENSE.md`,
  `THIRD_PARTY_NOTICES.md`, `CHANGELOG.md`.
- CI sekarang: cek `cargo fmt`, `cargo clippy -D warnings`, `cargo test`, lalu
  job rilis. Job Node 22/24 dan gate parity Node-vs-Rust dihentikan karena
  pembandingnya sudah tidak ada.
- `npm run release` memverifikasi lisensi dari `cargo metadata` (allowlist
  SPDX, gagal bila ada crate di luar daftar) dan menolak paket yang punya
  dependency runtime npm.

## [1.4.0] — 2026-12-19

Pembersihan kode mati dan paritas TUI yang kurang: output command yang
streaming kini benar-benar ditutup sebelum baris status, dan build Rust bersih
tanpa warning.

### Diperbaiki

- Mirror output `run_shell` di sesi interaktif memakai satu `StreamMirror` yang
  sama dengan sink provider lalu di-`flush()` pada `text_delta`,
  `tool_call_start`, `tool_result`, dan akhir run — paritas Node
  (`state.stream.flush()`); sebelumnya baris terakhir yang menggantung hilang
  dan mirror dibuat terpisah dari sink.
- Aksesori test-only (`exists`, `active`, `enabled`, `delegated_profiles`)
  ditandai `#[cfg(test)]`; API yatim (`connected`, `stderr_summary` publik,
  `describe_mcp_server_line`, `skipped_summary`, `paint_screen`, `Input::tty`,
  `SidebarPage::as_str`, konstanta `HIDE`/`HOME_CLEAR`) dihapus.

### Catatan

- Build Rust kini **0 warning** (sebelumnya 17).

## [1.3.1] — 2026-12-19

Perbaikan lintas platform dan rilis ulang agar paket npm membawa biner untuk
Windows x64 **dan** Linux x64.

### Diperbaiki

- `velanawa new` menolak path absolut gaya Windows (`C:\x`, `\\server\x`)
  maupun POSIX di semua platform, bukan hanya yang dikenali host.
- `open_in_vscode` menolak `C:\...` dan `/...` secara konsisten.
- `run_shell`/tool git di Unix memakai process group sendiri sehingga timeout
  mematikan seluruh rantai proses (`kill -9 -<pid>`), bukan hanya anak langsung.
- Pembacaan pipe punya batas tunggu 100 ms setelah proses berhenti, sama dengan
  `CLOSE_GRACE_MS` di implementasi Node; sebelumnya bisa menggantung bila proses
  lain masih memegang stdout.
- Test path Windows tidak lagi bergantung pada host tempat test dijalankan.

## [1.3.0] — 2026-12-19

Velanawa kini berjalan di atas biner Rust. Paket npm tetap satu baris
(`npm install -g velanawa`), tetapi `bin` menunjuk launcher Node yang hanya
meneruskan argumen/stdio/exit code ke `npm/bin/<os>-<arch>/velanawa`.

### Ditambahkan

- Port Rust penuh untuk seluruh perintah: `about`, `config`, `doctor`,
  `provider`, `model`, `session`, `skill`, `mcp`, `new`, dan sesi interaktif.
- TUI Rust: layar alternatif, menu `/`, sidebar dua halaman, indikator kerja,
  dispatch agent, mirror output `run_shell`, approval (termasuk ketik-ulang
  path untuk `delete_file`), lampiran semua tipe file, `/connect` preset dengan
  prompt nama model.
- `npm run bundle` menyalin biner ke `npm/bin/<os>-<arch>/`; `npm run release`
  ikut membangun/membundel biner dan memverifikasinya di paket.
- `npm run parity`: 44 kasus membandingkan keluaran Node dan Rust, termasuk
  sesi interaktif non-TTY (wajib bebas escape sequence) dan `new <folder>`.
- CI: job Rust (unit test + parity) dan job rilis memakai biner hasil build.
  Publish membangun `win32-x64` dan `linux-x64` lalu membundel keduanya.

### Diubah

- `bin` `package.json` → `npm/bin/cli.js`; `files` menyertakan `npm/bin`.
- Versi 1.3.0 di `package.json`, `package-lock.json`, `src/shared/version.ts`,
  dan `rust/Cargo.toml`.

### Catatan

- Sumber Node/TypeScript tetap ada sebagai pembanding parity dan akan dipindah
  ke paket terpisah pada rilis berikutnya.
- Linux x64 dibangun oleh CI; verifikasi di mesin Linux sungguhan belum
  dilakukan. macOS belum didukung.

### Ditambahkan

- Fondasi migrasi Rust (fase F0–F1): workspace `rust/`, biner `velanawa` yang
  menghasilkan `--version`, `about`, dan `config` identik dengan implementasi
  Node (diverifikasi `npm run parity`), resolusi direktori per OS dengan
  override `VELANAWA_*_DIR`, serta baca/tulis `config.json` (schema 1, atomik,
  migrasi + backup `.bak-*`) yang kompatibel dua arah. `doctor` tersedia
  (melaporkan `Runtime` alih-alih `Node.js`), dan launcher `npm/bin/cli.js`
  mendeteksi OS/arsitektur lalu meneruskan stdio. Distribusi npm belum berubah;
  perintah provider/model/session/skill/mcp masih dijalankan implementasi Node.

## [1.2.0] — 2026-12-18

Rilis UI terminal penuh: layar alternatif, menu `/`, sidebar dua halaman,
agent yang saling mendelegasikan dengan animasi kerja, lampiran semua jenis
file, browser internal, integrasi VS Code, dan paritas output terminal.

### Ditambahkan

- `velanawa new <folder>`: project baru wajib folder; folder dibuat,
  `AGENTS.md` disiapkan, lalu sesi dimulai di dalamnya. Folder absolut atau
  yang sudah berisi file ditolak.
- Menu perintah `/` langsung di bawah baris input (hanya pada TTY).
- `/effort low|medium|high|max` yang benar-benar mengubah anggaran iterasi,
  panggilan tool, retry, dan timeout agent.
- `/mode build|plan`: mode plan menolak semua tool yang mengubah workspace.
- `/sessions`: daftar sesi tersimpan.
- `/agent build|plan|lead|explorer|reviewer|editor`: peran yang memimpin sesi;
  agent baca-saja otomatis memaksa mode plan dan `lead` mendelegasikan lewat
  `subagent_run`.
- `/sidebar sessions|agents`: halaman 1 berisi setting + sesi tersimpan,
  halaman 2 berisi semua agent dan agent aktif, plus penanda `◐` dan objective
  untuk agent yang sedang memegang tugas.
- Animasi kerja agent pada TTY: satu baris berputar (`⠋ ⚒ build · berpikir`)
  tampil saat menunggu token pertama dan saat tool berjalan, lalu bersih sendiri.
  Delegasi `subagent_run` dicetak sebagai `✦ lead → ⌕ explorer · <objective>`.
  Non-TTY tidak menulis frame apa pun.
- Papan tugas antar-agent: satu agent hanya memegang satu tugas, dan delegasi
  kedua ke agent yang masih sibuk ditolak dengan pesan jelas (bukan diam-diam
  menimpa tugas lama).
- Paritas terminal untuk `run_shell`: pada TTY, output command mengalir langsung
  dengan prefiks `│ ` selama proses berjalan, lalu ringkasan hasil tool tetap
  dicetak seperti biasa. Output non-TTY tidak berubah dan tetap bebas escape
  sequence; byte di luar budget tidak pernah dialirkan.
- Sesi interaktif berjalan di layar penuh (alternate screen) dengan baris status
  `mode · effort · model · folder`; non-TTY tetap tanpa escape sequence.
- `/attach` + `/detach`: lampiran semua jenis file (termasuk `mp4`, `pdf`,
  arsip). Teks ≤ 64 KB di-inline, biner dirujuk lewat path; lampiran terpakai
  sekali lalu dibuang.
- `fetch_url`: browser internal dengan permission `network` (selalu `ask`),
  HTTPS saja, anti-SSRF, HTML diubah menjadi teks.
- `open_in_vscode`: hanya terdaftar saat sesi berjalan di terminal VS Code,
  permission `shell`, path di luar workspace ditolak.
- Setelah `/connect`, nama model diminta bila endpoint tidak mengembalikan
  daftar model.

### Diubah

- Persetujuan penghapusan file meminta path persis diketik ulang; `yes` tidak
  cukup dan salah ketik berarti batal.

## [1.1.3] — 2026-12-18

Penerbitan pertama lewat trusted publishing (OIDC) sekaligus perbaikan `bin`.

### Diperbaiki

- `bin` ditulis tanpa awalan `./`. npm 11 menormalkan entri yang diawali `./`
  saat publish dan mencetak peringatan `"bin[velanawa]" script name ... was
  invalid and removed`, sehingga shim `velanawa` berisiko tidak dibuat pada
  instalasi global.

## [1.1.2] — 2026-12-18

Penerbitan ke npm kini sepenuhnya lewat trusted publishing (OIDC).

### Diubah

- `.github/workflows/publish.yml` tidak lagi memakai `NPM_TOKEN`. Autentikasi
  memakai `id-token: write` milik GitHub Actions, sehingga tidak ada token
  panjang yang perlu disimpan atau dirotasi.
- Workflow menaikkan npm ke versi terbaru lebih dulu karena trusted publishing
  membutuhkan npm ≥ 11.5.

## [1.1.1] — 2026-12-18

Rilis publik: lisensi MIT dan publikasi otomatis ke npm.

### Diubah

- Lisensi menjadi **MIT**. Notice kepemilikan tetap wajib dipertahankan:
  `© 2026 Velanawa · Dibuat oleh Xavier · MIT License · VLNW-XVR-20261214`.
- `package.json` memuat `license: MIT`, `repository`, `homepage`, dan `bugs`
  sehingga halaman npm menautkan ke repo GitHub.
- `.github/workflows/publish.yml` menerbitkan paket ke npm saat GitHub Release
  dipublikasikan, memakai **trusted publishing (OIDC)** tanpa token.

## [1.1.0] — 2026-12-18

Menghubungkan endpoint bisa dilakukan dari dalam sesi dengan `/connect`.

### Ditambahkan

- **`/connect`**: `/connect` menampilkan daftar endpoint siap pakai,
  `/connect <nama>` mendaftarkannya, dan
  `/connect custom <id> <protokol> <base-url> [NAMA_VARIABEL]` menerima endpoint
  lain yang mengikuti protokol yang didukung.
- Preset bawaan: `deepseek`, `claude`, `openai`, `9router`, `openrouter`, `groq`,
  `mistral`, `xai`, `gemini`, `ollama`, dan `lmstudio`.
- Setelah `/connect`, daftar model diambil dari endpoint. Model pertama dipilih
  sebagai default hanya bila belum ada default sebelumnya.
- Bila variabel API key belum diset, key boleh ditempel sekali saat `/connect`;
  nilainya hanya ada di memory sesi dan tidak pernah ditulis ke disk.

## [1.0.0] — 2026-12-18

Rilis publik pertama. Dapat dipasang dengan `npm install -g velanawa`.

### Ditambahkan

- CLI `velanawa` dengan `about`, `config`, `doctor`, `provider`, `model`,
  `session`, `skill`, `mcp`, dan sesi interaktif.
- Provider `openai-chat` dan `anthropic-messages` dengan streaming, tool call,
  usage, discovery model, serta penanganan error terklasifikasi.
- **Endpoint tanpa API key**: `provider add … --no-auth` untuk server model
  lokal atau gateway internal; header auth tidak dikirim sama sekali.
- Agent runtime: loop model↔tool, policy engine (allow/ask/deny), approval
  interaktif yang fail closed tanpa TTY, budget iterasi/tool/waktu/output.
- Tool filesystem (list/read/search/create/edit/patch/delete) dengan batas
  workspace, penolakan traversal/symlink escape, backup, dan diff.
- Tool shell dengan approval, allowlist environment, timeout, dan kill process
  tree; tool git read-only; planner dan verifikasi.
- Session JSONL append-only, resume, redaksi secret, compaction.
- Skills (instruksi berlabel) dan MCP client stdio.
- Fallback provider yang aman, subagent dengan allowlist keras, compaction
  aktif, dan tampilan usage jujur.
- Packaging: `npm pack`, checksum SHA-256, cek lisensi dependency runtime,
  secret scan, dan instalasi bersih + smoke artefak.

### Keamanan

- Tidak ada telemetry tersembunyi.
- Secret disimpan sebagai referensi `env:NAMA`; nilai secret tidak pernah
  ditulis ke konfigurasi, session, atau log.
- Semua eksekusi tool melewati policy engine; tanpa approval, aksi `ask`
  ditolak.

### Diketahui belum ada

- Tool write git (stage/commit/branch/push).
- Extension API/plugin arbitrary.
- Routing model per jenis task dan anggaran biaya lintas run.
- Installer native (MSI/pkg/deb) dan auto-update.

---

<sub><sup>© 2026 Velanawa · Dibuat oleh Xavier · MIT License · VLNW-XVR-20261214 · Lihat LICENSE.md</sup></sub>
