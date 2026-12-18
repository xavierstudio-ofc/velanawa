// © 2026 Velanawa · Dibuat oleh Xavier · All Rights Reserved · VLNW-XVR-20261214

import { afterAll, beforeAll, describe, expect, it } from 'vitest';

import { runAgent } from '../../src/agent/loop.js';
import { ToolRegistry } from '../../src/agent/tools.js';
import type { AgentEvent } from '../../src/agent/types.js';
import { OpenAiChatAdapter } from '../../src/provider/adapters/openai.js';
import { makeContext, makeProvider } from '../provider/fixtures.js';
import { MockServer, SSE_DONE, sendSse, sseData } from '../support/mock-server.js';

let server: MockServer;

beforeAll(async () => {
  server = await MockServer.start();
});

afterAll(async () => {
  await server.close();
});

async function collect(events: AsyncGenerator<AgentEvent>): Promise<AgentEvent[]> {
  const collected: AgentEvent[] = [];
  for await (const event of events) {
    collected.push(event);
  }

  return collected;
}

describe('runAgent + OpenAI adapter', () => {
  it('mengirim tool call, menerima hasil, lalu menyelesaikan turn lewat HTTP nyata', async () => {
    server.requests.length = 0;
    server.handler = (request, response) => {
      const body = JSON.parse(request.body) as {
        messages: { role: string; content?: string; tool_call_id?: string }[];
      };

      if (body.messages.some((message) => message.role === 'tool')) {
        void sendSse(response, [
          sseData({ choices: [{ delta: { content: 'Hasil: ' }, finish_reason: null }] }),
          sseData({ choices: [{ delta: { content: 'velanawa' }, finish_reason: 'stop' }] }),
          SSE_DONE,
        ]);
        return;
      }

      void sendSse(response, [
        sseData({
          choices: [
            {
              delta: {
                tool_calls: [
                  {
                    index: 0,
                    id: 'call_1',
                    function: { name: 'lookup', arguments: '{"query":"velanawa"}' },
                  },
                ],
              },
              finish_reason: null,
            },
          ],
        }),
        sseData({ choices: [{ delta: {}, finish_reason: 'tool_calls' }] }),
        SSE_DONE,
      ]);
    };

    const tools = new ToolRegistry();
    tools.register({
      name: 'lookup',
      description: 'Mencari data.',
      inputSchema: {
        type: 'object',
        properties: { query: { type: 'string' } },
        required: ['query'],
        additionalProperties: false,
      },
      permission: 'read',
      execute: (input) => Promise.resolve({ output: `ditemukan: ${String(input.query)}` }),
    });

    const provider = makeProvider({ baseUrl: server.baseUrl });
    const events = await collect(
      runAgent('cari velanawa', {
        adapter: new OpenAiChatAdapter(),
        adapterContext: makeContext(provider),
        model: 'mock-model',
        tools,
        retryDelay: () => Promise.resolve(),
      }),
    );

    const completed = events.at(-1);
    expect(completed?.type).toBe('completed');
    if (completed?.type === 'completed') {
      expect(completed.stopReason).toBe('completed');
      expect(completed.text).toBe('Hasil: velanawa');
      expect(completed.iterations).toBe(2);
    }

    expect(server.requests).toHaveLength(2);

    const second = JSON.parse(server.requests[1]?.body ?? '{}') as {
      messages: { role: string; content?: string; tool_call_id?: string }[];
    };
    const toolMessage = second.messages.at(-1);
    expect(toolMessage?.role).toBe('tool');
    expect(toolMessage?.tool_call_id).toBe('call_1');
    expect(toolMessage?.content).toContain('ditemukan: velanawa');

    const first = JSON.parse(server.requests[0]?.body ?? '{}') as {
      tools?: { function: { name: string } }[];
    };
    expect(first.tools?.[0]?.function.name).toBe('lookup');

    expect(JSON.stringify(events)).not.toContain(makeContext(provider).apiKey);
  });
});
