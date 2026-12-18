// © 2026 Velanawa · Dibuat oleh Xavier · All Rights Reserved · VLNW-XVR-20261214

import { existsSync } from 'node:fs';
import { mkdtemp, readFile, rm } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

import { afterEach, beforeEach, describe, expect, it } from 'vitest';

import { ToolRegistry } from '../../src/agent/tools.js';
import { McpManager, type McpNotice } from '../../src/mcp/manager.js';
import { parseMcpServerConfig } from '../../src/mcp/schema.js';
import type { McpServerConfig } from '../../src/mcp/types.js';

const mockServerPath = fileURLToPath(new URL('../support/mock-mcp-server.mjs', import.meta.url));

let tempRoot = '';
const managers: McpManager[] = [];

beforeEach(async () => {
  tempRoot = await mkdtemp(path.join(tmpdir(), 'velanawa-mcp-manager-'));
});

afterEach(async () => {
  await Promise.all(
    managers.splice(0).map((manager) => manager.disconnectAll().catch(() => undefined)),
  );
  if (tempRoot.length > 0) {
    await rm(tempRoot, { recursive: true, force: true });
  }
});

function serverConfig(
  id: string,
  env: Readonly<Record<string, string>>,
  overrides: Partial<McpServerConfig> = {},
): McpServerConfig {
  const base = parseMcpServerConfig({
    id,
    name: `Mock ${id}`,
    transport: 'stdio',
    command: process.execPath,
    args: [mockServerPath],
    env,
    permission: 'ask',
    enabled: true,
    timeoutMs: 5_000,
  });
  return { ...base, ...overrides };
}

async function readLog(file: string): Promise<readonly Record<string, unknown>[]> {
  try {
    const raw = await readFile(file, 'utf8');
    return raw
      .split('\n')
      .filter((line) => line.trim().length > 0)
      .map((line) => JSON.parse(line) as Record<string, unknown>);
  } catch {
    return [];
  }
}

describe('McpManager', () => {
  it('hanya menghubungkan server enabled+ask, mendaftarkan tool, dan membersihkan saat disconnect', async () => {
    const logAsk = path.join(tempRoot, 'ask.ndjson');
    const logDisabled = path.join(tempRoot, 'disabled.ndjson');
    const env = { ...process.env, MCP_LOG_ASK: logAsk, MCP_LOG_DISABLED: logDisabled };

    const disabled = serverConfig(
      'off',
      { MOCK_MCP_LOG: 'env:MCP_LOG_DISABLED' },
      { enabled: false },
    );
    const ask = serverConfig('ask', { MOCK_MCP_LOG: 'env:MCP_LOG_ASK' });
    const denied = serverConfig(
      'deny',
      { MOCK_MCP_LOG: 'env:MCP_LOG_ASK' },
      { permission: 'deny' },
    );

    const registry = new ToolRegistry();
    const notices: McpNotice[] = [];
    const manager = new McpManager({ workspace: tempRoot, registry, env });
    managers.push(manager);

    await manager.connectEnabled([disabled, ask, denied], (notice) => notices.push(notice));

    expect(existsSync(logDisabled)).toBe(false);
    expect((await readLog(logAsk)).length).toBeGreaterThan(0);

    expect(manager.connections.map((connection) => connection.id)).toEqual(['ask']);
    const connection = manager.connections[0];
    expect(connection?.name).toBe('Mock ask');
    expect(connection?.transport).toBe('stdio');
    expect(connection?.permission).toBe('ask');
    expect(connection?.protocolVersion).toBe('2025-06-18');
    expect(connection?.serverInfo.name).toBe('mock-mcp');
    expect(connection?.source).toContain('mock-mcp-server.mjs');
    expect(connection?.tools).toHaveLength(11);
    expect(connection?.tools[0]).toMatchObject({
      name: 'mcp_ask_echo',
      remoteName: 'echo',
    });
    expect(connection?.tools[0]?.description).toContain('Mengembalikan teks');
    expect(manager.hasTools).toBe(true);

    expect(
      notices.some(
        (notice) => notice.level === 'info' && /MCP "ask" terhubung/.test(notice.message),
      ),
    ).toBe(true);
    expect(
      notices.some(
        (notice) => notice.level === 'warning' && /"deny".*permission deny/.test(notice.message),
      ),
    ).toBe(true);

    const echo = registry.get('mcp_ask_echo');
    expect(echo?.permission).toBe('external');
    expect(echo?.description).toContain('[MCP ask');
    expect(registry.get('mcp_deny_echo')).toBeUndefined();
    expect(registry.get('mcp_off_echo')).toBeUndefined();

    await manager.disconnectAll();
    expect(manager.connections).toEqual([]);
    expect(manager.hasTools).toBe(false);
    expect(registry.size).toBe(0);
  });

  it('menolak server deny, duplikat, dan melaporkan kegagalan tanpa menghentikan server lain', async () => {
    const logGood = path.join(tempRoot, 'good.ndjson');
    const logBad = path.join(tempRoot, 'bad.ndjson');
    const env = {
      ...process.env,
      MCP_LOG_GOOD: logGood,
      MCP_LOG_BAD: logBad,
      MCP_PROTOCOL_BAD: '2025-11-25',
    };

    const bad = serverConfig('bad', {
      MOCK_MCP_LOG: 'env:MCP_LOG_BAD',
      MOCK_MCP_PROTOCOL: 'env:MCP_PROTOCOL_BAD',
    });
    const good = serverConfig('good', { MOCK_MCP_LOG: 'env:MCP_LOG_GOOD' });
    const denied = serverConfig(
      'deny',
      { MOCK_MCP_LOG: 'env:MCP_LOG_GOOD' },
      { permission: 'deny' },
    );

    const registry = new ToolRegistry();
    const notices: McpNotice[] = [];
    const manager = new McpManager({ workspace: tempRoot, registry, env });
    managers.push(manager);

    await manager.connectEnabled([bad, denied, good], (notice) => notices.push(notice));

    expect(manager.connections.map((connection) => connection.id)).toEqual(['good']);
    expect(registry.get('mcp_good_echo')?.permission).toBe('external');
    expect(registry.get('mcp_bad_echo')).toBeUndefined();

    const badNotice = notices.find((notice) => /MCP "bad" gagal dihubungkan/.test(notice.message));
    expect(badNotice?.level).toBe('warning');
    expect(badNotice?.message).toContain('ERR_MCP_VERSION_UNSUPPORTED');
    expect(badNotice?.message).toContain('2025-11-25');

    const duplicate = await manager.connectServer(good, (notice) => notices.push(notice));
    expect(duplicate).toBeUndefined();
    expect(notices.some((notice) => /"good" sudah terhubung/.test(notice.message))).toBe(true);

    const deniedResult = await manager.connectServer(denied, (notice) => notices.push(notice));
    expect(deniedResult).toBeUndefined();
    expect(notices.some((notice) => /"deny" memiliki permission "deny"/.test(notice.message))).toBe(
      true,
    );
    expect(manager.connections).toHaveLength(1);

    await manager.disconnectAll();
  });
});
