<!-- © 2026 Velanawa · Dibuat oleh Xavier · MIT License · VLNW-XVR-20261214 · Lihat LICENSE.md -->

# THIRD PARTY NOTICES — Velanawa

Produk: **Velanawa** · Pemilik: **Xavier** · ID lisensi: `VLNW-XVR-20261214`

Dokumen ini mencatat dependency pihak ketiga yang benar-benar terdistribusi.
Notice dan lisensi asli setiap paket tetap berlaku dan tidak boleh dihapus.

## Yang terdistribusi

Paket npm **hanya** berisi launcher JavaScript kecil (`npm/bin/cli.js`) dan biner
Rust per platform. Launcher tidak memakai dependency npm apa pun — hanya modul
bawaan Node (`child_process`, `fs`, `module`, `path`, `url`), sehingga tidak ada
pustaka pihak ketiga yang ikut terpaket di sisi JavaScript.

Biner Rust adalah tempat seluruh logika produk. Daftar crate beserta lisensinya
dibaca langsung dari metadata cargo, bukan dari daftar manual:

```bash
cargo metadata --format-version 1 --manifest-path rust/Cargo.toml
```

Ringkasan lisensi crate (per 2026-12-19, 181 crate termasuk transitif):
MIT, Apache-2.0 (sebagian dengan LLVM-exception), BSD-3-Clause, ISC, Zlib,
Unicode-3.0, CDLA-Permissive-2.0, BSL-1.0, LGPL-2.1-or-later, Unlicense.

`npm run release` menggagalkan rilis bila ada crate di luar allowlist proyek,
sehingga daftar ini tidak bisa basi tanpa ketahuan. Untuk teks lisensi lengkap
tiap crate, lihat `LICENSE` di dalam direktori crate pada registry crates.io.

## Perkakas pengembangan (tidak terdistribusi)

`prettier` (MIT) hanya dipakai untuk memformat berkas; sisanya adalah toolchain
Rust (`cargo`, `rustfmt`, `clippy`) yang tidak ikut ke dalam paket.

## Pernyataan clean-room

Velanawa tidak memakai, membundel, atau mewarisi kode runtime **OpenCode** maupun
**Claude Code**. Dependency di atas adalah pustaka umum, bukan komponen produk
pesaing.

## Kewajiban distribusi

Saat artefak dikirim ke pengguna:

1. Sertakan file ini dan `LICENSE.md` di dalam artefak.
2. Sertakan teks lisensi lengkap setiap komponen yang ikut terdistribusi.
3. Jangan menghapus notice `© 2026 Velanawa · Dibuat oleh Xavier · MIT License · VLNW-XVR-20261214`.
