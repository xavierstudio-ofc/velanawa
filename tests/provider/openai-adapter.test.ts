// © 2026 Velanawa · Dibuat oleh Xavier · All Rights Reserved · VLNW-XVR-20261214

import { afterAll, beforeAll, beforeEach, describe, expect, it } from 'vitest';

import { OpenAiChatAdapter } from '../../src/provider/adapters/openai.js';
import { ProviderError } from '../../src/provider/errors.js';
import type { NormalizedRequest } from '../../src/provider/types.js';
import { collectEvents, makeContext, makeProvider, TEST_API_KEY } from './fixtures.js';
import {
  MockServer,
  sendJson,
  sendSse,
  SSE_DONE,
  sseData,
  type RecordedRequest,
} from '../support/mock-server.js';

const adapter = new OpenAiChatAdapter();
let server: MockServer;

function provider(timeoutMs = 5_000) {
  return makeProvider({ baseUrl: server.baseUrl, timeoutMs });
}

function request(overrides: Partial<NormalizedRequest> = {}): NormalizedRequest {
  return {
    model: 'mock-model',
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
  const viProvider = provider(timeoutMs);
  return collectEvents(adapter, req, makeContext(viProvider, extraContext));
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

describe('OpenAI Chat Completions — request mapping', () => {
  it('mengirim header otorisasi, model, dan stream', async () => {
    server.handler = (_request, response) => {
      void sendSse(response, [
        sseData({ choices: [{ delta: { content: 'ok' }, finish_reason: 'stop' }] }),
        SSE_DONE,
      ]);
    };

    await run();

    const recorded = server.lastRequest as RecordedRequest;
    expect(recorded.path).toBe('/v1/chat/completions');
    expect(recorded.method).toBe('POST');
    expect(recorded.headers.authorization).toBe(`Bearer ${TEST_API_KEY}`);
    const body = JSON.parse(recorded.body) as Record<string, unknown>;
    expect(body.model).toBe('mock-model');
    expect(body.stream).toBe(true);
    expect(body.stream_options).toEqual({ include_usage: true });
  });

  it('memetakan tool, system, dan hasil tool ke format OpenAI', async () => {
    server.handler = (_request, response) => {
      void sendSse(response, [
        sseData({ choices: [{ delta: { content: 'ok' }, finish_reason: 'stop' }] }),
        SSE_DONE,
      ]);
    };

    await run(
      request({
        system: 'jadilah singkat',
        tools: [{ name: 'read_file', description: 'baca file', inputSchema: { type: 'object' } }],
        messages: [
          { role: 'user', content: 'baca a.txt' },
          {
            role: 'assistant',
            content: '',
            toolCalls: [{ id: 'call_1', name: 'read_file', arguments: '{"path":"a.txt"}' }],
          },
          { role: 'tool', content: 'isi file', toolCallId: 'call_1' },
        ],
      }),
    );

    const body = JSON.parse((server.lastRequest as RecordedRequest).body) as {
      messages: Record<string, unknown>[];
      tools: { type: string; function: { name: string } }[];
    };

    expect(body.messages[0]).toEqual({ role: 'system', content: 'jadilah singkat' });
    expect(body.messages[1]).toEqual({ role: 'user', content: 'baca a.txt' });
    expect(body.messages[2]).toMatchObject({ role: 'assistant' });
    expect(body.messages[2]?.tool_calls).toEqual([
      {
        id: 'call_1',
        type: 'function',
        function: { name: 'read_file', arguments: '{"path":"a.txt"}' },
      },
    ]);
    expect(body.messages[3]).toEqual({ role: 'tool', tool_call_id: 'call_1', content: 'isi file' });
    expect(body.tools[0]?.function.name).toBe('read_file');
  });
});

describe('OpenAI Chat Completions — respons', () => {
  it('membaca respons JSON non-stream', async () => {
    server.handler = (_request, response) => {
      sendJson(response, 200, {
        model: 'mock-model',
        choices: [{ message: { content: 'halo!' }, finish_reason: 'stop' }],
        usage: { prompt_tokens: 5, completion_tokens: 2 },
      });
    };

    const events = await run(request({ stream: false }));

    expect(events).toContainEqual({ type: 'text_delta', text: 'halo!' });
    expect(events).toContainEqual({ type: 'usage', inputTokens: 5, outputTokens: 2 });
    expect(events).toContainEqual({ type: 'message_end', stopReason: 'stop' });
  });

  it('menggabungkan delta teks streaming', async () => {
    server.handler = (_request, response) => {
      void sendSse(response, [
        sseData({ choices: [{ delta: { content: 'ha' } }] }),
        sseData({ choices: [{ delta: { content: 'lo' } }] }),
        sseData({ choices: [{ delta: {}, finish_reason: 'stop' }] }),
        SSE_DONE,
      ]);
    };

    const events = await run();
    const text = events
      .filter((event) => event.type === 'text_delta')
      .map((event) => (event.type === 'text_delta' ? event.text : ''))
      .join('');

    expect(text).toBe('halo');
    expect(events.at(-1)).toEqual({ type: 'message_end', stopReason: 'stop' });
  });

  it('merakit tool call dari delta dan mem-parse argumen', async () => {
    server.handler = (_request, response) => {
      void sendSse(response, [
        sseData({
          choices: [
            {
              delta: {
                tool_calls: [
                  {
                    index: 0,
                    id: 'call_9',
                    function: { name: 'write_file', arguments: '{"path":"b' },
                  },
                ],
              },
            },
          ],
        }),
        sseData({
          choices: [{ delta: { tool_calls: [{ index: 0, function: { arguments: '.txt"}' } }] } }],
        }),
        sseData({ choices: [{ delta: {}, finish_reason: 'tool_calls' }] }),
        SSE_DONE,
      ]);
    };

    const events = await run();
    expect(events).toContainEqual({ type: 'tool_call_start', id: 'call_9', name: 'write_file' });
    expect(events).toContainEqual({
      type: 'tool_call_end',
      id: 'call_9',
      name: 'write_file',
      arguments: '{"path":"b.txt"}',
      parsedArguments: { path: 'b.txt' },
    });
    expect(events).toContainEqual({ type: 'message_end', stopReason: 'tool_calls' });
    expect(events.some((event) => event.type === 'provider_error')).toBe(false);
  });

  it('menandai tool call rusak sebagai provider_error dan parsedArguments null', async () => {
    server.handler = (_request, response) => {
      void sendSse(response, [
        sseData({
          choices: [
            {
              delta: {
                tool_calls: [
                  {
                    index: 0,
                    id: 'call_bad',
                    function: { name: 'write_file', arguments: '{not json' },
                  },
                ],
              },
            },
          ],
        }),
        sseData({ choices: [{ delta: {}, finish_reason: 'tool_calls' }] }),
        SSE_DONE,
      ]);
    };

    const events = await run();
    const end = events.find((event) => event.type === 'tool_call_end');
    expect(end).toMatchObject({ parsedArguments: null });
    expect(events).toContainEqual(
      expect.objectContaining({
        type: 'provider_error',
        category: 'malformed_tool_call',
        retryable: false,
      }),
    );
  });

  it('meneruskan usage dari chunk terakhir', async () => {
    server.handler = (_request, response) => {
      void sendSse(response, [
        sseData({ choices: [{ delta: { content: 'ok' }, finish_reason: 'stop' }] }),
        sseData({ choices: [], usage: { prompt_tokens: 7, completion_tokens: 1 } }),
        SSE_DONE,
      ]);
    };

    const events = await run();
    expect(events).toContainEqual({ type: 'usage', inputTokens: 7, outputTokens: 1 });
  });
});

describe('OpenAI Chat Completions — error HTTP', () => {
  const cases: readonly (readonly [number, string])[] = [
    [401, 'authentication'],
    [403, 'forbidden'],
    [404, 'not_found'],
    [413, 'payload_too_large'],
    [429, 'rate_limited'],
    [500, 'server_error'],
    [400, 'bad_request'],
  ];

  for (const [status, category] of cases) {
    it(`memetakan HTTP ${status} ke kategori ${category}`, async () => {
      server.handler = (_request, response) => {
        sendJson(response, status, { error: { message: 'gagal' } });
      };

      await expectCategory(run(), category);
    });
  }

  it('meredaksi API key yang muncul di body error', async () => {
    server.handler = (_request, response) => {
      sendJson(response, 401, { error: `invalid key ${TEST_API_KEY}` });
    };

    try {
      await run();
      throw new Error('seharusnya gagal');
    } catch (error) {
      expect(error).toBeInstanceOf(ProviderError);
      const message = (error as ProviderError).message;
      expect(message).not.toContain(TEST_API_KEY);
      expect(message).toContain('[REDACTED]');
    }
  });
});

describe('OpenAI Chat Completions — ketahanan', () => {
  it('timeout bila endpoint tidak menjawab', async () => {
    server.handler = () => {
      // Sengaja tidak menjawab; timeout adapter harus memutus.
    };

    await expectCategory(run(request(), 1_000), 'timeout');
  });

  it('stream_interrupted bila koneksi diputus di tengah', async () => {
    server.handler = (_request, response) => {
      void sendSse(response, [sseData({ choices: [{ delta: { content: 'ha' } }] })], {
        truncate: true,
      });
    };

    await expectCategory(run(), 'stream_interrupted');
  });

  it('response_too_large bila melewati batas', async () => {
    server.handler = (_request, response) => {
      sendJson(response, 200, { choices: [{ message: { content: 'x'.repeat(5_000) } }] });
    };

    await expectCategory(
      run(request({ stream: false }), 5_000, { maxResponseBytes: 200 }),
      'response_too_large',
    );
  });

  it('menolak redirect ke alamat metadata cloud', async () => {
    server.handler = (_request, response) => {
      response.writeHead(302, { location: 'http://169.254.169.254/latest/meta-data' });
      response.end();
    };

    await expectCategory(run(), 'bad_request');
  });
});

describe('OpenAI Chat Completions — discovery model', () => {
  it('mengembalikan daftar model', async () => {
    server.handler = (_request, response) => {
      sendJson(response, 200, {
        data: [{ id: 'model-a' }, { id: 'model-b', display_name: 'Model B' }],
      });
    };

    const models = await adapter.listModels(makeContext(provider()));
    expect(models).toEqual([{ id: 'model-a' }, { id: 'model-b', label: 'Model B' }]);
  });

  it('mengembalikan undefined bila endpoint tidak mendukung', async () => {
    server.handler = (_request, response) => {
      sendJson(response, 404, { error: 'not found' });
    };

    expect(await adapter.listModels(makeContext(provider()))).toBeUndefined();
  });
});
