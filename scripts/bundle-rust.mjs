// © 2026 Velanawa · Dibuat oleh Xavier · MIT License · VLNW-XVR-20261214

/**
 * Menyalin biner Rust ke `npm/bin/<os>-<arch>/` supaya paket npm benar-benar
 * membawa executable — pengguna tidak perlu Rust maupun Node selain untuk
 * menjalankan launcher satu baris.
 *
 * Tanpa argumen: menyalin build lokal (`rust/target/release`).
 * Untuk rilis lintas platform:
 *   node scripts/bundle-rust.mjs --biner win32-x64=./velanawa.exe \
 *                                --biner linux-x64=./velanawa
 */

import { chmodSync, copyFileSync, existsSync, mkdirSync, rmSync } from 'node:fs';
import { basename, join } from 'node:path';
import { fileURLToPath } from 'node:url';

const root = fileURLToPath(new URL('..', import.meta.url));

/** @type {Array<{ key: string, source: string }>} */
const entries = [];
for (let index = 0; index < process.argv.length; index += 1) {
  if (process.argv[index] !== '--biner') {
    continue;
  }
  const value = process.argv[index + 1] ?? '';
  const separator = value.indexOf('=');
  if (separator <= 0) {
    console.error(`Argumen --biner harus berbentuk <os>-<arch>=<path>: ${value}`);
    process.exit(1);
  }
  entries.push({ key: value.slice(0, separator), source: value.slice(separator + 1) });
}

if (entries.length === 0) {
  const binaryName = process.platform === 'win32' ? 'velanawa.exe' : 'velanawa';
  entries.push({
    key: `${process.platform}-${process.arch}`,
    source: join(root, 'rust', 'target', 'release', binaryName),
  });
}

for (const { key, source } of entries) {
  if (!existsSync(source)) {
    console.error(`Biner Rust tidak ditemukan: ${source}`);
    console.error('Bangun dulu: npm run rust:build');
    process.exit(1);
  }

  const targetDir = join(root, 'npm', 'bin', key);
  rmSync(targetDir, { recursive: true, force: true });
  mkdirSync(targetDir, { recursive: true });

  const target = join(targetDir, basename(source));
  copyFileSync(source, target);
  if (!key.startsWith('win32-')) {
    chmodSync(target, 0o755);
  }
  console.error(`Biner ${key} disalin: ${target}`);
}
