// © 2026 Velanawa · Dibuat oleh Xavier · All Rights Reserved · VLNW-XVR-20261214

import { mkdtemp, readFile, readdir, rm, stat, writeFile } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import path from 'node:path';

import { afterEach, beforeEach, describe, expect, it } from 'vitest';

import { parseMcpConfig, parseMcpServerConfig, validateMcpConfig } from '../../src/mcp/schema.js';
import { McpConfigStore } from '../../src/mcp/store.js';
import { McpError } from '../../src/mcp/types.js';

function server(overrides: Record<string, unknown> = {}): Record<string, unknown> {
  return {
    id: 'demo',
    name: 'Demo MCP',
    transport: 'stdio',
    command: 'node',
    args: ['server.js'],
    env: {},
    permission: 'ask',
    enabled: false,
    timeoutMs: 30_000,
    ...overrides,
  };
}

function config(servers: readonly unknown[] = [server()]): Record<string, unknown> {
  return { schemaVersion: 1, servers };
}

async function expectMcpError(action: () => unknown, code: string): Promise<McpError> {
  let caught: unknown;
  try {
    await action();
  } catch (error) {
    caught = error;
  }

  if (!(caught instanceof McpError)) {
    throw new Error(`Diharapkan McpError, didapat: ${String(caught)}`);
  }
  expect(caught.code).toBe(code);
  return caught;
}

describe('schema mcp.json', () => {
  it('menerima konfigurasi valid dengan server kosong', () => {
    expect(parseMcpConfig({ schemaVersion: 1, servers: [] })).toEqual({
      schemaVersion: 1,
      servers: [],
    });
    expect(validateMcpConfig({ schemaVersion: 1 })).toEqual([]);
  });

  it('mengisi default args, env, permission ask, enabled false, dan timeout', () => {
    const parsed = parseMcpConfig({
      schemaVersion: 1,
      servers: [
        {
          id: 'demo',
          name: 'Demo',
          transport: 'stdio',
          command: 'node',
        },
      ],
    });

    expect(parsed.servers[0]).toEqual({
      id: 'demo',
      name: 'Demo',
      transport: 'stdio',
      command: 'node',
      args: [],
      env: {},
      permission: 'ask',
      enabled: false,
      timeoutMs: 30_000,
    });
  });

  it('menerima referensi env:NAMA dan permission deny', () => {
    const parsed = parseMcpServerConfig(
      server({
        env: { API_TOKEN: 'env:MCP_API_TOKEN', MODE: 'env:MCP_MODE' },
        permission: 'deny',
        enabled: true,
        timeoutMs: 1_000,
      }),
    );

    expect(parsed.env).toEqual({ API_TOKEN: 'env:MCP_API_TOKEN', MODE: 'env:MCP_MODE' });
    expect(parsed.permission).toBe('deny');
    expect(parsed.enabled).toBe(true);
    expect(parsed.timeoutMs).toBe(1_000);
  });

  it('tidak pernah mengizinkan permission allow atau transport selain stdio', async () => {
    await expectMcpError(
      () => parseMcpConfig(config([server({ permission: 'allow' })])),
      'ERR_MCP_CONFIG_INVALID',
    );
    await expectMcpError(
      () => parseMcpConfig(config([server({ transport: 'http' })])),
      'ERR_MCP_CONFIG_INVALID',
    );
    await expectMcpError(
      () => parseMcpConfig(config([server({ transport: 'sse' })])),
      'ERR_MCP_CONFIG_INVALID',
    );
  });

  it.each([
    ['schemaVersion salah', { schemaVersion: 2, servers: [] }],
    ['field tak dikenal', { ...config(), extra: true }],
    ['field server tak dikenal', config([server({ autoApprove: true })])],
    ['id duplikat', config([server(), server()])],
    ['id huruf besar', config([server({ id: 'Demo' })])],
    ['id kosong', config([server({ id: '' })])],
    ['command kosong', config([server({ command: '   ' })])],
    ['command karakter kontrol', config([server({ command: 'node\u0000' })])],
    ['arg mengandung NUL', config([server({ args: ['a\u0000b'] })])],
    ['env plaintext (bukan referensi)', config([server({ env: { TOKEN: 'rahasia' } })])],
    ['env referensi salah awalan', config([server({ env: { TOKEN: 'file:TOKEN' } })])],
    ['env nama variabel tidak valid', config([server({ env: { '1BAD': 'env:OK' } })])],
    ['timeout terlalu kecil', config([server({ timeoutMs: 999 })])],
    ['timeout terlalu besar', config([server({ timeoutMs: 600_001 })])],
    ['timeout bukan integer', config([server({ timeoutMs: 1500.5 })])],
    ['enabled bukan boolean', config([server({ enabled: 'true' })])],
    ['nama mengandung kontrol', config([server({ name: 'Demo\u001b[31m' })])],
  ])('menolak %s', async (_label, input) => {
    const issues = validateMcpConfig(input);
    expect(issues.length).toBeGreaterThan(0);
    await expectMcpError(() => parseMcpConfig(input), 'ERR_MCP_CONFIG_INVALID');
  });

  it('membatasi jumlah server, argumen, dan env', () => {
    const manyServers = Array.from({ length: 33 }, (_, index) =>
      server({ id: `server-${String(index)}` }),
    );
    expect(validateMcpConfig(config(manyServers)).length).toBeGreaterThan(0);

    const manyArgs = Array.from({ length: 65 }, () => 'a');
    expect(validateMcpConfig(config([server({ args: manyArgs })])).length).toBeGreaterThan(0);

    const manyEnv = Object.fromEntries(
      Array.from({ length: 33 }, (_, index) => [
        `VAR_${String(index)}`,
        `env:SRC_${String(index)}`,
      ]),
    );
    expect(validateMcpConfig(config([server({ env: manyEnv })])).length).toBeGreaterThan(0);
  });
});

describe('McpConfigStore', () => {
  let root = '';
  let configDir = '';

  beforeEach(async () => {
    root = await mkdtemp(path.join(tmpdir(), 'velanawa-mcp-config-'));
    configDir = path.join(root, 'config');
  });

  afterEach(async () => {
    if (root.length > 0) {
      await rm(root, { recursive: true, force: true });
    }
  });

  it('mengembalikan konfigurasi default bila mcp.json belum ada', async () => {
    const store = new McpConfigStore({ configDir });
    expect(store.filePath).toBe(path.join(configDir, 'mcp.json'));
    expect(await store.exists()).toBe(false);
    expect(await store.load()).toEqual({ schemaVersion: 1, servers: [] });
  });

  it('menyimpan dan memuat ulang konfigurasi secara atomik', async () => {
    const store = new McpConfigStore({ configDir });
    const payload = parseMcpConfig(
      config([
        server({
          env: { TOKEN: 'env:MCP_TOKEN' },
          permission: 'deny',
          enabled: true,
        }),
      ]),
    );

    await store.save(payload);
    expect(await store.exists()).toBe(true);
    expect(await store.load()).toEqual(payload);

    const raw = await readFile(store.filePath, 'utf8');
    expect(raw.endsWith('\n')).toBe(true);
    expect(JSON.parse(raw)).toEqual(payload);

    const entries = await readdir(configDir);
    expect(entries).toEqual(['mcp.json']);

    if (process.platform !== 'win32') {
      const info = await stat(store.filePath);
      expect(info.mode & 0o777).toBe(0o600);
    }
  });

  it('menolak JSON rusak tanpa mereset file pengguna', async () => {
    const store = new McpConfigStore({ configDir });
    await store.save({ schemaVersion: 1, servers: [] });
    await writeFile(store.filePath, '{rusak', 'utf8');

    await expectMcpError(() => store.load(), 'ERR_MCP_CONFIG_MALFORMED');
    const after = await readFile(store.filePath, 'utf8');
    expect(after).toBe('{rusak');
    expect((await readdir(configDir)).sort()).toEqual(['mcp.json']);
  });

  it('menolak schema tidak valid saat load dan save', async () => {
    const store = new McpConfigStore({ configDir });
    await store.save({ schemaVersion: 1, servers: [] });
    await writeFile(
      store.filePath,
      JSON.stringify({ schemaVersion: 1, servers: [server({ permission: 'allow' })] }),
      'utf8',
    );

    await expectMcpError(() => store.load(), 'ERR_MCP_CONFIG_MALFORMED');
    await expectMcpError(
      () =>
        store.save({
          schemaVersion: 1,
          servers: [{ id: 'a' } as never],
        }),
      'ERR_MCP_CONFIG_INVALID',
    );

    // Save gagal tidak boleh meninggalkan file sementara.
    expect((await readdir(configDir)).sort()).toEqual(['mcp.json']);
  });

  it('menolak save dengan konfigurasi tidak valid', async () => {
    const store = new McpConfigStore({ configDir });
    const invalid = {
      schemaVersion: 1,
      servers: [server({ permission: 'allow' }) as never],
    } as never;

    await expectMcpError(() => store.save(invalid), 'ERR_MCP_CONFIG_INVALID');
    expect(await store.exists()).toBe(false);
  });
});
