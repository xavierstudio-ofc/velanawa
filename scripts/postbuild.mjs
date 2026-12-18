// © 2026 Velanawa · Dibuat oleh Xavier · All Rights Reserved · VLNW-XVR-20261214

/**
 * Pasca-build: memberi shebang pada entry CLI dan (di Unix) izin eksekusi.
 *
 * Shebang ditempatkan di sini agar source `src/cli/main.ts` tetap diawali
 * notice kepemilikan pada baris pertama.
 */

import { chmodSync, readFileSync, writeFileSync } from 'node:fs';

const SHEBANG = '#!/usr/bin/env node\n';
const entry = new URL('../dist/cli/main.js', import.meta.url);

const original = readFileSync(entry, 'utf8');
if (!original.startsWith('#!')) {
  writeFileSync(entry, `${SHEBANG}${original}`, 'utf8');
}

if (process.platform !== 'win32') {
  chmodSync(entry, 0o755);
}

process.stdout.write('postbuild: shebang CLI siap (dist/cli/main.js)\n');
