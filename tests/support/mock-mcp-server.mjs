// © 2026 Velanawa · Dibuat oleh Xavier · All Rights Reserved · VLNW-XVR-20261214

/**
 * Server MCP stdio tiruan untuk pengujian Velanawa (protokol 2025-06-18).
 *
 * Hanya berbicara JSON-RPC 2.0 newline-delimited di stdin/stdout; log frame
 * masuk ditulis ke file `MOCK_MCP_LOG` bila diset. Perilaku khusus diatur
 * lewat environment variable agar satu skrip bisa dipakai banyak skenario.
 */

import { appendFileSync } from 'node:fs';
import { StringDecoder } from 'node:string_decoder';

const env = process.env;
const logFile = env.MOCK_MCP_LOG;

function log(entry) {
  if (logFile === undefined || logFile.length === 0) {
    return;
  }

  try {
    appendFileSync(logFile, `${JSON.stringify({ ts: Date.now(), ...entry })}\n`, 'utf8');
  } catch {
    // Log pengujian best-effort.
  }
}

function send(message) {
  process.stdout.write(`${JSON.stringify(message)}\n`);
}

function sendResult(id, result) {
  send({ jsonrpc: '2.0', id, result });
}

function sendError(id, code, message) {
  send({ jsonrpc: '2.0', id, error: { code, message } });
}

const OBJECT_SCHEMA = (properties, required = [], extra = {}) => ({
  type: 'object',
  properties,
  required,
  additionalProperties: false,
  ...extra,
});

const BASE_TOOLS = [
  {
    name: 'echo',
    title: 'Echo',
    description: 'Mengembalikan teks yang diberikan.',
    inputSchema: OBJECT_SCHEMA(
      {
        text: { type: 'string', minLength: 1, maxLength: 200, description: 'Teks untuk digemakan' },
      },
      ['text'],
    ),
  },
  {
    name: 'add',
    title: 'Tambah',
    description: 'Menjumlahkan dua angka.',
    inputSchema: {
      ...OBJECT_SCHEMA(
        {
          a: { type: 'number', minimum: -1000, maximum: 1000 },
          b: { type: 'number', minimum: -1000, maximum: 1000 },
          label: { type: 'string', pattern: '^[a-z]+$' },
        },
        ['a', 'b'],
      ),
      $schema: 'https://json-schema.org/draft/2020-12/schema',
    },
  },
  {
    name: 'slow',
    title: 'Lambat',
    description: 'Menunggu sebelum menjawab (untuk uji timeout/cancel).',
    inputSchema: OBJECT_SCHEMA({ ms: { type: 'integer', minimum: 1, maximum: 10000 } }),
  },
];

const LATER_TOOLS = [
  {
    name: 'hang',
    description: 'Tidak pernah menjawab.',
    inputSchema: OBJECT_SCHEMA({}),
  },
  {
    name: 'fail',
    description: 'Mengembalikan hasil dengan isError true.',
    inputSchema: OBJECT_SCHEMA({}),
  },
  {
    name: 'rpc_error',
    description: 'Mengembalikan error JSON-RPC.',
    inputSchema: OBJECT_SCHEMA({}),
  },
  {
    name: 'env',
    description: 'Mengembalikan nilai environment MOCK_SECRET.',
    inputSchema: OBJECT_SCHEMA({}),
  },
  {
    name: 'ansi',
    description: 'Mengembalikan teks dengan escape ANSI dan karakter kontrol.',
    inputSchema: OBJECT_SCHEMA({}),
  },
  {
    name: 'structured',
    description: 'Mengembalikan structuredContent tanpa content teks.',
    inputSchema: OBJECT_SCHEMA({}),
  },
  {
    name: 'image',
    description: 'Mengembalikan konten biner dan resource.',
    inputSchema: OBJECT_SCHEMA({}),
  },
  {
    name: 'crash',
    description: 'Membuat proses server berhenti seketika.',
    inputSchema: OBJECT_SCHEMA({}),
  },
];

function badTools() {
  if (env.MOCK_MCP_BAD_TOOL !== '1') {
    return [];
  }

  return [
    {
      name: 'invalid_tool',
      description: 'Schema root bukan object.',
      inputSchema: { type: 'string' },
    },
    {
      name: 'bad name!',
      description: 'Nama tool tidak valid.',
      inputSchema: OBJECT_SCHEMA({}),
    },
  ];
}

const pendingTimers = new Map();
const hanging = new Set();

function handleInitialize(id) {
  if (env.MOCK_MCP_EXIT_ON_INIT === '1') {
    process.exit(3);
  }

  if (env.MOCK_MCP_MALFORMED === '1') {
    process.stdout.write('ini bukan json\n');
    return;
  }

  if (env.MOCK_MCP_IGNORE_INIT === '1') {
    return;
  }

  const capabilities =
    env.MOCK_MCP_NO_TOOLS_CAPABILITY === '1' ? {} : { tools: { listChanged: false } };

  sendResult(id, {
    protocolVersion: env.MOCK_MCP_PROTOCOL ?? '2025-06-18',
    capabilities,
    serverInfo: {
      name: env.MOCK_MCP_NAME ?? 'mock-mcp',
      version: env.MOCK_MCP_VERSION ?? '1.0.0',
      title: 'Mock MCP Server',
    },
    instructions: 'Server MCP tiruan untuk pengujian.',
  });
}

function handleToolsList(id, params) {
  if (env.MOCK_MCP_NO_TOOLS === '1') {
    sendResult(id, { tools: [] });
    return;
  }

  const cursor = params !== null && typeof params === 'object' ? params.cursor : undefined;

  if (env.MOCK_MCP_PAGINATE === '1') {
    if (cursor === undefined) {
      sendResult(id, { tools: BASE_TOOLS, nextCursor: 'page-2' });
      return;
    }

    if (cursor === 'page-2') {
      sendResult(id, { tools: [...LATER_TOOLS, ...badTools()] });
      return;
    }

    sendError(id, -32602, `cursor tidak dikenal: ${String(cursor)}`);
    return;
  }

  sendResult(id, { tools: [...BASE_TOOLS, ...LATER_TOOLS, ...badTools()] });
}

function handleToolsCall(id, params) {
  const name = params !== null && typeof params === 'object' ? params.name : undefined;
  const args = params !== null && typeof params === 'object' ? (params.arguments ?? {}) : {};

  if (name === 'crash') {
    log({ dir: 'event', event: 'crash' });
    process.exit(7);
  }

  switch (name) {
    case 'echo':
      sendResult(id, { content: [{ type: 'text', text: `echo:${String(args.text)}` }] });
      return;

    case 'add': {
      const a = Number(args.a);
      const b = Number(args.b);
      const label = typeof args.label === 'string' && args.label.length > 0 ? `:${args.label}` : '';
      sendResult(id, {
        content: [{ type: 'text', text: `sum=${String(a + b)}${label}` }],
        structuredContent: { sum: a + b },
      });
      return;
    }

    case 'slow': {
      const ms = typeof args.ms === 'number' ? args.ms : 1500;
      const timer = setTimeout(() => {
        pendingTimers.delete(id);
        sendResult(id, { content: [{ type: 'text', text: `slow:${String(ms)}` }] });
      }, ms);
      pendingTimers.set(id, timer);
      return;
    }

    case 'hang':
      hanging.add(id);
      return;

    case 'fail':
      sendResult(id, {
        content: [{ type: 'text', text: 'kegagalan tool dari server' }],
        isError: true,
      });
      return;

    case 'rpc_error':
      sendError(id, -32000, 'rpc boom dari server');
      return;

    case 'env':
      sendResult(id, {
        content: [{ type: 'text', text: `env:${env.MOCK_SECRET ?? '(kosong)'}` }],
      });
      return;

    case 'ansi':
      sendResult(id, {
        content: [{ type: 'text', text: '\u001b[31mmerah\u001b[0m\u0007selesai' }],
      });
      return;

    case 'structured':
      sendResult(id, { content: [], structuredContent: { ok: true, value: 42 } });
      return;

    case 'image':
      sendResult(id, {
        content: [
          { type: 'image', data: 'QUJD', mimeType: 'image/png' },
          { type: 'audio', data: 'QUJD', mimeType: 'audio/wav' },
          { type: 'resource_link', name: 'doc', uri: 'file:///contoh/doc.md' },
          {
            type: 'resource',
            resource: {
              uri: 'file:///contoh/a.txt',
              mimeType: 'text/plain',
              text: 'resource text',
            },
          },
          { type: 'masa_depan', foo: 'bar' },
          { type: 'text', text: 'teks aman' },
        ],
      });
      return;

    default:
      sendError(id, -32602, `Tool tidak dikenal: ${String(name)}`);
  }
}

function handleMessage(message) {
  log({ dir: 'in', message });

  if (message === null || typeof message !== 'object' || message.jsonrpc !== '2.0') {
    return;
  }

  const { id, method, params } = message;

  if (method === 'notifications/initialized') {
    return;
  }

  if (method === 'notifications/cancelled') {
    const requestId = params !== null && typeof params === 'object' ? params.requestId : undefined;
    if (env.MOCK_MCP_HONOR_CANCEL === '1' && pendingTimers.has(requestId)) {
      clearTimeout(pendingTimers.get(requestId));
      pendingTimers.delete(requestId);
    }
    return;
  }

  if (id === undefined) {
    return;
  }

  if (method === 'initialize') {
    handleInitialize(id);
    return;
  }

  if (method === 'tools/list') {
    handleToolsList(id, params);
    return;
  }

  if (method === 'tools/call') {
    handleToolsCall(id, params);
    return;
  }

  if (method === 'ping') {
    sendResult(id, {});
    return;
  }

  sendError(id, -32601, `Method not found: ${String(method)}`);
}

if (env.MOCK_MCP_STDERR === '1') {
  process.stderr.write(`stderr: auth ${env.MOCK_SECRET ?? 'tidak-ada'}\n`);
  log({ dir: 'stderr', text: 'ditulis' });
}

const decoder = new StringDecoder('utf8');
let buffer = '';

process.stdin.on('data', (chunk) => {
  buffer += decoder.write(chunk);

  for (;;) {
    const newline = buffer.indexOf('\n');
    if (newline < 0) {
      break;
    }

    const line = buffer.slice(0, newline).replace(/\r$/, '');
    buffer = buffer.slice(newline + 1);
    if (line.trim().length === 0) {
      continue;
    }

    let parsed;
    try {
      parsed = JSON.parse(line);
    } catch {
      log({ dir: 'invalid', line });
      continue;
    }

    handleMessage(parsed);
  }
});

process.stdin.on('end', () => {
  log({ dir: 'event', event: 'stdin_end' });

  if (env.MOCK_MCP_IGNORE_STDIN_CLOSE === '1') {
    setInterval(() => undefined, 1000);
    return;
  }

  for (const timer of pendingTimers.values()) {
    clearTimeout(timer);
  }
  pendingTimers.clear();
  process.exit(0);
});
