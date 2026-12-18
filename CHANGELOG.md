<!-- © 2026 Velanawa · Dibuat oleh Xavier · MIT License · VLNW-XVR-20261214 · Lihat LICENSE.md -->

# Changelog — Velanawa

Format mengikuti [Keep a Changelog](https://keepachangelog.com/); versi mengikuti
Semantic Versioning.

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
