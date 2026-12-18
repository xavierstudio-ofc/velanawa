<!-- © 2026 Velanawa · Dibuat oleh Xavier · All Rights Reserved · VLNW-XVR-20261214 · Lihat LICENSE.md -->

# THIRD PARTY NOTICES — Velanawa

Produk: **Velanawa** · Pemilik: **Xavier** · ID lisensi: `VLNW-XVR-20261214`

Dokumen ini mencatat dependency pihak ketiga yang benar-benar terpasang pada repository
(per 2026-12-16, dari `node_modules/*/package.json`). Notice dan lisensi asli setiap paket
tetap berlaku dan tidak boleh dihapus.

**Dependency runtime:** 2 (`commander`, `zod`). Sisanya `devDependencies` yang hanya dipakai saat
pengembangan, pengujian, dan build.

| Paket | Versi | Lisensi | Jenis | Repositori |
|---|---|---|---|---|
| `commander` | 15.1.0 | MIT | runtime | https://github.com/tj/commander.js |
| `zod` | 4.6.7 | MIT | runtime | https://github.com/colinhacks/zod |
| `@eslint/js` | 10.0.1 | MIT | dev | https://github.com/eslint/eslint |
| `@types/node` | 26.6.12 | MIT | dev | https://github.com/DefinitelyTyped/DefinitelyTyped |
| `eslint` | 10.17.0 | MIT | dev | https://github.com/eslint/eslint |
| `globals` | 17.15.0 | MIT | dev | https://github.com/sindresorhus/globals |
| `prettier` | 3.10.3 | MIT | dev | https://github.com/prettier/prettier |
| `typescript` | 6.0.3 | Apache-2.0 | dev | https://github.com/microsoft/TypeScript |
| `typescript-eslint` | 8.76.0 | MIT | dev | https://github.com/typescript-eslint/typescript-eslint |
| `vitest` | 5.1.2 | MIT | dev | https://github.com/vitest-dev/vitest |

Transitive dependency ikut tercatat pada `package-lock.json`; lisensinya dapat diperiksa dengan
`npm query ':attr(license)'` atau `npx license-checker --summary` sebelum rilis.

## Pernyataan clean-room

Velanawa tidak memakai, membundel, atau mewarisi kode runtime **OpenCode** maupun **Claude Code**.
Dependency di atas adalah perkakas pengembangan umum, bukan komponen produk pesaing.

## Kewajiban distribusi

Saat Fase 10 (packaging) menghasilkan artefak yang dikirim ke pengguna:

1. Sertakan file ini dan `LICENSE.md` di dalam artefak.
2. Sertakan teks lisensi lengkap setiap dependency yang ikut terdistribusi (bila ada).
3. Jangan menghapus notice `© 2026 Velanawa · Dibuat oleh Xavier · All Rights Reserved · VLNW-XVR-20261214`.
