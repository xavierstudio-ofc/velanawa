// © 2026 Velanawa · Dibuat oleh Xavier · All Rights Reserved · VLNW-XVR-20261214

import { mkdtemp, readFile, rm } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

import { afterEach, beforeEach, describe, expect, it } from 'vitest';

import { McpStdioClient, type McpStdioClientOptions } from '../../src/mcp/client.js';
import { parseMcpServerConfig } from '../../src/mcp/schema.js';
import { McpError, type McpServerConfig } from '../../src/mcp/types.js';

const mockServerPath = fileURLToPath(new URL('../support/mock-mcp-server.mjs', import.meta.url));

interface LoggedFrame {
  readonly ts?: number;
  readonly dir?: string;
  readonly message?: {
    readonly jsonrpc?: string;
    readonly id?: number | string;
    readonly method?: string;
    readonly params?: Record<string, unknown>;
    readonly result?: unknown;
    readonly error?: unknown;
  };
  readonly event?: string;
}

interface MockSetup {
  readonly server: McpServerConfig;
  readonly logFile: string;
  readonly client: McpStdioClient;
}

let tempRoot = '';
let logCounter = 0;
const activeClients: McpStdioClient[] = [];

beforeEach(async () => {
  tempRoot = await mkdtemp(path.join(tmpdir(), 'velanawa-mcp-client-'));
  logCounter = 0;
});

afterEach(async () => {
  await Promise.all(
    activeClients.splice(0).map((client) => client.disconnect().catch(() => undefined)),
  );
  if (tempRoot.length > 0) {
    await rm(tempRoot, { recursive: true, force: true });
  }
});

function setup(
  options: {
    readonly env?: Readonly<Record<string, string>>;
    readonly overrides?: Partial<McpServerConfig>;
    readonly clientOptions?: Partial<McpStdioClientOptions>;
  } = {},
): MockSetup {
  logCounter += 1;
  const logFile = path.join(tempRoot, `log-${String(logCounter)}.ndjson`);
  const values: Record<string, string> = { MOCK_MCP_LOG: logFile, ...options.env };
  const base = parseMcpServerConfig({
    id: 'mock',
    name: 'Mock MCP',
    transport: 'stdio',
    command: process.execPath,
    args: [mockServerPath],
    env: Object.fromEntries(Object.keys(values).map((key) => [key, `env:${key}`])),
    permission: 'ask',
    enabled: true,
  });
  const server: McpServerConfig = { ...base, ...options.overrides };
  const client = new McpStdioClient({
    server,
    workspace: tempRoot,
    env: { ...process.env, ...values },
    ...options.clientOptions,
  });
  activeClients.push(client);
  return { server, logFile, client };
}

async function readLog(file: string): Promise<LoggedFrame[]> {
  let raw: string;
  try {
    raw = await readFile(file, 'utf8');
  } catch {
    return [];
  }

  return raw
    .split('\n')
    .filter((line) => line.trim().length > 0)
    .map((line) => JSON.parse(line) as LoggedFrame);
}

async function incoming(file: string): Promise<LoggedFrame[]> {
  const frames = await readLog(file);
  return frames.filter((frame) => frame.dir === 'in' && frame.message !== undefined);
}

async function waitFor<T>(
  probe: () => Promise<T | undefined> | T | undefined,
  timeoutMs = 3_000,
): Promise<T> {
  const deadline = Date.now() + timeoutMs;
  for (;;) {
    const value = await probe();
    if (value !== undefined) {
      return value;
    }

    if (Date.now() > deadline) {
      throw new Error('waitFor melebihi batas waktu.');
    }

    await new Promise<void>((resolve) => {
      setTimeout(resolve, 15);
    });
  }
}

function delay(ms: number): Promise<void> {
  return new Promise<void>((resolve) => {
    setTimeout(resolve, ms);
  });
}

function isAlive(pid: number): boolean {
  try {
    process.kill(pid, 0);
    return true;
  } catch {
    return false;
  }
}

async function expectMcpCode(promise: Promise<unknown>, code: string): Promise<McpError> {
  let caught: unknown;
  try {
    await promise;
  } catch (error) {
    caught = error;
  }

  if (!(caught instanceof McpError)) {
    throw new Error(`Diharapkan McpError, didapat: ${String(caught)}`);
  }
  expect(caught.code).toBe(code);
  return caught;
}

describe('McpStdioClient — koneksi dan handshake', () => {
  it('melakukan initialize → notifications/initialized dan disconnect graceful', async () => {
    const { client, logFile } = setup();
    const init = await client.connect();

    expect(init.protocolVersion).toBe('2025-06-18');
    expect(init.serverInfo).toEqual({
      name: 'mock-mcp',
      version: '1.0.0',
      title: 'Mock MCP Server',
    });
    expect(init.instructions).toContain('tiruan');
    expect(client.connected).toBe(true);
    expect(client.serverInfo?.protocolVersion).toBe('2025-06-18');
    expect(typeof client.pid).toBe('number');
    const pid = client.pid ?? 0;

    const frames = await waitFor(async () => {
      const entries = await incoming(logFile);
      const initFrame = entries.find((entry) => entry.message?.method === 'initialize');
      const initialized = entries.find(
        (entry) => entry.message?.method === 'notifications/initialized',
      );
      return initFrame !== undefined && initialized !== undefined ? entries : undefined;
    });

    const initIndex = frames.findIndex((entry) => entry.message?.method === 'initialize');
    const initializedIndex = frames.findIndex(
      (entry) => entry.message?.method === 'notifications/initialized',
    );
    expect(initIndex).toBeGreaterThanOrEqual(0);
    expect(initializedIndex).toBeGreaterThan(initIndex);

    const initParams = frames[initIndex]?.message?.params;
    expect(initParams).toMatchObject({
      protocolVersion: '2025-06-18',
      capabilities: {},
      clientInfo: { name: 'velanawa' },
    });
    expect(frames[initializedIndex]?.message?.params).toBeUndefined();

    await client.disconnect();
    expect(client.connected).toBe(false);
    await waitFor(() => (isAlive(pid) ? undefined : true));
  });

  it('menolak versi protokol server yang tidak didukung', async () => {
    const { client } = setup({ env: { MOCK_MCP_PROTOCOL: '2025-11-25' } });
    const error = await expectMcpCode(client.connect(), 'ERR_MCP_VERSION_UNSUPPORTED');
    expect(error.message).toContain('2025-11-25');
    expect(error.message).toContain('2025-06-18');
    expect(client.connected).toBe(false);
  });

  it('timeout initialize tidak mengirim notifications/cancelled', async () => {
    const { client, logFile } = setup({
      env: { MOCK_MCP_IGNORE_INIT: '1' },
      overrides: { timeoutMs: 150 },
    });

    await expectMcpCode(client.connect(), 'ERR_MCP_TIMEOUT');
    const entries = await incoming(logFile);
    expect(entries.some((entry) => entry.message?.method === 'initialize')).toBe(true);
    expect(entries.filter((entry) => entry.message?.method === 'notifications/cancelled')).toEqual(
      [],
    );
    expect(client.connected).toBe(false);
  });

  it('melaporkan server yang berhenti saat inisialisasi', async () => {
    const { client } = setup({ env: { MOCK_MCP_EXIT_ON_INIT: '1' } });
    const error = await expectMcpCode(client.connect(), 'ERR_MCP_DISCONNECTED');
    expect(error.message).toContain('kode 3');
  });

  it('menolak stdout yang bukan JSON valid', async () => {
    const { client } = setup({ env: { MOCK_MCP_MALFORMED: '1' } });
    await expectMcpCode(client.connect(), 'ERR_MCP_PROTOCOL');
    expect(client.connected).toBe(false);
  });

  it('menolak variabel env referensi yang belum diset tanpa menjalankan proses', async () => {
    const base = parseMcpServerConfig({
      id: 'mock',
      name: 'Mock',
      transport: 'stdio',
      command: process.execPath,
      args: [mockServerPath],
      env: { TOKEN: 'env:VELANAWA_MCP_TIDAK_ADA_12345' },
    });
    const client = new McpStdioClient({
      server: base,
      workspace: tempRoot,
      env: { PATH: process.env.PATH ?? '' },
    });
    activeClients.push(client);
    await expectMcpCode(client.connect(), 'ERR_MCP_ENV_MISSING');
  });

  it('menolak pemakaian ulang client setelah disconnect', async () => {
    const base = parseMcpServerConfig({
      id: 'mock',
      name: 'Mock',
      transport: 'stdio',
      command: process.execPath,
      args: [mockServerPath],
    });
    const client = new McpStdioClient({ server: base, workspace: tempRoot, env: process.env });
    activeClients.push(client);
    await client.disconnect();
    await expectMcpCode(client.connect(), 'ERR_MCP_STATE');
  });
});

describe('McpStdioClient — tools/list', () => {
  it('menemukan seluruh tool dan menyanasi schema (membuang keyword tak didukung)', async () => {
    const { client } = setup();
    await client.connect();
    const discovery = await client.listTools();

    expect(discovery.rejected).toEqual([]);
    expect(discovery.tools.map((tool) => tool.name)).toEqual([
      'echo',
      'add',
      'slow',
      'hang',
      'fail',
      'rpc_error',
      'env',
      'ansi',
      'structured',
      'image',
      'crash',
    ]);

    const add = discovery.tools.find((tool) => tool.name === 'add');
    expect(add?.inputSchema).not.toHaveProperty('$schema');
    expect(JSON.stringify(add?.inputSchema)).not.toContain('pattern');
    const properties = add?.inputSchema.properties as Record<string, Record<string, unknown>>;
    expect(properties.a).toEqual({ type: 'number', minimum: -1000, maximum: 1000 });
    expect(add?.inputSchema.required).toEqual(['a', 'b']);

    const echo = discovery.tools.find((tool) => tool.name === 'echo');
    expect(echo?.title).toBe('Echo');
    expect(echo?.description).toContain('Mengembalikan teks');
    await client.disconnect();
  });

  it('mengikuti pagination tools/list dengan nextCursor', async () => {
    const { client, logFile } = setup({ env: { MOCK_MCP_PAGINATE: '1' } });
    await client.connect();
    const discovery = await client.listTools();

    expect(discovery.tools).toHaveLength(11);
    expect(discovery.rejected).toEqual([]);

    const requests = (await incoming(logFile)).filter(
      (entry) => entry.message?.method === 'tools/list',
    );
    expect(requests).toHaveLength(2);
    expect(requests[0]?.message?.params).toEqual({});
    expect(requests[1]?.message?.params).toEqual({ cursor: 'page-2' });
    await client.disconnect();
  });

  it('melaporkan tool tidak valid tanpa menggagalkan tool lain', async () => {
    const { client } = setup({ env: { MOCK_MCP_BAD_TOOL: '1' } });
    await client.connect();
    const discovery = await client.listTools();

    expect(discovery.tools).toHaveLength(11);
    expect(discovery.rejected.map((entry) => entry.name)).toEqual(['invalid_tool', 'bad name!']);
    expect(discovery.rejected[0]?.reason).toMatch(/inputSchema/);
    expect(discovery.rejected[1]?.reason).toMatch(/Nama tool MCP tidak valid/);
    await client.disconnect();
  });

  it('mendukung server tanpa tool dan menolak server tanpa capability tools', async () => {
    const empty = setup({ env: { MOCK_MCP_NO_TOOLS: '1' } });
    await empty.client.connect();
    expect(await empty.client.listTools()).toEqual({ tools: [], rejected: [] });
    await empty.client.disconnect();

    const noCapability = setup({ env: { MOCK_MCP_NO_TOOLS_CAPABILITY: '1' } });
    await noCapability.client.connect();
    await expectMcpCode(noCapability.client.listTools(), 'ERR_MCP_CAPABILITY');
    await noCapability.client.disconnect();
  });
});

describe('McpStdioClient — tools/call', () => {
  it('memanggil tool, memformat hasil teks/error, dan mengirim argumen benar', async () => {
    const { client, logFile } = setup();
    await client.connect();

    expect(await client.callTool('echo', { text: 'halo' })).toEqual({
      output: 'echo:halo',
      isError: false,
    });
    expect(await client.callTool('add', { a: 2, b: 5, label: 'abc' })).toEqual({
      output: 'sum=7:abc',
      isError: false,
    });
    expect(await client.callTool('fail', {})).toEqual({
      output: 'kegagalan tool dari server',
      isError: true,
    });
    expect((await client.callTool('ansi', {})).output).toBe('merahselesai');
    expect((await client.callTool('structured', {})).output).toBe('{"ok":true,"value":42}');

    const image = await client.callTool('image', {});
    expect(image.isError).toBe(false);
    expect(image.output).toContain('[konten image image/png: 3 byte base64 tidak ditampilkan]');
    expect(image.output).toContain('[konten audio audio/wav: 3 byte base64 tidak ditampilkan]');
    expect(image.output).toContain('[tautan resource: doc <file:///contoh/doc.md>]');
    expect(image.output).toContain('resource text');
    expect(image.output).toContain('[konten masa_depan tidak didukung]');
    expect(image.output).toContain('teks aman');
    expect(image.output).not.toContain('QUJD');

    const callFrames = (await incoming(logFile)).filter(
      (entry) => entry.message?.method === 'tools/call',
    );
    expect(callFrames[0]?.message?.params).toEqual({ name: 'echo', arguments: { text: 'halo' } });
    expect(callFrames[1]?.message?.params).toEqual({
      name: 'add',
      arguments: { a: 2, b: 5, label: 'abc' },
    });
    await client.disconnect();
  });

  it('meneruskan error JSON-RPC sebagai ERR_MCP_RPC dan koneksi tetap hidup', async () => {
    const { client } = setup();
    await client.connect();

    const error = await expectMcpCode(client.callTool('rpc_error', {}), 'ERR_MCP_RPC');
    expect(error.rpcCode).toBe(-32000);
    expect(error.message).toContain('rpc boom dari server');

    const unknown = await expectMcpCode(client.callTool('tidak_ada', {}), 'ERR_MCP_RPC');
    expect(unknown.rpcCode).toBe(-32602);

    expect((await client.callTool('echo', { text: 'masih hidup' })).output).toBe(
      'echo:masih hidup',
    );
    await client.disconnect();
  });

  it('timeout mengirim notifications/cancelled dan respons terlambat diabaikan', async () => {
    const { client, logFile } = setup();
    await client.connect();

    await expectMcpCode(client.callTool('slow', { ms: 180 }, { timeoutMs: 40 }), 'ERR_MCP_TIMEOUT');

    const frames = await waitFor(async () => {
      const entries = await incoming(logFile);
      const call = entries.find((entry) => entry.message?.method === 'tools/call');
      const cancel = entries.find((entry) => entry.message?.method === 'notifications/cancelled');
      return call !== undefined && cancel !== undefined ? { call, cancel } : undefined;
    });

    expect(frames.cancel.message?.params).toEqual({
      requestId: frames.call.message?.id,
      reason: 'Timeout',
    });

    // Biarkan server mengirim respons terlambat untuk id lama; client mengabaikannya.
    await delay(220);
    expect((await client.callTool('echo', { text: 'setelah timeout' })).output).toBe(
      'echo:setelah timeout',
    );
    await client.disconnect();
  });

  it('abort membatalkan permintaan dan mengirim notifications/cancelled', async () => {
    const { client, logFile } = setup();
    await client.connect();

    const controller = new AbortController();
    const pending = client.callTool('hang', {}, { timeoutMs: 5_000, signal: controller.signal });

    const call = await waitFor(async () => {
      const entries = await incoming(logFile);
      return entries.find((entry) => entry.message?.method === 'tools/call');
    });

    controller.abort();
    await expectMcpCode(pending, 'ERR_MCP_CANCELLED');

    const cancel = await waitFor(async () => {
      const entries = await incoming(logFile);
      return entries.find((entry) => entry.message?.method === 'notifications/cancelled');
    });
    expect(cancel.message?.params).toEqual({
      requestId: call.message?.id,
      reason: 'Dibatalkan oleh pengguna',
    });

    // Koneksi tetap sehat setelah pembatalan.
    expect((await client.callTool('echo', { text: 'setelah abort' })).output).toBe(
      'echo:setelah abort',
    );

    // Signal yang sudah dibatalkan tidak mengirim request baru.
    const pre = new AbortController();
    pre.abort();
    await expectMcpCode(
      client.callTool('echo', { text: 'tidak dikirim' }, { signal: pre.signal }),
      'ERR_MCP_CANCELLED',
    );
    const callCount = (await incoming(logFile)).filter(
      (entry) => entry.message?.method === 'tools/call',
    ).length;
    expect(callCount).toBe(2);
    await client.disconnect();
  });

  it('me-redaksi secret dari env referensi pada output tool dan stderr', async () => {
    const secret = 'nilai-rahasia-mcp-98765';
    const { client } = setup({
      env: { MOCK_MCP_STDERR: '1', MOCK_SECRET: secret },
    });
    await client.connect();

    const stderr = await waitFor(() => {
      const summary = client.stderrSummary;
      return summary.includes('[REDACTED]') ? summary : undefined;
    });
    expect(stderr).not.toContain(secret);
    expect(stderr).toContain('stderr: auth [REDACTED]');

    const outcome = await client.callTool('env', {});
    expect(outcome.output).toBe('env:[REDACTED]');
    expect(outcome.output).not.toContain(secret);
    await client.disconnect();
  });

  it('menolak argumen keluar yang melebihi batas ukuran pesan', async () => {
    const { client } = setup({ clientOptions: { maxMessageBytes: 2_048 } });
    await client.connect();

    await expectMcpCode(
      client.callTool('echo', { text: 'x'.repeat(4_000) }),
      'ERR_MCP_MESSAGE_TOO_LARGE',
    );
    expect((await client.callTool('echo', { text: 'kecil' })).output).toBe('echo:kecil');
    await client.disconnect();
  });

  it('menolak semua request tertunda dan menutup koneksi saat server crash', async () => {
    const { client } = setup();
    await client.connect();

    await expectMcpCode(client.callTool('crash', {}), 'ERR_MCP_DISCONNECTED');
    expect(client.connected).toBe(false);
    await expectMcpCode(client.callTool('echo', { text: 'x' }), 'ERR_MCP_DISCONNECTED');
    await client.disconnect();
  });

  it('disconnect memaksa berhenti server yang mengabaikan penutupan stdin', async () => {
    const { client } = setup({
      env: { MOCK_MCP_IGNORE_STDIN_CLOSE: '1' },
      clientOptions: { shutdownGraceMs: 120 },
    });
    await client.connect();
    const pid = client.pid ?? 0;
    expect(pid).toBeGreaterThan(0);
    expect(isAlive(pid)).toBe(true);

    await client.disconnect();
    expect(client.connected).toBe(false);
    await waitFor(() => (isAlive(pid) ? undefined : true));
  });
});
