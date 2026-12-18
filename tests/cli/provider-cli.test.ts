// © 2026 Velanawa · Dibuat oleh Xavier · All Rights Reserved · VLNW-XVR-20261214

import { mkdtempSync, readFileSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { Writable } from 'node:stream';

import { afterAll, afterEach, beforeAll, beforeEach, describe, expect, it } from 'vitest';

import { createCliContext, type CliContext } from '../../src/cli/context.js';
import {
  runModelFallbackAdd,
  runModelFallbackClear,
  runModelFallbackList,
  runModelFallbackRemove,
  runModelList,
  runModelUse,
  runProviderAdd,
  runProviderInspect,
  runProviderList,
  runProviderModels,
  runProviderRemove,
  runProviderTest,
} from '../../src/cli/commands/provider.js';
import { VelanawaError } from '../../src/shared/errors.js';
import { MockServer, sendJson, sendSse, SSE_DONE, sseData } from '../support/mock-server.js';

const TEST_KEY = 'sk-test-SECRET-CLI-987654321';
let server: MockServer;
let root = '';

function createContext(extraEnv: Record<string, string> = {}): {
  context: CliContext;
  stdout: () => string;
  stderr: () => string;
} {
  const out: string[] = [];
  const err: string[] = [];
  const sink = (target: string[]): Writable =>
    new Writable({
      write(chunk: Buffer | string, _encoding, callback) {
        target.push(String(chunk));
        callback();
      },
    });

  const context = createCliContext({
    cwd: root,
    env: {
      ...process.env,
      NO_COLOR: '1',
      VELANAWA_CONFIG_DIR: join(root, 'config'),
      VELANAWA_DATA_DIR: join(root, 'data'),
      VELANAWA_CACHE_DIR: join(root, 'cache'),
      VELANAWA_LOG_DIR: join(root, 'log'),
      ...extraEnv,
    },
    stdout: sink(out),
    stderr: sink(err),
    stdinIsTTY: false,
    stdoutIsTTY: false,
  });

  return { context, stdout: () => out.join(''), stderr: () => err.join('') };
}

function configPath(): string {
  return join(root, 'config', 'config.json');
}

function readConfig(): {
  defaultModel: { providerId: string; modelId: string } | null;
  providers: {
    id: string;
    apiKeyRef: string;
    models: { id: string }[];
    headers: Record<string, string>;
  }[];
  routing?: {
    fallback: { providerId: string; modelId: string; priority: number }[];
    rateLimitCooldownMs: number;
  };
} {
  return JSON.parse(readFileSync(configPath(), 'utf8')) as {
    defaultModel: { providerId: string; modelId: string } | null;
    providers: {
      id: string;
      apiKeyRef: string;
      models: { id: string }[];
      headers: Record<string, string>;
    }[];
    routing?: {
      fallback: { providerId: string; modelId: string; priority: number }[];
      rateLimitCooldownMs: number;
    };
  };
}

async function addProvider(context: CliContext, options: { readonly model?: string } = {}) {
  return runProviderAdd(context, 'mock', {
    protocol: 'openai-chat',
    baseUrl: server.baseUrl,
    apiKeyEnv: 'MOCK_API_KEY',
    allowInsecureHttp: true,
    allowPrivateNetwork: true,
    ...(options.model === undefined ? {} : { model: [options.model] }),
  });
}

beforeAll(async () => {
  server = await MockServer.start();
});

afterAll(async () => {
  await server.close();
});

beforeEach(() => {
  root = mkdtempSync(join(tmpdir(), 'velanawa-provider-cli-'));
  server.requests.length = 0;
  server.handler = (_request, response) => {
    void sendSse(response, [
      sseData({ choices: [{ delta: { content: 'ok' }, finish_reason: 'stop' }] }),
      SSE_DONE,
    ]);
  };
});

afterEach(() => {
  rmSync(root, { recursive: true, force: true });
});

describe('velanawa provider add/list/inspect/remove', () => {
  it('menyimpan referensi secret, bukan nilainya', async () => {
    const { context, stdout } = createContext({ MOCK_API_KEY: TEST_KEY });

    expect(await addProvider(context, { model: 'mock-model' })).toBe(0);
    expect(stdout()).toContain('Provider ditambahkan: mock');

    const raw = readFileSync(configPath(), 'utf8');
    expect(raw).not.toContain(TEST_KEY);
    expect(raw).toContain('env:MOCK_API_KEY');

    const config = readConfig();
    expect(config.providers[0]).toMatchObject({
      id: 'mock',
      apiKeyRef: 'env:MOCK_API_KEY',
      models: [{ id: 'mock-model' }],
    });
  });

  it('menolak provider duplikat dan URL tidak aman', async () => {
    const { context } = createContext({ MOCK_API_KEY: TEST_KEY });
    await addProvider(context);

    await expect(addProvider(context)).rejects.toMatchObject({
      code: 'ERR_PROVIDER_DUPLICATE_ID',
    });

    await expect(
      runProviderAdd(context, 'lain', {
        protocol: 'openai-chat',
        baseUrl: 'http://api.example.com/v1',
        apiKeyEnv: 'MOCK_API_KEY',
      }),
    ).rejects.toMatchObject({ code: 'ERR_PROVIDER_CONFIG_INVALID' });
  });

  it('membaca kembali provider lewat list dan inspect (JSON)', async () => {
    const adder = createContext({ MOCK_API_KEY: TEST_KEY });
    await addProvider(adder.context, { model: 'mock-model' });

    const reader = createContext();
    expect(await runProviderList(reader.context, { json: true })).toBe(0);
    const list = JSON.parse(reader.stdout()) as { providers: { id: string }[] };
    expect(list.providers[0]?.id).toBe('mock');

    const inspectTarget = createContext();
    expect(await runProviderInspect(inspectTarget.context, 'mock', { json: true })).toBe(0);
    const inspected = JSON.parse(inspectTarget.stdout()) as { provider: { id: string } };
    expect(inspected.provider.id).toBe('mock');
  });

  it('menghapus provider', async () => {
    const { context } = createContext({ MOCK_API_KEY: TEST_KEY });
    await addProvider(context);

    expect(await runProviderRemove(context, 'mock')).toBe(0);
    expect(readConfig().providers).toEqual([]);
  });
});

describe('velanawa provider test', () => {
  it('bekerja untuk endpoint tanpa auth (tanpa header Authorization)', async () => {
    const { context } = createContext({});
    await runProviderAdd(context, 'lokal', {
      protocol: 'openai-chat',
      baseUrl: server.baseUrl,
      auth: false,
      allowInsecureHttp: true,
      allowPrivateNetwork: true,
      model: ['mock-model'],
    });

    expect(await runProviderTest(context, 'lokal')).toBe(0);
    expect(server.lastRequest?.headers.authorization).toBeUndefined();
    expect(server.lastRequest?.headers['x-api-key']).toBeUndefined();
  });

  it('menolak add tanpa --api-key-env maupun --no-auth', async () => {
    const { context } = createContext({});

    await expect(
      runProviderAdd(context, 'x', {
        protocol: 'openai-chat',
        baseUrl: server.baseUrl,
        allowInsecureHttp: true,
      }),
    ).rejects.toThrow(/--no-auth/);
  });

  it('menguji koneksi ke mock server dan tidak membocorkan API key', async () => {
    const { context, stdout, stderr } = createContext({ MOCK_API_KEY: TEST_KEY });
    await addProvider(context, { model: 'mock-model' });

    expect(await runProviderTest(context, 'mock')).toBe(0);

    expect(stdout()).toContain('OK mock (mock-model)');
    expect(stdout()).toContain('ok');
    expect(stdout()).not.toContain(TEST_KEY);
    expect(stderr()).not.toContain(TEST_KEY);

    const recorded = server.lastRequest;
    expect(recorded?.headers.authorization).toBe(`Bearer ${TEST_KEY}`);
  });

  it('melaporkan autentikasi gagal dengan body yang diredaksi', async () => {
    server.handler = (_request, response) => {
      sendJson(response, 401, { error: `invalid key ${TEST_KEY}` });
    };

    const { context, stdout, stderr } = createContext({ MOCK_API_KEY: TEST_KEY });
    await addProvider(context, { model: 'mock-model' });

    expect(await runProviderTest(context, 'mock')).toBe(1);
    expect(stdout()).not.toContain(TEST_KEY);
    expect(stderr()).not.toContain(TEST_KEY);
    expect(stderr()).toContain('authentication');
    expect(stderr()).toContain('[REDACTED]');
  });

  it('gagal dengan pesan jelas bila secret tidak tersedia', async () => {
    const { context, stderr } = createContext();
    await addProvider(context, { model: 'mock-model' });

    expect(await runProviderTest(context, 'mock')).toBe(1);
    expect(stderr()).toContain('secret_unavailable');
    expect(stderr()).toContain('MOCK_API_KEY');
  });

  it('JSON tetap stabil dan bebas secret', async () => {
    const adder = createContext({ MOCK_API_KEY: TEST_KEY });
    await addProvider(adder.context, { model: 'mock-model' });

    const runner = createContext({ MOCK_API_KEY: TEST_KEY });
    expect(await runProviderTest(runner.context, 'mock', { json: true })).toBe(0);
    const payload = JSON.parse(runner.stdout()) as { ok: boolean; providerId: string };
    expect(payload.ok).toBe(true);
    expect(payload.providerId).toBe('mock');
    expect(runner.stdout()).not.toContain(TEST_KEY);
  });
});

describe('velanawa provider models dan model use', () => {
  it('mengambil model dari endpoint dan menyimpannya dengan --save', async () => {
    server.handler = (_request, response) => {
      sendJson(response, 200, { data: [{ id: 'model-a' }, { id: 'model-b' }] });
    };

    const { context, stdout } = createContext({ MOCK_API_KEY: TEST_KEY });
    await addProvider(context);

    expect(await runProviderModels(context, 'mock', { save: true })).toBe(0);
    expect(stdout()).toContain('model-a');
    expect(readConfig().providers[0]?.models.map((model) => model.id)).toEqual([
      'model-a',
      'model-b',
    ]);
  });

  it('melaporkan bila endpoint tidak mendukung discovery', async () => {
    server.handler = (_request, response) => {
      sendJson(response, 404, { error: 'not found' });
    };

    const { context, stdout } = createContext({ MOCK_API_KEY: TEST_KEY });
    await addProvider(context);

    expect(await runProviderModels(context, 'mock')).toBe(0);
    expect(stdout()).toContain('tidak menyediakan daftar model');
  });

  it('menjadikan model sebagai default dan menampilkannya di model list', async () => {
    const { context } = createContext({ MOCK_API_KEY: TEST_KEY });
    await addProvider(context);

    expect(await runModelUse(context, 'mock/model-z')).toBe(0);
    expect(readConfig().defaultModel).toEqual({ providerId: 'mock', modelId: 'model-z' });

    const listTarget = createContext();
    expect(await runModelList(listTarget.context, { json: true })).toBe(0);
    const payload = JSON.parse(listTarget.stdout()) as {
      defaultModel: { providerId: string; modelId: string };
    };
    expect(payload.defaultModel).toEqual({ providerId: 'mock', modelId: 'model-z' });
  });

  it('menolak selector model tanpa format provider/model', async () => {
    const { context } = createContext({ MOCK_API_KEY: TEST_KEY });
    await addProvider(context);

    await expect(runModelUse(context, 'tanpa-slash')).rejects.toBeInstanceOf(VelanawaError);
  });
});

describe('velanawa model fallback', () => {
  it('menambahkan fallback dan persist ke config.json', async () => {
    const { context, stdout } = createContext({ MOCK_API_KEY: TEST_KEY });
    await addProvider(context);

    expect(await runModelFallbackAdd(context, 'mock/mock-model')).toBe(0);
    expect(stdout()).toContain('Fallback ditambahkan: mock/mock-model');

    const config = readConfig();
    expect(config.routing?.fallback).toEqual([
      { providerId: 'mock', modelId: 'mock-model', priority: 1 },
    ]);
  });

  it('list menampilkan fallback terurut prioritas', async () => {
    const { context } = createContext({ MOCK_API_KEY: TEST_KEY });
    await addProvider(context);
    await runModelFallbackAdd(context, 'mock/one', { priority: 2 });
    await runModelFallbackAdd(context, 'mock/two', { priority: 1 });

    const listTarget = createContext();
    expect(await runModelFallbackList(listTarget.context, { json: true })).toBe(0);
    const payload = JSON.parse(listTarget.stdout()) as { fallback: { modelId: string }[] };
    expect(payload.fallback.map((entry) => entry.modelId)).toEqual(['two', 'one']);
  });

  it('remove menghapus satu fallback saja', async () => {
    const { context, stdout } = createContext({ MOCK_API_KEY: TEST_KEY });
    await addProvider(context);
    await runModelFallbackAdd(context, 'mock/one');
    await runModelFallbackAdd(context, 'mock/two');

    expect(await runModelFallbackRemove(context, 'mock/one')).toBe(0);
    expect(stdout()).toContain('Fallback dihapus: mock/one');
    expect(readConfig().routing?.fallback).toEqual([
      { providerId: 'mock', modelId: 'two', priority: 1 },
    ]);
  });

  it('clear menghapus semua fallback', async () => {
    const { context } = createContext({ MOCK_API_KEY: TEST_KEY });
    await addProvider(context);
    await runModelFallbackAdd(context, 'mock/one');

    expect(await runModelFallbackClear(context)).toBe(0);
    expect(readConfig().routing?.fallback).toEqual([]);
  });

  it('list kosong menampilkan pesan ramah', async () => {
    const { context, stdout } = createContext({ MOCK_API_KEY: TEST_KEY });
    await addProvider(context);

    expect(await runModelFallbackList(context)).toBe(0);
    expect(stdout()).toContain('Belum ada fallback.');
  });
});
