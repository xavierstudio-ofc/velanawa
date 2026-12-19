#!/usr/bin/env node
// © 2026 Velanawa · Dibuat oleh Xavier · MIT License · VLNW-XVR-20261214

/**
 * Launcher npm untuk biner Rust Velanawa.
 *
 * Tugasnya hanya satu: cari biner yang cocok dengan OS/arsitektur, jalankan
 * dengan seluruh argumen, dan teruskan stdio apa adanya. Tidak ada logika CLI
 * di sini sehingga `--version`, exit code, dan TTY tetap milik biner.
 *
 * Urutan pencarian:
 *   1. VELANAWA_BINARY (path eksplisit, untuk pengujian)
 *   2. biner yang ikut terpaket di `npm/bin/<os>-<arch>/`
 *   3. paket platform `@velanawa/<os>-<arch>` (cadangan, bila dipakai)
 *   4. `rust/target/release/` (build lokal)
 */

import { spawn } from 'node:child_process';
import { existsSync } from 'node:fs';
import { createRequire } from 'node:module';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';

const require = createRequire(import.meta.url);
const here = dirname(fileURLToPath(import.meta.url));
const isWindows = process.platform === 'win32';
const binaryName = isWindows ? 'velanawa.exe' : 'velanawa';
const platformKey = `${process.platform}-${process.arch}`;

/** @returns {string | undefined} */
function resolveBinary() {
  const explicit = process.env.VELANAWA_BINARY;
  if (explicit !== undefined && explicit.length > 0 && existsSync(explicit)) {
    return explicit;
  }

  const bundled = join(here, platformKey, binaryName);
  if (existsSync(bundled)) {
    return bundled;
  }

  try {
    const packageDir = dirname(require.resolve(`@velanawa/${platformKey}/package.json`));
    const packaged = join(packageDir, 'bin', binaryName);
    if (existsSync(packaged)) {
      return packaged;
    }
  } catch {
    // Paket platform tidak terpasang; lanjut ke build lokal.
  }

  const local = join(here, '..', '..', 'rust', 'target', 'release', binaryName);
  return existsSync(local) ? local : undefined;
}

const binary = resolveBinary();

if (binary === undefined) {
  const supported = ['win32-x64', 'linux-x64'];
  console.error(`Velanawa tidak bisa dijalankan: biner untuk ${platformKey} tidak ditemukan.`);
  console.error(`Platform yang didukung saat ini: ${supported.join(', ')}.`);
  console.error('Dari source: cd rust && cargo build --release');
  process.exit(1);
}

const child = spawn(binary, process.argv.slice(2), { stdio: 'inherit' });

child.on('error', (error) => {
  console.error(`Gagal menjalankan biner Velanawa (${binary}): ${error.message}`);
  process.exit(1);
});

// Teruskan sinyal supaya Ctrl-C sampai ke biner, bukan hanya ke launcher.
for (const signal of ['SIGINT', 'SIGTERM']) {
  process.on(signal, () => {
    if (!child.killed) {
      child.kill(signal);
    }
  });
}

child.on('exit', (code, signal) => {
  if (signal !== null) {
    process.kill(process.pid, signal);
    return;
  }

  process.exit(code ?? 1);
});
