// © 2026 Velanawa · Dibuat oleh Xavier · MIT License · VLNW-XVR-20261214

/**
 * Gerbang parity F0–F1: biner Rust harus menghasilkan output yang sama dengan
 * implementasi Node untuk perintah yang sudah diporting.
 *
 * Menjalankan: node scripts/parity-rust.mjs
 * Gagal (exit 1) bila ada perbedaan, karena parity bukan klaim tapi bukti.
 */

import { spawnSync } from 'node:child_process';
import { existsSync, mkdirSync, mkdtempSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';

const rustBinary = join(
  import.meta.dirname,
  '..',
  'rust',
  'target',
  'release',
  process.platform === 'win32' ? 'velanawa.exe' : 'velanawa',
);

// Absolute karena beberapa kasus menjalankan proses di cwd sementara.
const nodeBinary = join(import.meta.dirname, '..', 'dist', 'cli', 'main.js');

if (!existsSync(rustBinary)) {
  console.error(`Binary Rust belum ada: ${rustBinary}`);
  console.error('Bangun dulu: cd rust && cargo build --release');
  process.exit(1);
}

/** @param {string} command @param {string[]} args */
function run(command, args, env, input, cwd) {
  const result = spawnSync(command, args, {
    encoding: 'utf8',
    env: { ...process.env, ...env },
    input,
    cwd,
  });
  return {
    status: result.status ?? -1,
    stdout: (result.stdout ?? '').replace(/\r\n/g, '\n'),
    stderr: (result.stderr ?? '').replace(/\r\n/g, '\n'),
  };
}

/**
 * Direktori config terpisah untuk kasus tulis (add/remove/fallback).
 *
 * Isi config awal sengaja identik supaya Node dan Rust melihat keadaan yang
 * sama; tiap pembanding dapat salinan sendiri agar tidak saling menimpa.
 */
function isolatedEnv(tag) {
  const dir = mkdtempSync(join(tmpdir(), `vlnw-parity-${tag}-`));
  // Data dir ikut terpisah supaya kasus session tidak menyentuh session nyata.
  return { VELANAWA_CONFIG_DIR: dir, VELANAWA_DATA_DIR: join(dir, 'data') };
}

/**
 * Menulis satu file session JSONL yang sama persis di kedua sisi.
 *
 * Session adalah data di disk, jadi paritas baca diuji dengan file nyata —
 * bukan dengan memanggil API internal.
 */
function seedSession(env) {
  const dir = join(env.VELANAWA_DATA_DIR, 'sessions');
  mkdirSync(dir, { recursive: true });
  const lines = [
    JSON.stringify({
      type: 'meta',
      id: 'ses-parity',
      createdAt: '2026-01-01T00:00:00.000Z',
      meta: {
        workspace: 'C:/proyek',
        model: 'mock-model',
        provider: 'mock',
        summary: 'ringkasan singkat',
        summaryAt: '2026-01-01T00:01:00.000Z',
        compactedThrough: 2,
      },
    }),
    JSON.stringify({
      type: 'event',
      event: {
        type: 'run_started',
        instruction: 'perbaiki bug',
        model: 'mock-model',
        seq: 1,
        at: '2026-01-01T00:00:00.000Z',
      },
    }),
    JSON.stringify({
      type: 'event',
      event: {
        type: 'assistant_text',
        text: 'selesai',
        seq: 2,
        at: '2026-01-01T00:00:01.000Z',
      },
    }),
    '{"type":"event","event":{"type":"tool_ca',
  ];
  writeFileSync(join(dir, 'ses-parity.jsonl'), `${lines.join('\n')}\n`, 'utf8');
}

const PROVIDER_ARGS = [
  'provider',
  'add',
  'lokal',
  '--protocol',
  'openai-chat',
  '--base-url',
  'https://api.contoh.com/v1',
  '--api-key-env',
  'CONTOH_KEY',
  '--model',
  'model-a',
];

const MCP_ARGS = [
  'mcp',
  'add',
  'mock',
  '--command',
  'node',
  '--arg',
  'server.js',
  '--name',
  'Mock Server',
];

const cases = [
  { name: '--version --json', args: ['--version', '--json'], compareStderr: false },
  { name: '--version', args: ['--version'], compareStderr: false },
  { name: 'about --json', args: ['about', '--json'], compareStderr: false },
  { name: 'about', args: ['about'], compareStderr: false },
  { name: 'config --json', args: ['config', '--json'], compareStderr: false },
  { name: 'config', args: ['config'], compareStderr: false },
  // `provider`/`model` menulis config, jadi tiap sisi memakai direktori sendiri
  // berisi hasil perintah yang sama; yang dibandingkan keluarannya.
  {
    name: 'provider add',
    args: PROVIDER_ARGS,
    compareStderr: false,
    setup: true,
  },
  {
    name: 'provider add --json',
    args: [...PROVIDER_ARGS, '--json'],
    compareStderr: false,
    setup: true,
  },
  {
    name: 'provider list (kosong)',
    args: ['provider', 'list'],
    compareStderr: false,
    setup: true,
  },
  {
    name: 'provider list --json (kosong)',
    args: ['provider', 'list', '--json'],
    compareStderr: false,
    setup: true,
  },
  {
    name: 'provider inspect',
    args: ['--json', 'provider', 'inspect', 'lokal'],
    compareStderr: false,
    setup: true,
  },
  {
    name: 'model list',
    args: ['model', 'list'],
    compareStderr: false,
    setup: true,
  },
  {
    name: 'model fallback list (kosong)',
    args: ['model', 'fallback', 'list'],
    compareStderr: false,
    setup: true,
  },
  {
    name: 'provider inspect (tidak ada)',
    args: ['provider', 'inspect', 'tidak-ada'],
    compareStderr: true,
    setup: true,
  },
  {
    name: 'provider add (duplikat)',
    args: PROVIDER_ARGS,
    compareStderr: true,
    setup: true,
  },
  {
    name: 'model use (selector salah)',
    args: ['model', 'use', 'tanpa-slash'],
    compareStderr: true,
    setup: true,
  },
  // Session: file JSONL yang sama ditulis di kedua sisi, lalu dibaca.
  {
    name: 'session list (kosong)',
    args: ['session', 'list'],
    compareStderr: false,
    setup: true,
  },
  {
    name: 'session list --json (kosong)',
    args: ['session', 'list', '--json'],
    compareStderr: false,
    setup: true,
  },
  {
    name: 'session list',
    args: ['session', 'list'],
    compareStderr: false,
    seed: true,
  },
  {
    name: 'session list --json',
    args: ['session', 'list', '--json'],
    compareStderr: false,
    seed: true,
  },
  {
    name: 'session show',
    args: ['session', 'show', 'ses-parity'],
    compareStderr: false,
    seed: true,
  },
  {
    name: 'session show --json',
    args: ['session', 'show', 'ses-parity', '--json'],
    compareStderr: false,
    seed: true,
  },
  {
    name: 'session show (tidak ada)',
    args: ['session', 'show', 'tidak-ada'],
    compareStderr: true,
    seed: true,
  },
  {
    name: 'session show (id tidak aman)',
    args: ['session', 'show', '../../config'],
    compareStderr: true,
    seed: true,
  },
  {
    name: 'session delete (tidak ada)',
    args: ['session', 'delete', 'tidak-ada'],
    compareStderr: true,
    seed: true,
  },
  // MCP: konfigurasi dibaca/ditulis mcp.json. `inspect`/`test` butuh proses
  // server nyata, jadi paritas di sini hanya pada bentuk keluaran konfigurasi.
  {
    name: 'mcp list (kosong)',
    args: ['mcp', 'list'],
    compareStderr: false,
    setup: true,
  },
  {
    name: 'mcp list --json (kosong)',
    args: ['mcp', 'list', '--json'],
    compareStderr: false,
    setup: true,
  },
  {
    name: 'mcp add',
    args: MCP_ARGS,
    compareStderr: false,
    setup: true,
    setupMcp: true,
  },
  {
    name: 'mcp add --json',
    args: [...MCP_ARGS, '--json'],
    compareStderr: false,
    setup: true,
    setupMcp: true,
  },
  {
    name: 'mcp list',
    args: ['mcp', 'list'],
    compareStderr: false,
    setup: true,
    setupMcp: true,
  },
  {
    name: 'mcp list --json',
    args: ['mcp', 'list', '--json'],
    compareStderr: false,
    setup: true,
    setupMcp: true,
  },
  {
    name: 'mcp enable',
    args: ['mcp', 'enable', 'mock'],
    compareStderr: false,
    setup: true,
    setupMcp: true,
  },
  {
    name: 'mcp disable',
    args: ['mcp', 'disable', 'mock'],
    compareStderr: false,
    setup: true,
    setupMcp: true,
  },
  {
    name: 'mcp remove',
    args: ['mcp', 'remove', 'mock'],
    compareStderr: false,
    setup: true,
    setupMcp: true,
  },
  {
    name: 'mcp add (duplikat)',
    args: MCP_ARGS,
    compareStderr: true,
    setup: true,
    setupMcp: true,
  },
  {
    name: 'mcp inspect (tidak ada)',
    args: ['mcp', 'inspect', 'tidak-ada'],
    compareStderr: true,
    setup: true,
  },
  {
    name: 'mcp test (tidak ada)',
    args: ['mcp', 'test', 'tidak-ada'],
    compareStderr: true,
    setup: true,
  },
  {
    name: 'mcp remove (tidak ada)',
    args: ['mcp', 'remove', 'tidak-ada'],
    compareStderr: true,
    setup: true,
  },
  // Sesi interaktif non-TTY: perintah dibaca per baris, tanpa escape sequence.
  {
    name: 'interactive /help /effort /mode /agent /sessions',
    args: [],
    input: '/help\n/effort\n/mode\n/agent\n/sessions\n/exit\n',
    compareStderr: false,
    setup: true,
  },
  {
    name: 'interactive /attach (file tidak ada)',
    args: [],
    input: '/attach tidak-ada.mp4\n/detach\n/exit\n',
    compareStderr: false,
    setup: true,
  },
  {
    name: 'interactive /unknown',
    args: [],
    input: '/bukan-perintah\n/exit\n',
    compareStderr: false,
    setup: true,
  },
  // `new <folder>` membuat folder + AGENTS.md lalu masuk sesi; folder terpisah
  // per sisi karena perintah ini menulis ke disk.
  {
    name: 'new <folder>',
    args: ['new', 'proyek'],
    input: '/exit\n',
    compareStderr: false,
    setup: true,
    tempCwd: true,
  },
  {
    name: 'new (folder absolut ditolak)',
    args: ['new', 'C:\\absolut'],
    compareStderr: true,
  },
  // `doctor` sengaja berbeda pada pemeriksaan pertama (Node vs biner Rust),
  // jadi yang dibandingkan hanya sisa struktur dan ringkasannya.
  {
    name: 'doctor',
    args: ['doctor', '--json'],
    compareStderr: false,
    transform: (stdout) => {
      const report = JSON.parse(stdout);
      report.checks.shift();
      return JSON.stringify(report);
    },
  },
];

let failed = 0;

for (const testCase of cases) {
  // Session butuh data dir terpisah juga; keduanya memakai penyiapan yang sama.
  const needsEnv = testCase.setup === true || testCase.seed === true;
  const envNode = needsEnv ? isolatedEnv('node') : undefined;
  const envRust = needsEnv ? isolatedEnv('rust') : undefined;

  if (testCase.seed === true) {
    seedSession(envNode);
    seedSession(envRust);
  }

  // `setup` menjalankan perintah yang sama lebih dulu di direktori terpisah,
  // supaya kasus baca melihat keadaan setelah mutasi — bukan config kosong.
  if (testCase.setup) {
    run(process.execPath, [nodeBinary, ...PROVIDER_ARGS], envNode);
    run(rustBinary, PROVIDER_ARGS, envRust);
  }

  // Kasus MCP butuh server terdaftar lebih dulu, dengan perintah yang sama.
  if (testCase.setupMcp) {
    run(process.execPath, [nodeBinary, ...MCP_ARGS], envNode);
    run(rustBinary, MCP_ARGS, envRust);
  }

  // Folder kerja terpisah per sisi untuk kasus yang menulis ke disk.
  const nodeCwd = testCase.tempCwd
    ? mkdtempSync(join(tmpdir(), 'vlnw-parity-cwd-node-'))
    : undefined;
  const rustCwd = testCase.tempCwd
    ? mkdtempSync(join(tmpdir(), 'vlnw-parity-cwd-rust-'))
    : undefined;

  const node = run(
    process.execPath,
    [nodeBinary, ...testCase.args],
    envNode,
    testCase.input,
    nodeCwd,
  );
  const rust = run(rustBinary, testCase.args, envRust, testCase.input, rustCwd);

  // Direktori terpisah per sisi, jadi path config wajar berbeda; yang
  // dibandingkan bentuk output, bukan nama folder sementara. JSON meng-escape
  // backslash, jadi kedua bentuk ikut dinormalkan.
  const normalize = (text, env, cwd) => {
    let result = text;
    for (const value of [env?.VELANAWA_CONFIG_DIR, cwd]) {
      if (!value) continue;
      result = result
        .split(JSON.stringify(value).slice(1, -1))
        .join('<DIR>')
        .split(value)
        .join('<DIR>');
    }
    return result;
  };
  const compare = (stdout) => (testCase.transform ?? ((text) => text))(stdout);

  const problems = [];
  if (node.status !== rust.status) {
    problems.push(`exit: node=${node.status} rust=${rust.status}`);
  }
  if (
    compare(normalize(node.stdout, envNode, nodeCwd)) !==
    compare(normalize(rust.stdout, envRust, rustCwd))
  ) {
    problems.push('stdout berbeda');
  }
  if (
    testCase.compareStderr &&
    normalize(node.stderr, envNode, nodeCwd) !== normalize(rust.stderr, envRust, rustCwd)
  ) {
    problems.push('stderr berbeda');
  }
  // Non-TTY wajib bebas escape sequence pada kedua implementasi.
  for (const [label, output] of [
    ['node', node.stdout],
    ['rust', rust.stdout],
  ]) {
    if (output.includes('\u001b')) {
      problems.push(`${label} stdout memuat escape sequence`);
    }
  }

  if (problems.length === 0) {
    console.log(`PASS ${testCase.name}`);
    continue;
  }

  failed += 1;
  console.error(`FAIL ${testCase.name}`);
  for (const problem of problems) {
    console.error(`  - ${problem}`);
  }
  console.error(`  node: ${JSON.stringify(node.stdout.slice(0, 200))}`);
  console.error(`  rust: ${JSON.stringify(rust.stdout.slice(0, 200))}`);
}

if (failed > 0) {
  console.error(`\nPARITY GAGAL: ${failed} kasus`);
  process.exit(1);
}

console.log('\nPARITY OK: Rust dan Node menghasilkan output identik');
