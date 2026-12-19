// © 2026 Velanawa · Dibuat oleh Xavier · MIT License · VLNW-XVR-20261214

/**
 * Rilis: build bersih → npm pack → cek isi paket → checksum →
 * cek lisensi dependency runtime → secret scan → instalasi bersih + smoke.
 *
 * Setiap langkah gagal keras (exit 1) agar klaim "lulus" selalu punya bukti.
 * Panduan: docs/release.md.
 */

import { execFileSync } from 'node:child_process';
import { createHash } from 'node:crypto';
import {
  existsSync,
  mkdirSync,
  mkdtempSync,
  readFileSync,
  readdirSync,
  rmSync,
  writeFileSync,
} from 'node:fs';
import { tmpdir } from 'node:os';
import { dirname, join, relative } from 'node:path';
import { fileURLToPath } from 'node:url';

const root = fileURLToPath(new URL('..', import.meta.url));
const artifacts = join(root, 'artifacts');

/** Lisensi dependency yang boleh didistribusikan. */
const LICENSE_ALLOWLIST = new Set([
  'MIT',
  'ISC',
  'Apache-2.0',
  'BSD-2-Clause',
  'BSD-3-Clause',
  '0BSD',
  'Unlicense',
  'CC0-1.0',
  'BlueOak-1.0.0',
  'Zlib',
  'Unicode-3.0',
  'CDLA-Permissive-2.0',
]);

/**
 * Cek ekspresi SPDX sederhana: `A OR B`, `A AND B`, `A/B`, dengan tanda kurung.
 * Satu cabang OR yang seluruhnya diizinkan sudah cukup.
 */
function licenseAllowed(expression) {
  const normalized = expression.replace(/[()]/g, ' ').replace(/\//g, ' OR ');
  return normalized.split(/\bOR\b/).some((branch) =>
    branch
      .split(/\bAND\b/)
      .map((part) => part.trim())
      .filter((part) => part.length > 0)
      .every((part) => LICENSE_ALLOWLIST.has(part)),
  );
}

const SECRET_PATTERNS = [
  /\bsk-[A-Za-z0-9]{20,}/,
  /\bghp_[A-Za-z0-9]{20,}/,
  /\bAKIA[0-9A-Z]{16}\b/,
  /-----BEGIN [A-Z ]*PRIVATE KEY-----/,
];

const binaryName = process.platform === 'win32' ? 'velanawa.exe' : 'velanawa';
const platformKey = `${process.platform}-${process.arch}`;

// Saat rilis lintas platform, paket membawa semua biner yang dibundel; paket
// lokal minimal harus membawa satu untuk platform tempat `npm run release`.
const bundledKeys = readdirSync(join(root, 'npm', 'bin'), { withFileTypes: true })
  .filter((entry) => entry.isDirectory())
  .map((entry) => entry.name);
const expectedKeys = bundledKeys.length > 0 ? bundledKeys : [platformKey];

const REQUIRED_FILES = [
  'package/package.json',
  'package/LICENSE',
  'package/LICENSE.md',
  'package/THIRD_PARTY_NOTICES.md',
  'package/npm/bin/cli.js',
  ...expectedKeys.map(
    (key) => `package/npm/bin/${key}/${key.startsWith('win32-') ? 'velanawa.exe' : 'velanawa'}`,
  ),
];

function fail(message) {
  process.stderr.write(`RELEASE FAIL: ${message}\n`);
  process.exit(1);
}

/**
 * Jalur `npm-cli.js` di samping executable Node saat ini.
 *
 * Memanggil npm lewat `node npm-cli.js` menghindari spawn `.cmd` (Windows) dan
 * `shell: true` yang merangkai argumen menjadi string.
 */
function npmCliPath() {
  const candidate = join(dirname(process.execPath), 'node_modules', 'npm', 'bin', 'npm-cli.js');
  return existsSync(candidate) ? candidate : undefined;
}

function run(command, args, options = {}) {
  const stdio = options.inherit === true ? 'inherit' : ['ignore', 'pipe', 'pipe'];
  if (command === 'npm') {
    const cli = npmCliPath();
    if (cli !== undefined) {
      return execFileSync(process.execPath, [cli, ...args], {
        cwd: options.cwd ?? root,
        encoding: 'utf8',
        stdio,
      });
    }
  }

  // Fallback: `npm` di Windows hanya tersedia sebagai `.cmd` dan butuh shell.
  return execFileSync(
    process.platform === 'win32' && command === 'npm' ? 'npm.cmd' : command,
    args,
    {
      cwd: options.cwd ?? root,
      encoding: 'utf8',
      stdio,
      ...(process.platform === 'win32' && command === 'npm' ? { shell: true } : {}),
    },
  );
}

function step(name) {
  process.stdout.write(`\n== ${name}\n`);
}

step('format');
run('npm', ['run', 'format:check'], { inherit: true });

step('biner Rust');
// Selalu bangun dari sumber: biner lama yang tertinggal akan membawa versi
// berbeda dari package.json (pernah terjadi pada 1.5.0).
run('npm', ['run', 'rust:build'], { inherit: true });
run('npm', ['run', 'bundle'], { inherit: true });

step('versi biner sama dengan paket');
const pkgVersion = JSON.parse(readFileSync(join(root, 'package.json'), 'utf8')).version;
for (const key of expectedKeys) {
  const candidate = join(
    root,
    'npm',
    'bin',
    key,
    key.startsWith('win32-') ? 'velanawa.exe' : 'velanawa',
  );
  if (key !== platformKey) {
    process.stdout.write(`  ${key}: dilewati (bukan host ini)\n`);
    continue;
  }
  const reported = run(candidate, ['--version']).trim();
  if (!reported.includes(pkgVersion)) {
    fail(`biner ${key} melaporkan versi lain dari package.json (${pkgVersion}): ${reported}`);
  }
  process.stdout.write(`  ${key}: ${pkgVersion}\n`);
}

step('npm pack');
rmSync(artifacts, { recursive: true, force: true });
mkdirSync(artifacts, { recursive: true });
const packed = run('npm', ['pack', '--pack-destination', artifacts])
  .trim()
  .split('\n')
  .at(-1)
  .trim();
const tarballPath = join(artifacts, packed);
if (!packed.endsWith('.tgz') || !existsSync(tarballPath)) {
  fail(`tarball tidak ditemukan: ${packed}`);
}
process.stdout.write(`tarball: ${relative(root, tarballPath)}\n`);

step('isi paket');
const listing = run('tar', ['-tzf', tarballPath])
  .split('\n')
  .map((line) => line.trim())
  .filter((line) => line.length > 0);

for (const required of REQUIRED_FILES) {
  if (!listing.includes(required)) {
    fail(`file wajib tidak ada di paket: ${required}`);
  }
}

for (const entry of listing) {
  if (
    /(^|\/)\.env(\.|$)/.test(entry) ||
    /\.(pem|key|p12|pfx)$/.test(entry) ||
    entry.includes('node_modules/')
  ) {
    fail(`file sensitif/tidak diinginkan ikut terpaket: ${entry}`);
  }
}
process.stdout.write(`  ${listing.length} entri, notice kepemilikan + lisensi ada\n`);

step('checksum');
const digest = createHash('sha256').update(readFileSync(tarballPath)).digest('hex');
writeFileSync(join(artifacts, 'SHA256SUMS.txt'), `${digest}  ${packed}\n`, 'utf8');
process.stdout.write(`  sha256 ${digest}\n`);

step('lisensi dependency');
const lock = JSON.parse(readFileSync(join(root, 'package-lock.json'), 'utf8'));
const runtimePackages = Object.entries(lock.packages ?? {}).filter(
  ([key, value]) => key.startsWith('node_modules/') && value.dev !== true,
);
if (runtimePackages.length > 0) {
  fail(
    `paket tidak boleh punya dependency runtime npm: ${runtimePackages
      .map(([key]) => key.slice('node_modules/'.length))
      .join(', ')}`,
  );
}
process.stdout.write('  npm: tidak ada dependency runtime\n');

// Yang benar-benar dikirim ke pengguna adalah biner Rust; lisensinya diperiksa
// dari metadata cargo milik workspace.
let metadata;
try {
  metadata = JSON.parse(
    run('cargo', ['metadata', '--format-version', '1', '--manifest-path', 'rust/Cargo.toml']),
  );
} catch {
  metadata = undefined;
}

if (metadata === undefined) {
  fail('cargo tidak tersedia; lisensi biner Rust tidak bisa diverifikasi');
}

const crates = metadata.packages ?? [];
if (crates.length === 0) {
  fail('metadata cargo kosong; lisensi tidak bisa diverifikasi');
}
for (const crate of crates) {
  const license = crate.license ?? '';
  if (!licenseAllowed(license)) {
    fail(`lisensi crate tidak diizinkan: ${crate.name} (${license || 'tidak diketahui'})`);
  }
  process.stdout.write(`  ${crate.name} → ${license}\n`);
}

step('secret scan');
const scanned = listing.map((entry) => join(root, entry.replace(/^package\//, '')));
let scannedFiles = 0;
for (const file of scanned) {
  if (!existsSync(file)) {
    continue;
  }
  let text;
  try {
    text = readFileSync(file, 'utf8');
  } catch {
    continue;
  }
  scannedFiles += 1;
  for (const pattern of SECRET_PATTERNS) {
    if (pattern.test(text)) {
      fail(`pola secret terdeteksi di ${relative(root, file)}`);
    }
  }
}
process.stdout.write(`  ${scannedFiles} file dipindai, tidak ada pola secret\n`);

step('instalasi bersih + smoke artefak');
const sandbox = mkdtempSync(join(tmpdir(), 'velanawa-install-'));
try {
  run(
    'npm',
    ['install', '--no-save', '--no-audit', '--no-fund', '--prefix', sandbox, tarballPath],
    {
      inherit: true,
    },
  );

  // Entry yang benar-benar dipakai perintah `velanawa` adalah launcher biner Rust.
  const launcher = join(sandbox, 'node_modules', 'velanawa', 'npm', 'bin', 'cli.js');
  if (!existsSync(launcher)) {
    fail('launcher npm (npm/bin/cli.js) tidak ada setelah instalasi bersih');
  }

  const bundled = join(sandbox, 'node_modules', 'velanawa', 'npm', 'bin', platformKey, binaryName);
  if (!existsSync(bundled)) {
    fail(`biner Rust tidak ikut terpasang untuk ${platformKey}`);
  }

  const version = run(process.execPath, [launcher, '--version']);
  if (!version.includes('VLNW-XVR-20261214') || !version.includes('Xavier')) {
    fail(`--version kehilangan notice kepemilikan: ${version.trim()}`);
  }

  const about = run(process.execPath, [launcher, 'about']);
  if (!about.includes('Rilis stabil') || !about.includes('VLNW-XVR-20261214')) {
    fail('about pada artefak tidak memuat status/notice yang diharapkan');
  }

  const help = run(process.execPath, [launcher, '--help']);
  for (const command of ['about', 'config', 'doctor', 'provider', 'model', 'skill', 'mcp']) {
    if (!help.includes(command)) {
      fail(`--help artefak tidak memuat perintah: ${command}`);
    }
  }

  process.stdout.write(`  ${version.trim()}\n`);
  process.stdout.write('  instalasi bersih + smoke artefak OK\n');
} finally {
  rmSync(sandbox, { recursive: true, force: true });
}

process.stdout.write(`\nRELEASE OK: ${packed} · sha256 ${digest}\n`);
