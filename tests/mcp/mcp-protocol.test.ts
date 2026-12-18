// © 2026 Velanawa · Dibuat oleh Xavier · All Rights Reserved · VLNW-XVR-20261214

import { describe, expect, it, vi } from 'vitest';

import { DEFAULT_AGENT_BUDGET, type ToolDefinition } from '../../src/agent/types.js';
import { ToolRegistry } from '../../src/agent/tools.js';
import { buildMcpServerEnv, type McpStdioClient } from '../../src/mcp/client.js';
import {
  formatToolCallResult,
  mcpToolName,
  parseDiscoveredTool,
  parseInitializeResult,
  parseToolsListPage,
  sanitizeToolInputSchema,
  serverSupportsTools,
} from '../../src/mcp/protocol.js';
import { parseMcpServerConfig } from '../../src/mcp/schema.js';
import {
  buildMcpToolName,
  createMcpToolDefinition,
  registerMcpTools,
} from '../../src/mcp/tools.js';
import { McpError, type McpDiscoveredTool } from '../../src/mcp/types.js';

function expectMcpError(action: () => unknown, code: string): McpError {
  let caught: unknown;
  try {
    action();
  } catch (error) {
    caught = error;
  }

  if (!(caught instanceof McpError)) {
    throw new Error(`Diharapkan McpError, didapat: ${String(caught)}`);
  }
  expect(caught.code).toBe(code);
  return caught;
}

const INIT_RESULT = {
  protocolVersion: '2025-06-18',
  capabilities: { tools: { listChanged: false } },
  serverInfo: { name: 'mock', version: '1.0.0' },
  instructions: 'Instruksi server.',
};

describe('parseInitializeResult', () => {
  it('menerima hasil initialize protokol 2025-06-18', () => {
    const parsed = parseInitializeResult({
      ...INIT_RESULT,
      serverInfo: { name: 'mock', version: '1.0.0', title: 'Mock' },
    });

    expect(parsed.protocolVersion).toBe('2025-06-18');
    expect(parsed.serverInfo).toEqual({ name: 'mock', version: '1.0.0', title: 'Mock' });
    expect(parsed.instructions).toBe('Instruksi server.');
    expect(serverSupportsTools(parsed)).toBe(true);
  });

  it('menolak versi protokol lain dengan kode ERR_MCP_VERSION_UNSUPPORTED', () => {
    for (const version of ['2024-11-05', '2025-03-26', '2025-11-25', '2026-07-28', '']) {
      const error = expectMcpError(
        () => parseInitializeResult({ ...INIT_RESULT, protocolVersion: version }),
        version === '' ? 'ERR_MCP_PROTOCOL' : 'ERR_MCP_VERSION_UNSUPPORTED',
      );
      if (version !== '') {
        expect(error.message).toContain('2025-06-18');
      }
    }
  });

  it.each([
    ['bukan objek', null],
    ['capabilities bukan objek', { ...INIT_RESULT, capabilities: [] }],
    ['serverInfo tidak ada', { ...INIT_RESULT, serverInfo: undefined }],
    ['serverInfo.name kosong', { ...INIT_RESULT, serverInfo: { name: '', version: '1' } }],
    ['serverInfo.version bukan string', { ...INIT_RESULT, serverInfo: { name: 'a', version: 1 } }],
    [
      'serverInfo.title bukan string',
      { ...INIT_RESULT, serverInfo: { name: 'a', version: '1', title: 1 } },
    ],
    ['instructions bukan string', { ...INIT_RESULT, instructions: 123 }],
  ])('menolak hasil initialize rusak: %s', (_label, raw) => {
    expectMcpError(() => parseInitializeResult(raw), 'ERR_MCP_PROTOCOL');
  });

  it('membersihkan karakter kontrol dari teks server', () => {
    const parsed = parseInitializeResult({
      ...INIT_RESULT,
      serverInfo: { name: 'mock\u001b[31m', version: '1.0.0' },
      instructions: 'Aman\u0007 ya',
    });
    expect(parsed.serverInfo.name).toBe('mock');
    expect(parsed.instructions).toBe('Aman ya');
  });

  it('serverSupportsTools false bila capability tools tidak ada', () => {
    const parsed = parseInitializeResult({ ...INIT_RESULT, capabilities: {} });
    expect(serverSupportsTools(parsed)).toBe(false);
  });
});

describe('parseToolsListPage', () => {
  it('menerima halaman valid dengan nextCursor', () => {
    expect(parseToolsListPage({ tools: [], nextCursor: 'abc' })).toEqual({
      tools: [],
      nextCursor: 'abc',
    });
    expect(parseToolsListPage({ tools: [] })).toEqual({ tools: [], nextCursor: undefined });
  });

  it.each([
    ['bukan objek', 'x'],
    ['tools bukan array', { tools: {} }],
    ['nextCursor kosong', { tools: [], nextCursor: '' }],
    ['nextCursor bukan string', { tools: [], nextCursor: 5 }],
    ['nextCursor terlalu panjang', { tools: [], nextCursor: 'x'.repeat(1025) }],
    ['tools melebihi 256', { tools: Array.from({ length: 257 }, () => ({})) }],
  ])('menolak halaman rusak: %s', (_label, raw) => {
    expectMcpError(() => parseToolsListPage(raw), 'ERR_MCP_PROTOCOL');
  });
});

describe('sanitizeToolInputSchema', () => {
  it('mempertahankan subset JSON Schema yang didukung dan membuang keyword lain', () => {
    const schema = sanitizeToolInputSchema({
      $schema: 'https://json-schema.org/draft/2020-12/schema',
      type: 'object',
      description: 'Deskripsi root',
      properties: {
        nama: {
          type: 'string',
          minLength: 1,
          maxLength: 50,
          pattern: '^(a+)+$',
          description: 'Nama',
        },
        jumlah: { type: 'integer', minimum: 0, maximum: 10 },
        mode: { type: 'string', enum: ['cepat', 'lambat'] },
        daftar: {
          type: 'array',
          items: { type: 'number' },
          minItems: 1,
          maxItems: 5,
        },
        bersyarat: { oneOf: [{ type: 'string' }, { type: 'number' }], $ref: '#/x' },
      },
      required: ['nama'],
      additionalProperties: false,
    });

    expect(schema.type).toBe('object');
    expect(schema.description).toBe('Deskripsi root');
    expect(schema.required).toEqual(['nama']);
    expect(schema.additionalProperties).toBe(false);
    expect(schema.$schema).toBeUndefined();
    expect(JSON.stringify(schema)).not.toContain('$schema');
    expect(JSON.stringify(schema)).not.toContain('pattern');
    expect(JSON.stringify(schema)).not.toContain('oneOf');

    const properties = schema.properties as Record<string, Record<string, unknown>>;
    expect(properties.nama).toEqual({
      type: 'string',
      minLength: 1,
      maxLength: 50,
      description: 'Nama',
    });
    expect(properties.jumlah).toMatchObject({ type: 'integer', minimum: 0, maximum: 10 });
    expect(properties.mode?.enum).toEqual(['cepat', 'lambat']);
    expect(properties.daftar).toMatchObject({
      type: 'array',
      minItems: 1,
      maxItems: 5,
      items: { type: 'number' },
    });
    expect(properties.bersyarat).toEqual({});
  });

  it('menerima array type, additionalProperties schema, dan null', () => {
    const schema = sanitizeToolInputSchema({
      type: 'object',
      properties: {
        nilai: { type: ['string', 'null'] },
        bebas: { type: 'object', additionalProperties: { type: 'boolean' } },
      },
    });
    const properties = schema.properties as Record<string, Record<string, unknown>>;
    expect(properties.nilai?.type).toEqual(['string', 'null']);
    expect(properties.bebas?.additionalProperties).toEqual({ type: 'boolean' });
  });

  it.each([
    ['bukan objek', 'object'],
    ['root bukan object', { type: 'string' }],
    ['root tanpa type', { properties: {} }],
    ['properties bukan objek', { type: 'object', properties: [] }],
    ['tipe tidak dikenal', { type: 'object', properties: { x: { type: 'date' } } }],
    ['array type kosong', { type: 'object', properties: { x: { type: [] } } }],
    ['enum kosong', { type: 'object', properties: { x: { type: 'string', enum: [] } } }],
    ['enum objek', { type: 'object', properties: { x: { enum: [{ a: 1 }] } } }],
    ['required bukan array', { type: 'object', required: 'x' }],
    ['required duplikat', { type: 'object', required: ['x', 'x'] }],
    ['additionalProperties angka', { type: 'object', additionalProperties: 1 }],
    ['minItems negatif', { type: 'object', properties: { x: { type: 'array', minItems: -1 } } }],
    [
      'minLength pecahan',
      { type: 'object', properties: { x: { type: 'string', minLength: 1.5 } } },
    ],
    ['minimum NaN', { type: 'object', properties: { x: { type: 'number', minimum: Number.NaN } } }],
    [
      'properti __proto__',
      JSON.parse('{"type":"object","properties":{"__proto__":{"type":"string"}}}'),
    ],
    ['properti constructor', { type: 'object', properties: { constructor: { type: 'string' } } }],
    ['properti nama kontrol', { type: 'object', properties: { 'a\u0007': { type: 'string' } } }],
    ['enum mengandung kontrol', { type: 'object', properties: { x: { enum: ['a\u001b'] } } }],
  ])('menolak schema tidak aman: %s', (_label, raw) => {
    expectMcpError(() => sanitizeToolInputSchema(raw), 'ERR_MCP_TOOL_SCHEMA_INVALID');
  });

  it('menolak kedalaman schema melebihi batas', () => {
    let node: Record<string, unknown> = { type: 'string' };
    for (let depth = 0; depth < 20; depth += 1) {
      node = { type: 'object', properties: { anak: node } };
    }
    expectMcpError(
      () => sanitizeToolInputSchema({ type: 'object', properties: { root: node } }),
      'ERR_MCP_TOOL_SCHEMA_INVALID',
    );
  });
});

describe('parseDiscoveredTool', () => {
  it('memvalidasi dan menyalin tool yang valid', () => {
    const tool = parseDiscoveredTool({
      name: 'echo',
      title: 'Echo',
      description: 'Mengembalikan teks.',
      inputSchema: { type: 'object', properties: { text: { type: 'string' } }, required: ['text'] },
      annotations: { readOnlyHint: true },
    });

    expect(tool.name).toBe('echo');
    expect(tool.title).toBe('Echo');
    expect(tool.description).toBe('Mengembalikan teks.');
    expect(tool.inputSchema.type).toBe('object');
    expect('annotations' in tool).toBe(false);
  });

  it('menerima deskripsi kosong/tidak ada', () => {
    const tool = parseDiscoveredTool({ name: 'a.b:c-d_1', inputSchema: { type: 'object' } });
    expect(tool.description).toBe('');
  });

  it.each([
    ['bukan objek', 'echo', 'ERR_MCP_TOOL_INVALID'],
    ['nama tidak ada', { inputSchema: { type: 'object' } }, 'ERR_MCP_TOOL_INVALID'],
    [
      'nama mengandung spasi',
      { name: 'bad name', inputSchema: { type: 'object' } },
      'ERR_MCP_TOOL_INVALID',
    ],
    [
      'nama diawali tanda',
      { name: '-echo', inputSchema: { type: 'object' } },
      'ERR_MCP_TOOL_INVALID',
    ],
    [
      'nama terlalu panjang',
      { name: 'a'.repeat(129), inputSchema: { type: 'object' } },
      'ERR_MCP_TOOL_INVALID',
    ],
    [
      'deskripsi bukan string',
      { name: 'echo', description: 1, inputSchema: { type: 'object' } },
      'ERR_MCP_TOOL_INVALID',
    ],
    [
      'title bukan string',
      { name: 'echo', title: {}, inputSchema: { type: 'object' } },
      'ERR_MCP_TOOL_INVALID',
    ],
    ['inputSchema tidak ada', { name: 'echo' }, 'ERR_MCP_TOOL_SCHEMA_INVALID'],
  ])('menolak tool rusak: %s', (_label, raw, code) => {
    expectMcpError(() => parseDiscoveredTool(raw), code);
  });
});

describe('formatToolCallResult', () => {
  it('menggabungkan konten teks dan meneruskan isError', () => {
    const result = formatToolCallResult({
      content: [
        { type: 'text', text: 'baris satu' },
        { type: 'text', text: 'baris dua' },
      ],
    });
    expect(result).toEqual({ output: 'baris satu\nbaris dua', isError: false });

    expect(formatToolCallResult({ content: [], isError: true })).toEqual({
      output: '',
      isError: true,
    });
  });

  it('meringkas konten biner, resource, dan tipe tak dikenal tanpa membocorkan base64', () => {
    const result = formatToolCallResult({
      content: [
        { type: 'image', data: 'QUJDREVG', mimeType: 'image/png' },
        { type: 'audio', data: 'QUJDREVG', mimeType: 'audio/wav' },
        { type: 'resource_link', name: 'doc', uri: 'file:///a.md' },
        {
          type: 'resource',
          resource: { uri: 'file:///b.txt', mimeType: 'text/plain', text: 'isi resource' },
        },
        { type: 'masa_depan', x: 1 },
      ],
    });

    expect(result.output).toContain('[konten image image/png: 6 byte base64 tidak ditampilkan]');
    expect(result.output).toContain('[konten audio audio/wav: 6 byte base64 tidak ditampilkan]');
    expect(result.output).toContain('[tautan resource: doc <file:///a.md>]');
    expect(result.output).toContain('isi resource');
    expect(result.output).toContain('[konten masa_depan tidak didukung]');
    expect(result.output).not.toContain('QUJDREVG');
  });

  it('memakai structuredContent hanya bila tidak ada teks', () => {
    expect(formatToolCallResult({ content: [], structuredContent: { ok: true } }).output).toBe(
      '{"ok":true}',
    );
    expect(
      formatToolCallResult({
        content: [{ type: 'text', text: 'ada teks' }],
        structuredContent: { ok: true },
      }).output,
    ).toBe('ada teks');
    expect(formatToolCallResult({ structuredContent: { a: 1 } }).output).toBe('{"a":1}');
  });

  it('membersihkan escape ANSI dan meredaksi secret yang diketahui', () => {
    const result = formatToolCallResult(
      {
        content: [
          {
            type: 'text',
            text: '\u001b[31mmerah\u001b[0m\u0007 token=super-rahasia-12345 api_key=abc12345',
          },
        ],
      },
      ['super-rahasia-12345'],
    );

    expect(result.output).not.toContain('super-rahasia-12345');
    expect(result.output).not.toContain('\u001b');
    expect(result.output).toContain('[REDACTED]');
    expect(result.output).toContain('merah');
  });

  it.each([
    ['bukan objek', null],
    ['content bukan array', { content: {} }],
    ['isError bukan boolean', { content: [], isError: 'ya' }],
    ['item bukan objek', { content: ['teks'] }],
    ['item tanpa type', { content: [{ text: 'x' }] }],
    ['text tanpa field text', { content: [{ type: 'text' }] }],
    ['resource tertanam rusak', { content: [{ type: 'resource', resource: 'x' }] }],
  ])('menolak hasil tools/call rusak: %s', (_label, raw) => {
    expectMcpError(() => formatToolCallResult(raw), 'ERR_MCP_PROTOCOL');
  });
});

describe('mcpToolName dan registrasi tool', () => {
  it('membuat nama ber-namespace yang aman dan deterministik', () => {
    expect(mcpToolName('demo', 'echo')).toBe('mcp_demo_echo');
    expect(mcpToolName('my-server', 'tool.name:v1')).toBe('mcp_my_server_tool_name_v1');

    const longServer = 's'.repeat(30);
    const longTool = 't'.repeat(100);
    const hashed = mcpToolName(longServer, longTool);
    expect(hashed).toMatch(/^[a-z][a-z0-9_]{0,63}$/);
    expect(hashed.length).toBeLessThanOrEqual(64);
    expect(mcpToolName(longServer, longTool)).toBe(hashed);
    expect(hashed).not.toBe(mcpToolName(longServer, `${longTool}x`));

    expect(mcpToolName('', '')).toBe('mcp_server_tool');
  });

  it('membuat nama unik saat bentrok', () => {
    const existing = new Set(['mcp_demo_echo']);
    const name = buildMcpToolName('demo', 'echo', existing);
    expect(existing.has(name)).toBe(false);
    expect(name).toMatch(/^[a-z][a-z0-9_]{0,63}$/);
    expect(name.length).toBeLessThanOrEqual(64);
    expect(buildMcpToolName('demo', 'echo', new Set([name]))).not.toBe(name);
  });

  it('mendaftarkan tool dengan permission external dan nama ber-namespace', () => {
    const registry = new ToolRegistry();
    const server = parseMcpServerConfig({
      id: 'demo',
      name: 'Demo',
      transport: 'stdio',
      command: 'node',
    });
    const tools: McpDiscoveredTool[] = [
      { name: 'echo', description: 'Echo', inputSchema: { type: 'object', properties: {} } },
    ];
    const fakeClient = {
      callTool: vi.fn(),
    } as unknown as McpStdioClient;

    const result = registerMcpTools(registry, { server, client: fakeClient, tools });
    expect(result.registered).toEqual([{ toolName: 'mcp_demo_echo', remoteName: 'echo' }]);
    expect(result.skipped).toEqual([]);

    const definition = registry.get('mcp_demo_echo');
    expect(definition?.permission).toBe('external');
    expect(definition?.description).toContain('[MCP demo');
    expect(definition?.description).toContain('permission ask');
    expect(definition?.description).toContain('tidak tepercaya');
  });

  it('tidak mengekspos tool dari server ber-permission deny', () => {
    const registry = new ToolRegistry();
    const server = parseMcpServerConfig({
      id: 'demo',
      name: 'Demo',
      transport: 'stdio',
      command: 'node',
      permission: 'deny',
    });
    const fakeClient = { callTool: vi.fn() } as unknown as McpStdioClient;

    const result = registerMcpTools(registry, {
      server,
      client: fakeClient,
      tools: [{ name: 'echo', description: 'Echo', inputSchema: { type: 'object' } }],
    });

    expect(result.registered).toEqual([]);
    expect(result.skipped).toHaveLength(1);
    expect(registry.size).toBe(0);
  });

  it('execute meneruskan panggilan ke client dan menolak server deny', async () => {
    const server = parseMcpServerConfig({
      id: 'demo',
      name: 'Demo',
      transport: 'stdio',
      command: 'node',
    });
    const callTool = vi.fn().mockResolvedValue({ output: 'echo:halo', isError: false });
    const client = { callTool } as unknown as McpStdioClient;
    const tool: McpDiscoveredTool = {
      name: 'echo',
      description: 'Echo',
      inputSchema: { type: 'object', properties: {} },
    };
    const definition: ToolDefinition = createMcpToolDefinition(
      server,
      client,
      tool,
      'mcp_demo_echo',
    );
    const controller = new AbortController();
    const outcome = await definition.execute(
      { text: 'halo' },
      { workspace: process.cwd(), signal: controller.signal, budget: DEFAULT_AGENT_BUDGET },
    );

    expect(outcome).toEqual({ output: 'echo:halo', isError: false });
    expect(callTool).toHaveBeenCalledWith(
      'echo',
      { text: 'halo' },
      {
        signal: controller.signal,
        timeoutMs: server.timeoutMs,
      },
    );

    const denyServer = parseMcpServerConfig({
      id: 'demo',
      name: 'Demo',
      transport: 'stdio',
      command: 'node',
      permission: 'deny',
    });
    const denied = createMcpToolDefinition(denyServer, client, tool, 'mcp_demo_echo');
    await expect(
      denied.execute(
        {},
        { workspace: process.cwd(), signal: controller.signal, budget: DEFAULT_AGENT_BUDGET },
      ),
    ).rejects.toMatchObject({ code: 'ERR_MCP_PERMISSION_DENIED' });
  });
});

describe('buildMcpServerEnv', () => {
  it('hanya meneruskan allowlist dan referensi env yang di-resolve', () => {
    const built = buildMcpServerEnv(
      {
        PATH: '/usr/bin',
        HOME: '/home/user',
        SECRET_KEY: 'tidak-boleh-lewat',
        MCP_TOKEN: 'token-rahasia-12345',
        SHORT: 'abc',
      },
      { TOKEN: 'env:MCP_TOKEN', SHORT: 'env:SHORT' },
    );

    expect(built.env.PATH).toBe('/usr/bin');
    expect(built.env.HOME).toBe('/home/user');
    expect(built.env.TOKEN).toBe('token-rahasia-12345');
    expect('SECRET_KEY' in built.env).toBe(false);
    expect(built.secrets).toEqual(['token-rahasia-12345']);
  });

  it('melempar McpError untuk referensi tidak valid atau variabel belum diset', () => {
    const invalid = expectMcpError(
      () => buildMcpServerEnv({ A: '1' }, { TOKEN: 'plaintext' }),
      'ERR_MCP_ENV_INVALID',
    );
    expect(invalid.message).toContain('env:NAMA_VARIABEL');

    expectMcpError(() => buildMcpServerEnv({}, { TOKEN: 'env:NOT_SET' }), 'ERR_MCP_ENV_MISSING');
    expectMcpError(
      () => buildMcpServerEnv({ A: '1\u0000' }, { TOKEN: 'env:A' }),
      'ERR_MCP_ENV_INVALID',
    );
  });
});
