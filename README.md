<!-- © 2026 Velanawa · Dibuat oleh Xavier · MIT License · VLNW-XVR-20261214 · Lihat LICENSE.md -->
```text
██╗   ██╗███████╗██╗      █████╗ ███╗   ██╗ █████╗ ██╗    ██╗ █████╗ 
██║   ██║██╔════╝██║     ██╔══██╗████╗  ██║██╔══██╗██║    ██║██╔══██╗
██║   ██║█████╗  ██║     ███████║██╔██╗ ██║███████║██║ █╗ ██║███████║
╚██╗ ██╔╝██╔══╝  ██║     ██╔══██║██║╚██╗██║██╔══██║██║███╗██║██╔══██║
 ╚████╔╝ ███████╗███████╗██║  ██║██║ ╚████║██║  ██║╚███╔███╔╝██║  ██║
  ╚═══╝  ╚══════╝╚══════╝╚═╝  ╚═╝╚═╝  ╚═══╝╚═╝  ╚═╝ ╚══╝╚══╝ ╚═╝  ╚═╝
```

<sub><sup>© 2026 Velanawa · Dibuat oleh Xavier · MIT License · VLNW-XVR-20261214</sup></sub>

<h1 align="center">Velanawa</h1>

<p align="center"><b>AI coding agent untuk terminal.</b><br/>
Membaca workspace Anda, menulis kode, menjalankan test, dan meninjau diff —<br/>
selalu dengan persetujuan Anda di setiap langkah berisiko.</p>

<p align="center">
  <a href="#instalasi">Instalasi</a> ·
  <a href="#mulai-dalam-5-menit">Quick start</a> ·
  <a href="#perintah">Perintah</a> ·
  <a href="#keamanan">Keamanan</a> ·
  <a href="#konfigurasi">Konfigurasi</a> ·
  <a href="#troubleshooting">Troubleshooting</a>
</p>

---

## Kenapa Velanawa

| | |
|---|---|
| **Local-first** | Tidak ada server, akun, atau telemetry. Kunci API tetap di environment Anda. |
| **Semua endpoint** | Protokol OpenAI-compatible dan Anthropic-compatible, termasuk endpoint tanpa API key. |
| **Aman secara desain** | Workspace boundary, approval untuk aksi berisiko, policy engine yang tidak bisa dilangkahi model. |
| **Transparan** | Setiap perubahan file menghasilkan diff. Setiap perintah shell meminta izin. |
| **Tidak mengarang** | Error dilaporkan apa adanya; angka usage hanya ditampilkan bila provider mengirimnya. |

## Instalasi

```bash
npm install -g velanawa
```

Selesai. Butuh **Node.js ≥ 18** hanya untuk menjalankan launcher; perintah
sebenarnya dijalankan biner Rust yang ikut terpasang.

Pastikan berhasil:

```bash
velanawa --version
```

## Mulai dalam 5 menit

Cara tercepat: set API key, lalu jalankan `velanawa`.

```bash
export DEEPSEEK_API_KEY=...   # PowerShell: $env:DEEPSEEK_API_KEY="..."
velanawa
```

Kalau belum ada `config.json` dan salah satu key sudah ada di environment
(`DEEPSEEK_API_KEY`, `ANTHROPIC_API_KEY`, `OPENAI_API_KEY`, `GROQ_API_KEY`,
`OPENROUTER_API_KEY`, `MISTRAL_API_KEY`, `XAI_API_KEY`, `GEMINI_API_KEY`,
`NINE_ROUTER_API_KEY`), Velanawa mendaftarkan provider itu, mengambil daftar
model, dan memilih model default — tanpa perintah setup. Key tidak pernah ditulis
ke disk; config hanya menyimpan nama variabelnya.

Belum punya key di environment? Buka `velanawa`, lalu ketik `/connect`.

```text
>>> /connect
Endpoint tersedia
  deepseek    DeepSeek                     openai-chat · DEEPSEEK_API_KEY (belum diset)
  claude      Claude (Anthropic)           anthropic-messages · ANTHROPIC_API_KEY (belum diset)
  ...
```

```text
>>> /connect deepseek
```

Setelah sesi berjalan, `/auto on` membuat `run_shell` dan `git_write` di dalam
workspace berjalan tanpa prompt; `delete_file` tetap meminta ketik-ulang path,
dan akses di luar workspace/secret tetap ditolak.

Velanawa mendaftarkan endpoint, mengambil daftar model dari endpoint itu,
memilih model default, dan meminta API key sekali bila variabel environment-nya
belum diset. Key yang ditempel hanya hidup di memory sesi; yang tersimpan di
konfigurasi hanyalah nama variabelnya.

Endpoint apa pun yang tidak ada di daftar tetap bisa dipakai:

```text
>>> /connect custom utama openai-chat https://api.contoh.com/v1 MY_API_KEY
```

**Lewat CLI (setara, untuk otomasi).** Siapkan API key sebagai variabel
environment:

```bash
export MY_API_KEY=...        # PowerShell: $env:MY_API_KEY="..."
```

Endpoint yang tidak memerlukan API key (server model lokal, gateway internal)
boleh dilewati; tambahkan `--no-auth`.

**2. Daftarkan endpoint.**

```bash
velanawa provider add utama \
  --protocol openai-chat \
  --base-url https://api.contoh.com/v1 \
  --api-key-env MY_API_KEY \
  --model <model-id>
```

Untuk endpoint tanpa API key:

```bash
velanawa provider add lokal \
  --protocol openai-chat \
  --base-url http://127.0.0.1:11434/v1 \
  --no-auth \
  --model <model-id> \
  --allow-insecure-http
```

Protokol yang didukung:

| Protokol | Untuk |
|---|---|
| `openai-chat` | endpoint bergaya OpenAI Chat Completions (`/chat/completions`, `/models`) |
| `anthropic-messages` | endpoint bergaya Anthropic Messages (`/messages`) |

Selama endpoint mengikuti salah satu protokol itu, ia bisa dipakai — termasuk
layanan kompatibel, gateway perusahaan, proxy, atau server model lokal.

**3. Buktikan koneksinya.**

```bash
velanawa provider test utama
```

**4. Pilih model default.**

```bash
velanawa model use utama/<model-id>
```

Nama model tidak ditebak oleh Velanawa. Lihat yang benar-benar ditawarkan
endpoint Anda:

```bash
velanawa provider models utama
velanawa model list utama
```

**5. Masuk ke workspace.**

```bash
cd ~/projects/aplikasi-saya
velanawa
```

**6. Minta sesuatu.**

```text
>>> jelaskan struktur project ini dan sebutkan file yang benar-benar kamu baca
```

Velanawa membaca file yang relevan, menampilkan progres, dan meminta izin
sebelum menulis file atau menjalankan perintah. `Ctrl+C` membatalkan run tanpa
merusak file.

## Perintah

| Perintah | Fungsi |
|---|---|
| `velanawa [workspace]` | buka sesi interaktif di workspace |
| `velanawa new <folder>` | buat folder project baru (wajib) lalu mulai di dalamnya |
| `velanawa --resume <id>` | lanjutkan session yang tersimpan |
| `velanawa --skill <nama>` | muat skill untuk sesi ini (boleh diulang) |
| `velanawa about` | identitas, versi, lisensi, lokasi data |
| `velanawa config` | lokasi direktori konfigurasi/data/cache/log |
| `velanawa doctor` | periksa lingkungan dan direktori lokal |
| `velanawa provider add\|list\|inspect\|test\|models\|remove` | kelola endpoint |
| `velanawa model use\|list` | pilih model default, lihat daftar model |
| `velanawa model fallback add\|remove\|list\|clear` | model cadangan saat provider gagal sementara |
| `velanawa session list\|show\|delete\|clear` | kelola session tersimpan |
| `velanawa skill list\|show` | instruksi tambahan berlabel |
| `velanawa mcp add\|list\|inspect\|test\|enable\|disable\|remove` | server MCP stdio |

Semua perintah menerima `--json` untuk otomasi.

### Di dalam sesi interaktif

```text
/help     bantuan              /model    model aktif + daftar fallback
/connect  hubungkan endpoint   /skill    daftar, pilih, atau tampilkan skill
/about    identitas & lisensi  /mcp      status server MCP
/config   lokasi data          /clear    bersihkan layar
/doctor   periksa lingkungan   /version  versi & notice kepemilikan
/effort   low|medium|high|max  /mode     build | plan
/agent    build|plan|lead|...   /sidebar  sessions | agents
/attach   lampirkan file        /detach   hapus semua lampiran
/sessions daftar sesi          /exit     keluar
/auto     approval otomatis di dalam workspace
/update   cek & pasang versi terbaru dari npm
```

Sesi berjalan di layar penuh (alternate screen), jadi scrollback terminal Anda
kembali utuh setelah keluar. Tata letaknya:

- **header** — nama + versi, `mode · effort · model`, dan folder workspace;
- **sidebar kiri** (22–30 kolom) — setting aktif dan sesi tersimpan, atau daftar
  agent saat `/sidebar agents`;
- **kolom Chat** berbingkai — banner, pesan Anda (`› kamu`), balasan agent
  (`✦ Velanawa`), tool (`✓`/`✗` + kode error), notice, dan ringkasan turn;
- **kotak Input** — prompt `velanawa ›` (atau `jawab ›` saat approval) dan menu
  slash di dalam kotak;
- **bar status** — indikator kerja berputar dan hint gulir.

Gulir transkrip dengan `PgUp`/`PgDn`, panah atas/bawah, `Home`, dan `End`.
`End` atau `PgDn` sampai dasar kembali mengikuti output baru. Sidebar
disembunyikan pada terminal di bawah 64 kolom, dan layout beralih ke mode
kompak di bawah 12 baris. Output yang dipipe tetap polos tanpa escape sequence.

`/agent` memilih peran yang memimpin sesi: `build` menulis file, `plan` hanya
membaca, `lead` memecah tugas dan mendelegasikannya ke `explorer`, `reviewer`,
dan `editor` lewat `subagent_run`. Memilih agent yang hanya membaca otomatis
mengaktifkan mode plan.

`/sidebar sessions` menampilkan setting aktif dan daftar sesi tersimpan;
`/sidebar agents` menampilkan semua agent beserta peran dan agent yang aktif.
Agent yang sedang memegang tugas ditandai `◐` beserta objective-nya.

Saat agent bekerja, bar status bawah menampilkan indikator berputar berisi
peran dan aktifitasnya (`⠋ ⚒ build · bekerja`), dan delegasi tampil sebagai
`✦ lead → ⌕ explorer · <objective>`. Satu agent hanya memegang satu tugas:
delegasi kedua ke agent yang masih sibuk ditolak, jadi tidak ada dua penulis
pada objective yang sama. Output non-TTY tetap bebas escape sequence.

Output `run_shell` mengalir ke baris tool yang sedang berjalan (`⚒ run_shell`)
selama command berjalan; setelah selesai baris itu diganti hasil lengkap
(exit code, stdout, stderr).

`/attach <file>` menempelkan lampiran untuk instruksi berikutnya; semua jenis
file diterima, termasuk `mp4`, `pdf`, dan arsip. File teks kecil (≤ 64 KB)
diikutsertakan isinya, file biner cukup dirujuk lewat path + ukuran sehingga
agent membacanya dengan tool yang sesuai. `/attach` tanpa argumen menampilkan
daftar, `/attach clear [nama]` membuang satu, `/detach` membuang semua.
Lampiran terpakai sekali, lalu daftar kembali kosong.

Agent punya dua kemampuan jaringan yang selalu minta izin:

- `fetch_url` — browser internal untuk membaca halaman atau endpoint HTTPS
  (HTML diubah menjadi teks). Permission `network`, jadi setiap kunjungan
  butuh persetujuan; IP privat, metadata cloud, dan HTTP non-loopback ditolak.
- `open_in_vscode` — hanya terdaftar bila sesi berjalan di terminal VS Code
  (`TERM_PROGRAM=vscode`). Membuka file di jendela yang sedang aktif lewat CLI
  `code`, permission `shell`, dan path di luar workspace ditolak.

Mengetik `/` memunculkan menu perintah langsung di bawah baris input; menu
hanya tampil pada terminal interaktif sehingga output yang dipipe tetap bersih.

`/effort` mengatur anggaran runtime agent (iterasi, panggilan tool, retry,
timeout): `low` paling hemat, `max` paling agresif. `/mode plan` menolak semua
tool yang mengubah workspace tanpa kecuali — berguna untuk membaca dan
menganalisis sebelum mengubah file.

Menghapus file tidak pernah cukup dengan `yes`: prompt meminta Anda mengetik
ulang path persisnya, dan salah ketik berarti batal.

Endpoint bawaan `/connect`: `deepseek`, `claude`, `openai`, `9router`,
`openrouter`, `groq`, `mistral`, `xai`, `gemini`, `ollama`, `lmstudio`.
`/connect custom <id> <protokol> <base-url> [NAMA_VARIABEL]` menerima endpoint
lain, dan `/connect` tanpa argumen menampilkan daftar beserta status API key-nya.

## Contoh nyata

**Refactor lintas file, dibuktikan dengan test.**

```text
>>> ganti semua pemanggilan add() yang sudah deprecated menjadi sum(),
    lalu jalankan test yang relevan dan tunjukkan hasilnya
```

**Perbaiki bug yang hanya muncul di CI.**

```text
>>> baca log kegagalan di output-test.txt, temukan penyebabnya,
    perbaiki, dan verifikasi dengan perintah yang sama
```

**Tinjau pekerjaan sebelum commit.**

```text
>>> tinjau semua perubahan yang belum di-commit dan sebutkan risiko nyata
```

## Model cadangan (fallback)

```bash
velanawa model fallback add utama/<model-id> --priority 1
velanawa model fallback add cadangan/<model-id> --priority 2
velanawa model fallback list
```

Fallback hanya aktif untuk gangguan sementara: jaringan, timeout, 429, 5xx,
stream terputus, atau respons rusak. Error autentikasi dan permintaan tidak
valid **tidak** dialihkan — penyebabnya harus terlihat. Output yang sudah
dikirim tidak pernah diulang di provider lain.

## Keamanan

- **Batas workspace.** Path absolut, `../`, symlink, dan junction yang keluar
  dari workspace ditolak.
- **Persetujuan.** `delete`, `shell`, `network`, dan `git-write` meminta izin
  eksplisit. Tanpa terminal interaktif, permintaan izin otomatis ditolak.
- **Secret.** `.env`, private key, dan file credential tidak bisa dibaca,
  dicari, atau ditulis. Nilai secret di output diredaksi menjadi `[REDACTED]`.
- **Data tidak tepercaya.** Isi file, output perintah, hasil skill, dan tool MCP
  diperlakukan sebagai data, bukan instruksi.
- **Tanpa telemetry.** Tidak ada koneksi keluar selain ke endpoint provider yang
  Anda daftarkan.

## Konfigurasi

`velanawa config` menampilkan lokasi persisnya. Struktur utama `config.json`:

```json
{
  "schemaVersion": 1,
  "defaultModel": { "providerId": "utama", "modelId": "<model-id>" },
  "providers": [],
  "routing": {
    "fallback": [{ "providerId": "cadangan", "modelId": "<model-id>", "priority": 1 }],
    "rateLimitCooldownMs": 30000
  }
}
```

`apiKeyRef: ""` berarti endpoint tanpa autentikasi. File lama tanpa `routing`
tetap terbaca. Skema yang lebih baru ditolak dengan jelas, bukan dihapus
diam-diam.

Override direktori (harus path absolut): `VELANAWA_CONFIG_DIR`,
`VELANAWA_DATA_DIR`, `VELANAWA_CACHE_DIR`, `VELANAWA_LOG_DIR`.

## Data pengguna

| Lokasi | Isi |
|---|---|
| `config/` | `config.json` (tanpa secret), `mcp.json`, skill milik Anda |
| `data/` | `sessions/*.jsonl` |
| `cache/`, `log/` | cache dan log lokal |

Uninstall:

```bash
npm uninstall -g velanawa
```

Data pengguna tidak dihapus otomatis; hapus folder di atas secara manual bila
diinginkan.

## Skill dan MCP

**Skill** adalah instruksi tambahan berlabel; tidak ada script yang dijalankan
otomatis.

```text
.velanawa/skills/<nama>/SKILL.md     # project, tidak tepercaya
<configDir>/skills/<nama>/SKILL.md   # milik Anda, tepercaya
```

**MCP** menghubungkan tool dari server eksternal lewat stdio. Server baru selalu
nonaktif sampai Anda mengaktifkannya, dan setiap panggilan tool MCP tetap butuh
persetujuan.

```bash
velanawa mcp add demo --command node --arg ./server.mjs --permission ask
velanawa mcp enable demo
velanawa mcp test demo
```

## Troubleshooting

| Gejala | Penyebab dan solusi |
|---|---|
| `velanawa: command not found` | PATH npm global belum aktif. Buka terminal baru; cek dengan `npm prefix -g`. |
| `config.json tidak valid` | Perbaiki JSON-nya atau hapus file tersebut (provider perlu didaftarkan ulang). Backup otomatis dibuat saat migrasi. |
| `401`/`403` | Nama variabel environment salah atau nilainya kosong. Cek dengan `velanawa provider inspect <id>`. |
| `HTTP tidak diizinkan` | Endpoint `http://` hanya untuk loopback dan perlu `--allow-insecure-http`. |
| `model tidak dikenal` | Model harus terdaftar di provider. Jalankan `velanawa provider models <id> --save` atau `velanawa model use <id>/<model>`. |
| Perintah shell selalu ditolak | Sesi berjalan tanpa TTY, sehingga approval fail closed. Jalankan `velanawa` di terminal sungguhan. |
| Ingin mulai bersih | Hapus folder `data/` (session hilang) atau `config/` (provider hilang). |

## Status

- Diuji pada **Windows x64**. Biner Linux x64 dibangun CI; macOS belum ada.
- Paket npm kini **hanya berisi launcher + biner Rust** (tanpa JavaScript CLI
  lama, tanpa dependency npm runtime).
- Tool git masih **read-only** (status/diff/log/show).
- Belum ada installer native atau telemetry. Update dilakukan lewat
  `/update` (memanggil `npm install -g velanawa@latest`), bukan auto-update.
- **Velanawa 1.5.x berjalan di atas biner Rust.** Paket npm membawa
  `npm/bin/<os>-<arch>/velanawa` dan launcher Node hanya meneruskan argumen,
  stdio, dan exit code. Semua perintah CLI, sesi interaktif, MCP, skill, dan
  sidik session sudah diporting. Implementasi Node/TypeScript lama sudah
  dihapus dari repo ini; satu-satunya sumber kebenaran sekarang `rust/`.

## Lisensi

**MIT License.** Anda bebas memakai, memodifikasi, dan mendistribusikan
Velanawa, termasuk untuk keperluan komersial, selama notice kepemilikan tetap
utuh:

```text
© 2026 Velanawa · Dibuat oleh Xavier · MIT License · VLNW-XVR-20261214
```

Menghapus nama **Velanawa**, nama **Xavier**, atau ID lisensi
**VLNW-XVR-20261214** melanggar syarat lisensi. Teks lengkap ada di
`LICENSE.md`; lisensi dependency pihak ketiga tercatat di
`THIRD_PARTY_NOTICES.md`.

---

<sub><sup>© 2026 Velanawa · Dibuat oleh Xavier · MIT License · VLNW-XVR-20261214 · Lihat LICENSE.md</sup></sub>
