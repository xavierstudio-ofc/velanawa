<!-- © 2026 Velanawa · Dibuat oleh Xavier · MIT License · VLNW-XVR-20261214 · Lihat LICENSE.md -->

# Packaging dan rilis Velanawa

Dokumen ini merinci cara membuat artifact, memasang, dan menghapus Velanawa.

## Platform yang diuji

| Platform                   | Status                                                 |
| -------------------------- | ------------------------------------------------------ |
| Windows x64 (Node 26.13.1) | diuji: pack, checksum, instalasi bersih, smoke artefak |
| Linux x64 / macOS arm64    | **belum diuji** — jangan diklaim didukung              |

Artifact adalah **paket npm** (`velanawa-1.3.1.tgz`) berisi launcher
(`npm/bin/cli.js`), biner Rust untuk tiap platform yang dibundel
(`npm/bin/<os>-<arch>/`), JavaScript hasil build (`dist/`), `LICENSE.md`,
`THIRD_PARTY_NOTICES.md`, dan `CHANGELOG.md`. Pengguna hanya memerlukan Node.js
≥ 22 untuk menjalankan launcher; perintah sebenarnya dijalankan biner Rust.

## Membuat artifact

```bash
npm ci
npm run rust:build     # biner Windows x64 (atau target host)
npm run bundle         # salin ke npm/bin/<os>-<arch>/
npm run release
```

Untuk rilis lintas platform, salin biner hasil CI lebih dulu:

```bash
node scripts/bundle-rust.mjs \
  --biner win32-x64=./velanawa.exe \
  --biner linux-x64=./velanawa
```

`npm run release` menjalankan berurutan dan berhenti pada kegagalan pertama:

1. build bersih (`npm run build`);
2. biner Rust: `rust:build` bila binary belum ada, lalu `bundle`;
3. `npm pack` ke `artifacts/`;
4. verifikasi isi paket: `package.json`, `LICENSE.md`,
   `THIRD_PARTY_NOTICES.md`, `dist/cli/main.js`, `npm/bin/cli.js`, dan satu
   biner per platform yang dibundel wajib ada; `.env`, `*.pem`, `*.key`,
   `*.p12`, `*.pfx`, dan `node_modules/` wajib tidak ada;
5. checksum SHA-256 → `artifacts/SHA256SUMS.txt`;
6. cek lisensi dependency runtime (`commander`, `zod`, transitif) terhadap
   allowlist (MIT/ISC/Apache-2.0/BSD/0BSD/Unlicense/CC0/BlueOak);
7. secret scan pola `sk-…`, `ghp_…`, `AKIA…`, private key;
8. instalasi bersih dari tarball ke direktori sementara, lalu smoke lewat
   launcher: `--version` (notice kepemilikan), `about` (status + lisensi),
   `--help` (perintah inti).

Output akhir:

```text
RELEASE OK: velanawa-1.3.1.tgz · sha256 <64 hex>
```

## Menerbitkan ke npm

**Otomatis (utama).** Buat GitHub Release dari tag `v<versi>`; workflow
`publish.yml` menjalankan quality gate lalu menerbitkan paket. Autentikasinya
memakai **trusted publishing (OIDC)** — tanpa token dan tanpa secret.

Sekali saja, di npmjs.com → halaman paket `velanawa` → **Settings** →
**Trusted Publisher** → **GitHub Actions**:

```text
Organization : xavierstudio-ofc
Repository   : velanawa
Workflow     : publish.yml
Environment  : (kosong)
```

Syaratnya npm ≥ 11.5 di runner; workflow sudah menaikkan npm sendiri. Bila versi
di `package.json` sudah ada di registry, langkah publish dilewati dengan sukses.

**Manual (bila perlu).**

```bash
npm login                      # akun pemilik paket "velanawa"
npm publish --otp=<6 digit>    # OTP wajib bila akun memakai 2FA
```

`package.json` dikonfigurasi agar yang terkirim hanya `dist`, `npm/bin`
(launcher + biner per platform), `LICENSE`, `LICENSE.md`,
`THIRD_PARTY_NOTICES.md`, dan `CHANGELOG.md`. Jangan menambahkan folder
pengembangan ke `files`.

Setelah publikasi, pengguna memasang dengan:

```bash
npm install -g velanawa
```

## Verifikasi checksum

PowerShell:

```powershell
Get-FileHash .\artifacts\velanawa-1.3.1.tgz -Algorithm SHA256
```

POSIX:

```bash
sha256sum -c artifacts/SHA256SUMS.txt
```

## Instalasi

Dari tarball (offline, tanpa registry):

```bash
npm install -g ./artifacts/velanawa-1.3.1.tgz
velanawa --version
```

Tanpa instalasi global:

```bash
npm install ./artifacts/velanawa-1.3.1.tgz
npx velanawa --version
```

Dari source:

```bash
npm ci
npm run rust:build
npm run bundle
node npm/bin/cli.js --version
```

Implementasi Node asli masih bisa dijalankan langsung untuk pembanding parity:
`node dist/cli/main.js --version`.

## Uninstall

```bash
npm uninstall -g velanawa
```

Data pengguna **tidak** dihapus otomatis. Lokasi default:

| OS      | Lokasi                                                                                          |
| ------- | ----------------------------------------------------------------------------------------------- |
| Windows | `%APPDATA%\Velanawa`, `%LOCALAPPDATA%\Velanawa`                                                 |
| macOS   | `~/Library/Application Support/Velanawa`, `~/Library/Caches/Velanawa`                           |
| Linux   | `~/.config/velanawa`, `~/.local/share/velanawa`, `~/.cache/velanawa`, `~/.local/state/velanawa` |

Lokasi nyata selalu bisa dilihat dengan `velanawa config`. Override
`VELANAWA_CONFIG_DIR`/`VELANAWA_DATA_DIR`/`VELANAWA_CACHE_DIR`/`VELANAWA_LOG_DIR`
memindahkan data.

Data yang tersimpan: `config.json` (tanpa secret), `mcp.json`, `sessions/*.jsonl`,
dan log. API key disimpan sebagai referensi `env:NAMA` — nilai secret tetap di
environment Anda, bukan di folder ini.

## Known issues rilis 1.3.1

- Diuji lokal hanya Windows x64; biner Linux x64 dibangun oleh CI dan belum
  diverifikasi di mesin Linux sungguhan.
- macOS (arm64/x64) belum dibangun maupun diuji — jangan diklaim didukung.
- Belum ada installer native (MSI/PKG/DEB) atau auto-update.
- Tool git tulis (stage/commit/push) belum ada.
- Verifikasi prompt approval di TTY sungguhan masih perlu dilakukan pemilik.
- `npm run release` menulis `artifacts/`; folder itu tidak masuk sumber.

## Checklist rilis

- [x] versi dan changelog benar (`1.3.1`, `CHANGELOG.md`);
- [x] build bersih berhasil;
- [x] unit/integration test lulus;
- [x] artifact smoke test lulus (instalasi bersih);
- [x] secret scan lulus;
- [x] dependency licenses diperiksa;
- [x] notices disertakan (`LICENSE.md`, `THIRD_PARTY_NOTICES.md`);
- [x] docs instalasi diperbarui (dokumen ini);
- [x] known issues dicatat;
- [x] checksum diterbitkan (`artifacts/SHA256SUMS.txt`).

---

<sub><sup>© 2026 Velanawa · Dibuat oleh Xavier · MIT License · VLNW-XVR-20261214</sup></sub>
