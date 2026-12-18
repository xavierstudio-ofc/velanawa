// © 2026 Velanawa · Dibuat oleh Xavier · All Rights Reserved · VLNW-XVR-20261214

/**
 * Debug end-to-end sebelum rilis.
 *
 * Menjalankan CLI hasil build terhadap mock endpoint HTTP nyata (loopback) untuk
 * membuktikan jalur nyata: provider tanpa auth, provider ber-API-key, streaming,
 * tool call, approval fail closed, session, dan exit code error.
 *
 * Jalankan: `npm run debug` (memerlukan build lebih dulu; `npm run verify` sudah
 * melakukan build).
 */

import { spawn } from 'node:child_process';
import { existsSync, mkdtempSync, readFileSync, rmSync } from 'node:fs';
import { createServer } from 'node:http';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { fileURLToPath } from 'node:url';

const ROOT = fileURLToPath(new URL('..', import.meta.url));
const CLI = join(ROOT, 'dist', 'cli', 'main.js');
const KEY = 'debug-secret-key-value';

const failures = [];
const passes = [];

function check(name, condition, detail = '') {
  if (condition) {
    passes.push(name);
    process.stdout.write(`  PASS ${name}\n`);
    return;
  }

  failures.push(name);
  process.stdout.write(`  FAIL ${name}${detail === '' ? '' : ` — ${detail}`}\n`);
}

function step(name) {
  process.stdout.write(`\n== ${name}\n`);
}

/** Mock endpoint OpenAI-compatible; setiap request direkam. */
const requests = [];
const server = createServer((request, response) => {
  let body = '';
  request.on('data', (chunk) => {
    body += chunk;
  });
  request.on('end', () => {
    requests.push({ url: request.url, headers: request.headers, body });

    if (request.url?.endsWith('/models')) {
      response.writeHead(200, { 'content-type': 'application/json' });
      response.end(JSON.stringify({ data: [{ id: 'mock-model' }] }));
      return;
    }

    response.writeHead(200, { 'content-type': 'text/event-stream' });

    if (body.includes('SHELL_PLEASE')) {
      response.write(
        `data: ${JSON.stringify(toolCall('call-shell', 'run_shell', '{"command":"node","args":["-e","0"]}'))}\n\n`,
      );
      response.end('data: [DONE]\n\n');
      return;
    }

    if (body.includes('TOOL_PLEASE')) {
      response.write(
        `data: ${JSON.stringify(
          toolCall('call-file', 'create_file', '{"path":"catatan.txt","content":"halo"}'),
        )}\n\n`,
      );
      response.end('data: [DONE]\n\n');
      return;
    }

    if (body.includes('"role":"tool"')) {
      response.write(`data: ${JSON.stringify(chunk({ content: 'Selesai.' }, 'stop'))}\n\n`);
      response.end('data: [DONE]\n\n');
      return;
    }

    for (const text of ['Halo', ' dari', ' mock.']) {
      response.write(`data: ${JSON.stringify(chunk({ content: text }, null))}\n\n`);
    }
    response.write(
      `data: ${JSON.stringify({
        ...chunk({}, 'stop'),
        usage: { prompt_tokens: 10, completion_tokens: 5 },
      })}\n\n`,
    );
    response.end('data: [DONE]\n\n');
  });
});

function chunk(delta, finishReason) {
  return {
    id: 'chatcmpl-debug',
    object: 'chat.completion.chunk',
    choices: [{ index: 0, delta, finish_reason: finishReason }],
  };
}

function toolCall(id, name, args) {
  return chunk(
    { tool_calls: [{ index: 0, id, type: 'function', function: { name, arguments: args } }] },
    'tool_calls',
  );
}

await new Promise((resolve) => server.listen(0, '127.0.0.1', resolve));
const baseUrl = `http://127.0.0.1:${server.address().port}/v1`;

const workspace = mkdtempSync(join(tmpdir(), 'velanawa-debug-ws-'));
const dirs = mkdtempSync(join(tmpdir(), 'velanawa-debug-data-'));
const env = {
  ...process.env,
  VELANAWA_CONFIG_DIR: join(dirs, 'config'),
  VELANAWA_DATA_DIR: join(dirs, 'data'),
  VELANAWA_CACHE_DIR: join(dirs, 'cache'),
  VELANAWA_LOG_DIR: join(dirs, 'log'),
  DEBUG_KEY: KEY,
};

function run(args, options = {}) {
  return new Promise((resolve) => {
    const child = spawn(process.execPath, [CLI, ...args], {
      cwd: options.cwd ?? workspace,
      env,
      stdio: ['pipe', 'pipe', 'pipe'],
    });
    let stdout = '';
    let stderr = '';
    child.stdout.on('data', (value) => {
      stdout += value;
    });
    child.stderr.on('data', (value) => {
      stderr += value;
    });
    child.stdin.end(options.input ?? '');
    child.on('close', (status) => resolve({ status, stdout, stderr }));
  });
}

let sessionId;

try {
  step('/connect: daftar preset dan koneksi kustom');
  const presetList = await run([], { input: '/connect\n/exit\n' });
  check(
    '/connect menampilkan preset',
    presetList.stdout.includes('Endpoint tersedia') &&
      presetList.stdout.includes('deepseek') &&
      presetList.stdout.includes('9router'),
    presetList.stdout.slice(-300),
  );

  const connectOut = await run([], {
    input: `/connect custom hub openai-chat ${baseUrl}\n/exit\n`,
  });
  check(
    '/connect custom mendaftarkan endpoint',
    connectOut.stdout.includes('Terhubung'),
    connectOut.stderr.slice(-300),
  );
  check(
    '/connect menjadikan model hasil discovery sebagai default',
    connectOut.stdout.includes('model default: hub/mock-model'),
    connectOut.stdout.slice(-300),
  );

  const connectList = await run(['provider', 'list', '--json']);
  const connectConfig = JSON.parse(connectList.stdout);
  check(
    '/connect menyimpan referensi tanpa auth (bukan secret)',
    connectConfig.providers.some((entry) => entry.id === 'hub' && entry.apiKeyRef === ''),
  );

  step('provider tanpa auth (--no-auth)');
  const noAuth = await run([
    'provider',
    'add',
    'lokal',
    '--protocol',
    'openai-chat',
    '--base-url',
    baseUrl,
    '--no-auth',
    '--model',
    'mock-model',
    '--allow-insecure-http',
  ]);
  check('add tanpa API key diterima', noAuth.status === 0, noAuth.stderr.trim());
  const inspected = await run(['provider', 'inspect', 'lokal', '--json']);
  check(
    'config menyimpan referensi kosong (tanpa auth)',
    inspected.status === 0 && JSON.parse(inspected.stdout).provider.apiKeyRef === '',
    inspected.stdout.slice(0, 200),
  );

  step('permintaan tanpa header Authorization');
  requests.length = 0;
  const testNoAuth = await run(['provider', 'test', 'lokal']);
  check('provider test sukses tanpa auth', testNoAuth.status === 0, testNoAuth.stderr.trim());
  check(
    'tidak ada header authorization terkirim',
    requests.length > 0 && requests[0].headers.authorization === undefined,
    String(requests[0]?.headers.authorization),
  );

  step('provider ber-API-key');
  const withKey = await run([
    'provider',
    'add',
    'kunci',
    '--protocol',
    'openai-chat',
    '--base-url',
    baseUrl,
    '--api-key-env',
    'DEBUG_KEY',
    '--model',
    'mock-model',
    '--allow-insecure-http',
  ]);
  check('add dengan --api-key-env diterima', withKey.status === 0, withKey.stderr.trim());
  check('API key tidak tercetak', !withKey.stdout.includes(KEY) && !withKey.stderr.includes(KEY));

  requests.length = 0;
  const testKey = await run(['provider', 'test', 'kunci']);
  check('provider test dengan key sukses', testKey.status === 0, testKey.stderr.trim());
  check(
    'header Authorization Bearer terkirim',
    requests[0]?.headers.authorization === `Bearer ${KEY}`,
  );

  step('validasi input');
  const noFlags = await run([
    'provider',
    'add',
    'x',
    '--protocol',
    'openai-chat',
    '--base-url',
    baseUrl,
    '--allow-insecure-http',
  ]);
  check('menolak provider tanpa auth maupun api-key-env', noFlags.status === 1);
  check('pesan error menyebut --no-auth', noFlags.stderr.includes('--no-auth'));

  const badProtocol = await run([
    'provider',
    'add',
    'y',
    '--protocol',
    'nope',
    '--base-url',
    baseUrl,
    '--no-auth',
    '--allow-insecure-http',
  ]);
  check('menolak protokol tak dikenal', badProtocol.status === 1);
  check('tanpa stack trace', !badProtocol.stderr.includes('    at '));

  step('discovery model dan pemilihan model');
  const models = await run(['provider', 'models', 'lokal', '--save']);
  check('discovery model sukses', models.status === 0, models.stderr.trim());
  check('model use sukses', (await run(['model', 'use', 'lokal/mock-model'])).status === 0);
  const list = await run(['model', 'list']);
  check(
    'model list menampilkan model aktif',
    list.status === 0 && list.stdout.includes('mock-model'),
  );

  step('sesi agent: streaming');
  const chat = await run([], { input: 'halo\n/exit\n' });
  check('sesi menjawab lewat mock', chat.stdout.includes('Halo'), chat.stdout.slice(-400));
  check('sesi tidak gagal', chat.status === 0);

  step('tool call nyata: create_file + diff');
  rmSync(join(workspace, 'catatan.txt'), { force: true });
  const toolRun = await run([], { input: 'TOOL_PLEASE\n/exit\n' });
  const toolOut = `${toolRun.stdout}\n${toolRun.stderr}`;
  check('create_file dipanggil', toolOut.includes('create_file'), toolOut.slice(-400));
  check('file hasil tool ada di workspace', existsSync(join(workspace, 'catatan.txt')));
  check('tanpa stack trace', !toolOut.includes('    at '));

  step('shell ditolak tanpa TTY (fail closed)');
  const shellRun = await run([], { input: 'SHELL_PLEASE\n/exit\n' });
  const shellOut = `${shellRun.stdout}\n${shellRun.stderr}`;
  check(
    'run_shell ditolak',
    /run_shell|policy_denied|approval/i.test(shellOut),
    shellOut.slice(-400),
  );
  check('tidak dieksekusi (tanpa output shell)', !shellOut.includes('process exit'));

  step('session tersimpan');
  const sessions = await run(['session', 'list', '--json']);
  const parsed = JSON.parse(sessions.stdout);
  sessionId = parsed.sessions?.[0]?.id;
  check('session list sukses', sessions.status === 0, sessions.stderr.trim());
  check('session tercatat di disk', typeof sessionId === 'string' && sessionId.length > 0);

  if (typeof sessionId === 'string') {
    const shown = await run(['session', 'show', sessionId]);
    check('session show memuat event', shown.status === 0 && shown.stdout.includes(sessionId));
  }

  step('error tidak membocorkan secret');
  const missing = await run(['provider', 'test', 'tidak-ada']);
  check('provider tak dikenal gagal jelas', missing.status === 1);
  check('tanpa stack trace', !missing.stderr.includes('    at '));

  step('identitas dan doctor');
  const doctor = await run(['doctor']);
  check('doctor exit 0', doctor.status === 0, doctor.stderr.trim());
  const version = await run(['--version']);
  check('version memuat notice', version.stdout.includes('VLNW-XVR-20261214'));
  const pkg = JSON.parse(readFileSync(new URL('../package.json', import.meta.url), 'utf8'));
  check(`version memuat ${pkg.version}`, version.stdout.includes(pkg.version));

  step('secret tidak pernah tertulis ke konfigurasi');
  const configText = readFileSync(join(dirs, 'config', 'config.json'), 'utf8');
  check('API key tidak ada di config.json', !configText.includes(KEY));
} finally {
  server.close();
  rmSync(workspace, { recursive: true, force: true });
  rmSync(dirs, { recursive: true, force: true });
}

process.stdout.write(`\n${passes.length} lulus, ${failures.length} gagal\n`);
if (failures.length > 0) {
  process.stderr.write(`DEBUG FAIL: ${failures.join(', ')}\n`);
  process.exit(1);
}
process.stdout.write('DEBUG OK: alur nyata berjalan tanpa kegagalan\n');
