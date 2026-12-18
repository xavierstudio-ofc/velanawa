// © 2026 Velanawa · Dibuat oleh Xavier · All Rights Reserved · VLNW-XVR-20261214

import { McpStdioClient } from '../../mcp/client.js';
import { describeMcpSource } from '../../mcp/manager.js';
import { mcpToolName } from '../../mcp/protocol.js';
import {
  MCP_CONFIG_SCHEMA_VERSION,
  MCP_PROTOCOL_VERSION,
  McpError,
  type McpConfig,
  type McpInitializeResult,
  type McpServerConfig,
  type McpToolDiscovery,
} from '../../mcp/types.js';
import { parseMcpServerConfig } from '../../mcp/schema.js';
import { McpConfigStore } from '../../mcp/store.js';
import { VelanawaError } from '../../shared/errors.js';
import { sanitizeTerminal } from '../../shared/terminal.js';
import type { CliContext } from '../context.js';
import { printJson, writeErrorLine, writeLine } from '../ui/output.js';

export interface McpCliOptions {
  readonly json?: boolean;
}

export interface McpAddOptions extends McpCliOptions {
  readonly command: string;
  readonly arg?: readonly string[];
  readonly env?: readonly string[];
  readonly name?: string;
  readonly permission?: string;
  readonly timeout?: string;
  readonly enable?: boolean;
}

export interface McpEnableOptions extends McpCliOptions {
  readonly enabled: boolean;
}

function store(context: CliContext): McpConfigStore {
  return new McpConfigStore({ configDir: context.paths.configDir });
}

function oneLine(text: string, max = 110): string {
  const single = sanitizeTerminal(text).replace(/\s+/g, ' ').trim();
  return single.length <= max ? single : `${single.slice(0, max - 1)}…`;
}

function findServer(config: McpConfig, id: string): McpServerConfig {
  const server = config.servers.find((entry) => entry.id === id);
  if (server === undefined) {
    throw new McpError(
      `Server MCP tidak ditemukan: ${sanitizeTerminal(id)}`,
      'ERR_MCP_SERVER_NOT_FOUND',
    );
  }

  return server;
}

function parseEnvPair(raw: string): readonly [string, string] {
  const separator = raw.indexOf('=');
  if (separator <= 0) {
    throw new VelanawaError(`--env harus berformat NAMA=env:VARIABEL: ${sanitizeTerminal(raw)}`, {
      code: 'ERR_MCP_ENV_FLAG_INVALID',
    });
  }

  return [raw.slice(0, separator).trim(), raw.slice(separator + 1).trim()];
}

function parseTimeout(raw: string | undefined): number {
  if (raw === undefined) {
    return 30_000;
  }

  if (!/^\d+$/.test(raw.trim())) {
    throw new VelanawaError(`Timeout tidak valid: ${sanitizeTerminal(raw)}`, {
      code: 'ERR_MCP_TIMEOUT_INVALID',
    });
  }

  return Number.parseInt(raw, 10);
}

function permissionNote(permission: McpServerConfig['permission']): string {
  return permission === 'deny'
    ? 'permission deny: server tidak dihubungkan dan tool tidak diekspos ke agent'
    : 'permission ask: setiap pemanggilan tool wajib disetujui pengguna';
}

async function probeServer(
  context: CliContext,
  server: McpServerConfig,
): Promise<{
  readonly init: McpInitializeResult;
  readonly discovery: McpToolDiscovery;
  readonly durationMs: number;
}> {
  const client = new McpStdioClient({ server, workspace: context.cwd, env: context.env });
  const started = performance.now();
  try {
    const init = await client.connect();
    const discovery = await client.listTools();
    return { init, discovery, durationMs: Math.round(performance.now() - started) };
  } finally {
    await client.disconnect().catch(() => undefined);
  }
}

/** `velanawa mcp add <id> --command <cmd>`: mendaftarkan server (default belum aktif). */
export async function runMcpAdd(
  context: CliContext,
  id: string,
  options: McpAddOptions,
): Promise<number> {
  const env: Record<string, string> = {};
  for (const pair of options.env ?? []) {
    const [key, value] = parseEnvPair(pair);
    if (key in env) {
      throw new VelanawaError(`Variabel env duplikat: ${sanitizeTerminal(key)}`, {
        code: 'ERR_MCP_ENV_FLAG_DUPLICATE',
      });
    }
    env[key] = value;
  }

  const server = parseMcpServerConfig({
    id,
    name: options.name ?? id,
    transport: 'stdio',
    command: options.command,
    args: [...(options.arg ?? [])],
    env,
    permission: options.permission ?? 'ask',
    enabled: options.enable === true,
    timeoutMs: parseTimeout(options.timeout),
  });

  const configStore = store(context);
  const config = await configStore.load();
  if (config.servers.some((entry) => entry.id === server.id)) {
    throw new McpError(
      `Server MCP dengan id "${sanitizeTerminal(server.id)}" sudah ada.`,
      'ERR_MCP_SERVER_DUPLICATE',
    );
  }

  await configStore.save({
    schemaVersion: MCP_CONFIG_SCHEMA_VERSION,
    servers: [...config.servers, server],
  });

  const note = server.enabled
    ? `Server akan dicoba dihubungkan saat sesi interaktif berikutnya (ditampilkan saat startup): velanawa akan memakai permission ${server.permission}.`
    : `Server TIDAK dihubungkan otomatis. Jalankan "velanawa mcp enable ${server.id}" untuk mengaktifkan di sesi interaktif.`;

  if (options.json === true) {
    printJson(context, { added: server, file: configStore.filePath, note });
    return 0;
  }

  writeLine(context, context.theme.bold(`Server MCP ditambahkan: ${sanitizeTerminal(server.id)}`));
  writeLine(context, `  ${context.theme.dim('nama      ')} ${sanitizeTerminal(server.name)}`);
  writeLine(context, `  ${context.theme.dim('transport ')} ${server.transport}`);
  writeLine(context, `  ${context.theme.dim('sumber    ')} ${describeMcpSource(server)}`);
  writeLine(
    context,
    `  ${context.theme.dim('permission')} ${server.permission} — ${permissionNote(server.permission)}`,
  );
  writeLine(context, `  ${context.theme.dim('timeout   ')} ${String(server.timeoutMs)} ms`);
  writeLine(context, `  ${context.theme.dim('enabled   ')} ${server.enabled ? 'ya' : 'tidak'}`);
  writeLine(
    context,
    `  ${context.theme.dim('file      ')} ${sanitizeTerminal(configStore.filePath)}`,
  );
  writeLine(context);
  writeLine(context, note);
  return 0;
}

/** `velanawa mcp list`: daftar server tanpa menghubungkannya. */
export async function runMcpList(
  context: CliContext,
  options: McpCliOptions = {},
): Promise<number> {
  const configStore = store(context);
  const config = await configStore.load();

  if (options.json === true) {
    printJson(context, {
      file: configStore.filePath,
      protocolVersion: MCP_PROTOCOL_VERSION,
      servers: config.servers,
    });
    return 0;
  }

  writeLine(context, context.theme.bold('Server MCP'));
  writeLine(
    context,
    context.theme.dim(
      `file: ${sanitizeTerminal(configStore.filePath)} · protokol: ${MCP_PROTOCOL_VERSION} · transport didukung: stdio`,
    ),
  );
  writeLine(context);

  if (config.servers.length === 0) {
    writeLine(
      context,
      'Belum ada server MCP. Tambahkan dengan "velanawa mcp add <id> --command <cmd>".',
    );
    return 0;
  }

  for (const server of config.servers) {
    writeLine(
      context,
      `${context.theme.bold(sanitizeTerminal(server.id))} · ${sanitizeTerminal(server.name)}`,
    );
    writeLine(
      context,
      `  ${context.theme.dim('transport ')} ${server.transport} · permission: ${server.permission} · enabled: ${server.enabled ? 'ya' : 'tidak'} · timeout: ${String(server.timeoutMs)} ms`,
    );
    writeLine(context, `  ${context.theme.dim('sumber    ')} ${describeMcpSource(server)}`);
    writeLine(
      context,
      `  ${context.theme.dim('env       ')} ${Object.keys(server.env).length === 0 ? '-' : Object.keys(server.env).map(sanitizeTerminal).join(', ')} ${context.theme.dim('(referensi env saja)')}`,
    );
  }

  writeLine(context);
  writeLine(
    context,
    context.theme.dim(
      'Daftar ini tidak menghubungkan server. Gunakan "velanawa mcp inspect <id>" untuk discovery tool.',
    ),
  );
  return 0;
}

/** `velanawa mcp remove <id>`: menghapus konfigurasi server tanpa menyentuh proses lain. */
export async function runMcpRemove(
  context: CliContext,
  id: string,
  options: McpCliOptions = {},
): Promise<number> {
  const configStore = store(context);
  const config = await configStore.load();
  findServer(config, id);

  const remaining = config.servers.filter((entry) => entry.id !== id);
  await configStore.save({ schemaVersion: MCP_CONFIG_SCHEMA_VERSION, servers: remaining });

  if (options.json === true) {
    printJson(context, { removed: id, file: configStore.filePath });
    return 0;
  }

  writeLine(context, `Server MCP dihapus dari konfigurasi: ${sanitizeTerminal(id)}`);
  return 0;
}

/** `velanawa mcp enable|disable <id>`: opt-in eksplisit untuk sesi interaktif. */
export async function runMcpSetEnabled(
  context: CliContext,
  id: string,
  options: McpEnableOptions,
): Promise<number> {
  const configStore = store(context);
  const config = await configStore.load();
  const existing = findServer(config, id);
  const updated: McpServerConfig = { ...existing, enabled: options.enabled };
  const servers = config.servers.map((entry) => (entry.id === id ? updated : entry));
  await configStore.save({ schemaVersion: MCP_CONFIG_SCHEMA_VERSION, servers });

  const note = options.enabled
    ? updated.permission === 'deny'
      ? 'Catatan: permission server adalah deny sehingga server tetap tidak dihubungkan/diekspos.'
      : 'Server akan dicoba dihubungkan saat sesi interaktif berikutnya dan ditampilkan saat startup.'
    : 'Server tidak akan dihubungkan pada sesi interaktif berikutnya.';

  if (options.json === true) {
    printJson(context, { updated, note });
    return 0;
  }

  writeLine(
    context,
    `Server MCP ${sanitizeTerminal(id)} ${options.enabled ? 'diaktifkan' : 'dinonaktifkan'}.`,
  );
  writeLine(context, note);
  return 0;
}

/** `velanawa mcp inspect <id>`: hubungkan eksplisit, tampilkan detail + tools, lalu putus. */
export async function runMcpInspect(
  context: CliContext,
  id: string,
  options: McpCliOptions = {},
): Promise<number> {
  const configStore = store(context);
  const config = await configStore.load();
  const server = findServer(config, id);
  const probe = await probeServer(context, server);

  const tools = probe.discovery.tools.map((tool) => ({
    name: mcpToolName(server.id, tool.name),
    remoteName: tool.name,
    title: tool.title,
    description: tool.description,
    permission: server.permission,
    exposed: server.permission === 'ask',
    inputSchema: tool.inputSchema,
  }));

  if (options.json === true) {
    printJson(context, {
      server,
      file: configStore.filePath,
      protocolVersion: probe.init.protocolVersion,
      serverInfo: probe.init.serverInfo,
      durationMs: probe.durationMs,
      tools,
      rejectedTools: probe.discovery.rejected,
    });
    return 0;
  }

  writeLine(context, context.theme.bold(`Server MCP: ${sanitizeTerminal(server.id)}`));
  writeLine(context, `  ${context.theme.dim('nama      ')} ${sanitizeTerminal(server.name)}`);
  writeLine(context, `  ${context.theme.dim('transport ')} ${server.transport}`);
  writeLine(context, `  ${context.theme.dim('sumber    ')} ${describeMcpSource(server)}`);
  writeLine(
    context,
    `  ${context.theme.dim('permission')} ${server.permission} — ${permissionNote(server.permission)}`,
  );
  writeLine(context, `  ${context.theme.dim('enabled   ')} ${server.enabled ? 'ya' : 'tidak'}`);
  writeLine(
    context,
    `  ${context.theme.dim('protokol  ')} ${sanitizeTerminal(probe.init.protocolVersion)} · server: ${sanitizeTerminal(probe.init.serverInfo.name)} ${sanitizeTerminal(probe.init.serverInfo.version)}${probe.init.serverInfo.title === undefined ? '' : ` (${sanitizeTerminal(probe.init.serverInfo.title)})`}`,
  );
  writeLine(context);
  writeLine(
    context,
    `${context.theme.bold(`Tools (${String(tools.length)})`)} ${context.theme.dim(server.permission === 'ask' ? '— akan diekspos dengan approval per panggilan' : '— tidak diekspos ke agent (permission deny)')}`,
  );

  for (const tool of tools) {
    writeLine(
      context,
      `  - ${sanitizeTerminal(tool.name)} ${context.theme.dim(`(remote: ${sanitizeTerminal(tool.remoteName)})`)}`,
    );
    writeLine(context, `    ${oneLine(tool.description || 'tanpa deskripsi', 120)}`);
  }

  for (const rejected of probe.discovery.rejected) {
    writeErrorLine(
      context,
      context.theme.paint(
        'warning',
        `Tool ditolak ${sanitizeTerminal(rejected.name)}: ${sanitizeTerminal(rejected.reason)}`,
      ),
    );
  }

  if (tools.length === 0) {
    writeLine(context, context.theme.dim('  (tidak ada tool valid)'));
  }

  writeLine(context);
  writeLine(
    context,
    context.theme.dim('Koneksi inspect ditutup kembali; tidak ada tool yang didaftarkan ke agent.'),
  );
  return 0;
}

/** `velanawa mcp test <id>`: uji initialize + tools/list lalu disconnect. */
export async function runMcpTest(
  context: CliContext,
  id: string,
  options: McpCliOptions = {},
): Promise<number> {
  const configStore = store(context);
  const config = await configStore.load();
  const server = findServer(config, id);
  const probe = await probeServer(context, server);

  const payload = {
    ok: true,
    id: server.id,
    name: server.name,
    transport: server.transport,
    source: describeMcpSource(server),
    permission: server.permission,
    protocolVersion: probe.init.protocolVersion,
    serverInfo: probe.init.serverInfo,
    toolCount: probe.discovery.tools.length,
    rejectedToolCount: probe.discovery.rejected.length,
    tools: probe.discovery.tools.map((tool) => ({
      name: mcpToolName(server.id, tool.name),
      remoteName: tool.name,
      description: tool.description,
    })),
    rejectedTools: probe.discovery.rejected,
    durationMs: probe.durationMs,
  };

  if (options.json === true) {
    printJson(context, payload);
    return 0;
  }

  writeLine(
    context,
    `${context.theme.paint('primary', 'OK')} server MCP "${sanitizeTerminal(server.id)}" · ${server.transport} · ${sanitizeTerminal(probe.init.serverInfo.name)} ${sanitizeTerminal(probe.init.serverInfo.version)} · protokol ${sanitizeTerminal(probe.init.protocolVersion)} · ${String(payload.toolCount)} tool · ${String(payload.rejectedToolCount)} ditolak · ${String(probe.durationMs)} ms · permission ${server.permission}`,
  );
  writeLine(
    context,
    context.theme.dim('Koneksi uji ditutup kembali; tidak ada server yang terhubung diam-diam.'),
  );
  return 0;
}
