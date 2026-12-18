// © 2026 Velanawa · Dibuat oleh Xavier · All Rights Reserved · VLNW-XVR-20261214

import { afterAll, beforeAll, beforeEach, describe, expect, it } from 'vitest';

import { AnthropicMessagesAdapter } from '../../src/provider/adapters/anthropic.js';
import { ProviderError } from '../../src/provider/errors.js';
import type { NormalizedRequest } from '../../src/provider/types.js';
import { collectEvents, makeContext, makeProvider, TEST_API_KEY } from './fixtures.js';
import {
  MockServer,
  sendJson,
  sendSse,
  sseEvent,
  type RecordedRequest,
} from '../support/mock-server.js';

const adapter = new AnthropicMessagesAdapter();
let server: MockServer;

function provider(timeoutMs = 5_000) {
  return makeProvider({
    protocol: 'anthropic-messages',
    baseUrl: server.baseUrl,
    timeoutMs,
  });
}

function request(overrides: Partial<NormalizedRequest> = {}): NormalizedRequest {
  return {
    model: 'claude-mock',
    messages: [{ role: 'user', content: 'halo' }],
    stream: true,
    ...overrides,
  };
}

async function run(
  req: NormalizedRequest = request(),
  timeoutMs = 5_000,
  extraContext: Parameters<typeof makeContext>[1] = {},
) {
  return collectEvents(adapter, req, makeContext(provider(timeoutMs), extraContext));
}

async function expectCategory(promise: Promise<unknown>, category: string): Promise<void> {
  try {
    await promise;
    throw new Error(`Seharusnya gagal dengan kategori ${category}`);
  } catch (error) {
    expect(error).toBeInstanceOf(ProviderError);
    expect((error as ProviderError).category).toBe(category);
  }
}

beforeAll(async () => {
  server = await MockServer.start();
});

afterAll(async () => {
  await server.close();
});

beforeEach(() => {
  server.requests.length = 0;
});

describe('Anthropic Messages — request mapping', () => {
  it('mengirim x-api-key, anthropic-version, dan max_tokens', async () => {
    server.handler = (_request, response) => {
      void sendSse(response, [
        sseEvent('message_start', { type: 'message_start', message: { model: 'claude-mock' } }),
        sseEvent('message_delta', { type: 'message_delta', delta: { stop_reason: 'end_turn' } }),
        sseEvent('message_stop', { type: 'message_stop' }),
      ]);
    };

    await run();

    const recorded = server.lastRequest as RecordedRequest;
    expect(recorded.path).toBe('/v1/messages');
    expect(recorded.headers['x-api-key']).toBe(TEST_API_KEY);
    expect(recorded.headers['anthropic-version']).toBe('2023-06-01');
    expect(recorded.headers.authorization).toBeUndefined();

    const body = JSON.parse(recorded.body) as Record<string, unknown>;
    expect(body.model).toBe('claude-mock');
    expect(body.max_tokens).toBe(1024);
    expect(body.stream).toBe(true);
  });

  it('memetakan system, tools, dan hasil tool ke content blocks', async () => {
    server.handler = (_request, response) => {
      void sendSse(response, [
        sseEvent('message_delta', { type: 'message_delta', delta: { stop_reason: 'end_turn' } }),
        sseEvent('message_stop', { type: 'message_stop' }),
      ]);
    };

    await run(
      request({
        system: 'ringkas saja',
        maxTokens: 64,
        tools: [{ name: 'read_file', description: 'baca file', inputSchema: { type: 'object' } }],
        messages: [
          { role: 'user', content: 'baca a.txt' },
          {
            role: 'assistant',
            content: 'baik',
            toolCalls: [{ id: 'tu_1', name: 'read_file', arguments: '{"path":"a.txt"}' }],
          },
          { role: 'tool', content: 'isi', toolCallId: 'tu_1' },
          { role: 'tool', content: 'isi2', toolCallId: 'tu_2' },
        ],
      }),
    );

    const body = JSON.parse((server.lastRequest as RecordedRequest).body) as {
      system: string;
      max_tokens: number;
      tools: { name: string; input_schema: unknown }[];
      messages: { role: string; content: Record<string, unknown>[] }[];
    };

    expect(body.system).toBe('ringkas saja');
    expect(body.max_tokens).toBe(64);
    expect(body.tools[0]?.name).toBe('read_file');
    expect(body.tools[0]?.input_schema).toEqual({ type: 'object' });

    expect(body.messages[0]).toEqual({
      role: 'user',
      content: [{ type: 'text', text: 'baca a.txt' }],
    });
    expect(body.messages[1]?.content).toEqual([
      { type: 'text', text: 'baik' },
      { type: 'tool_use', id: 'tu_1', name: 'read_file', input: { path: 'a.txt' } },
    ]);
    expect(body.messages[2]?.content).toEqual([
      { type: 'tool_result', tool_use_id: 'tu_1', content: 'isi' },
      { type: 'tool_result', tool_use_id: 'tu_2', content: 'isi2' },
    ]);
  });
});

describe('Anthropic Messages — respons', () => {
  it('membaca respons JSON non-stream termasuk tool_use', async () => {
    server.handler = (_request, response) => {
      sendJson(response, 200, {
        model: 'claude-mock',
        content: [
          { type: 'text', text: 'halo!' },
          { type: 'tool_use', id: 'tu_9', name: 'read_file', input: { path: 'x.txt' } },
        ],
        stop_reason: 'tool_use',
        usage: { input_tokens: 10, output_tokens: 4 },
      });
    };

    const events = await run(request({ stream: false }));

    expect(events).toContainEqual({ type: 'text_delta', text: 'halo!' });
    expect(events).toContainEqual({
      type: 'tool_call_end',
      id: 'tu_9',
      name: 'read_file',
      arguments: '{"path":"x.txt"}',
      parsedArguments: { path: 'x.txt' },
    });
    expect(events).toContainEqual({ type: 'usage', inputTokens: 10, outputTokens: 4 });
    expect(events).toContainEqual({ type: 'message_end', stopReason: 'tool_calls' });
  });

  it('menggabungkan delta teks streaming dan usage', async () => {
    server.handler = (_request, response) => {
      void sendSse(response, [
        sseEvent('message_start', {
          type: 'message_start',
          message: { model: 'claude-mock', usage: { input_tokens: 9 } },
        }),
        sseEvent('content_block_start', {
          type: 'content_block_start',
          index: 0,
          content_block: { type: 'text', text: '' },
        }),
        sseEvent('content_block_delta', {
          type: 'content_block_delta',
          index: 0,
          delta: { type: 'text_delta', text: 'ha' },
        }),
        sseEvent('content_block_delta', {
          type: 'content_block_delta',
          index: 0,
          delta: { type: 'text_delta', text: 'lo' },
        }),
        sseEvent('content_block_stop', { type: 'content_block_stop', index: 0 }),
        sseEvent('message_delta', {
          type: 'message_delta',
          delta: { stop_reason: 'end_turn' },
          usage: { output_tokens: 2 },
        }),
        sseEvent('message_stop', { type: 'message_stop' }),
      ]);
    };

    const events = await run();
    const text = events
      .filter((event) => event.type === 'text_delta')
      .map((event) => (event.type === 'text_delta' ? event.text : ''))
      .join('');

    expect(text).toBe('halo');
    expect(events).toContainEqual({ type: 'usage', inputTokens: 9 });
    expect(events).toContainEqual({ type: 'usage', outputTokens: 2 });
    expect(events.at(-1)).toEqual({ type: 'message_end', stopReason: 'stop' });
  });

  it('merakit tool_use dari input_json_delta', async () => {
    server.handler = (_request, response) => {
      void sendSse(response, [
        sseEvent('content_block_start', {
          type: 'content_block_start',
          index: 0,
          content_block: { type: 'tool_use', id: 'tu_2', name: 'write_file' },
        }),
        sseEvent('content_block_delta', {
          type: 'content_block_delta',
          index: 0,
          delta: { type: 'input_json_delta', partial_json: '{"path":"a' },
        }),
        sseEvent('content_block_delta', {
          type: 'content_block_delta',
          index: 0,
          delta: { type: 'input_json_delta', partial_json: '.txt"}' },
        }),
        sseEvent('content_block_stop', { type: 'content_block_stop', index: 0 }),
        sseEvent('message_delta', { type: 'message_delta', delta: { stop_reason: 'tool_use' } }),
        sseEvent('message_stop', { type: 'message_stop' }),
      ]);
    };

    const events = await run();
    expect(events).toContainEqual({ type: 'tool_call_start', id: 'tu_2', name: 'write_file' });
    expect(events).toContainEqual({
      type: 'tool_call_end',
      id: 'tu_2',
      name: 'write_file',
      arguments: '{"path":"a.txt"}',
      parsedArguments: { path: 'a.txt' },
    });
    expect(events).toContainEqual({ type: 'message_end', stopReason: 'tool_calls' });
  });

  it('menandai input_json_delta rusak sebagai malformed_tool_call', async () => {
    server.handler = (_request, response) => {
      void sendSse(response, [
        sseEvent('content_block_start', {
          type: 'content_block_start',
          index: 0,
          content_block: { type: 'tool_use', id: 'tu_3', name: 'write_file' },
        }),
        sseEvent('content_block_delta', {
          type: 'content_block_delta',
          index: 0,
          delta: { type: 'input_json_delta', partial_json: '{oops' },
        }),
        sseEvent('content_block_stop', { type: 'content_block_stop', index: 0 }),
        sseEvent('message_delta', { type: 'message_delta', delta: { stop_reason: 'tool_use' } }),
        sseEvent('message_stop', { type: 'message_stop' }),
      ]);
    };

    const events = await run();
    expect(events.find((event) => event.type === 'tool_call_end')).toMatchObject({
      parsedArguments: null,
    });
    expect(events).toContainEqual(
      expect.objectContaining({ type: 'provider_error', category: 'malformed_tool_call' }),
    );
  });
});

describe('Anthropic Messages — error', () => {
  it('memetakan 401 dan 429 ke kategori yang tepat', async () => {
    server.handler = (_request, response) => {
      sendJson(response, 401, { type: 'error', error: { type: 'authentication_error' } });
    };
    await expectCategory(run(), 'authentication');

    server.handler = (_request, response) => {
      sendJson(response, 429, { type: 'error', error: { type: 'rate_limit_error' } });
    };
    await expectCategory(run(), 'rate_limited');
  });

  it('memetakan event error SSE overloaded_error ke server_error', async () => {
    server.handler = (_request, response) => {
      void sendSse(response, [
        sseEvent('error', { type: 'error', error: { type: 'overloaded_error', message: 'sibuk' } }),
      ]);
    };

    await expectCategory(run(), 'server_error');
  });

  it('meredaksi API key di body error', async () => {
    server.handler = (_request, response) => {
      sendJson(response, 403, { error: { message: `key ${TEST_API_KEY} ditolak` } });
    };

    try {
      await run();
      throw new Error('seharusnya gagal');
    } catch (error) {
      expect((error as ProviderError).message).not.toContain(TEST_API_KEY);
    }
  });

  it('timeout bila endpoint tidak menjawab', async () => {
    server.handler = () => {
      // tidak menjawab
    };

    await expectCategory(run(request(), 1_000), 'timeout');
  });

  it('stream_interrupted bila koneksi diputus', async () => {
    server.handler = (_request, response) => {
      void sendSse(
        response,
        [
          sseEvent('content_block_delta', {
            type: 'content_block_delta',
            index: 0,
            delta: { type: 'text_delta', text: 'ha' },
          }),
        ],
        { truncate: true },
      );
    };

    await expectCategory(run(), 'stream_interrupted');
  });
});

describe('Anthropic Messages — discovery model', () => {
  it('mengembalikan daftar model', async () => {
    server.handler = (_request, response) => {
      sendJson(response, 200, { data: [{ id: 'claude-a', display_name: 'Claude A' }] });
    };

    expect(await adapter.listModels(makeContext(provider()))).toEqual([
      { id: 'claude-a', label: 'Claude A' },
    ]);
  });

  it('mengembalikan undefined bila tidak didukung', async () => {
    server.handler = (_request, response) => {
      sendJson(response, 501, {});
    };

    expect(await adapter.listModels(makeContext(provider()))).toBeUndefined();
  });
});
