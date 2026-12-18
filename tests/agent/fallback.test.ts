// © 2026 Velanawa · Dibuat oleh Xavier · All Rights Reserved · VLNW-XVR-20261214

import { describe, expect, it } from 'vitest';

import { runAgent } from '../../src/agent/loop.js';
import type { AgentEvent } from '../../src/agent/types.js';
import { ProviderError } from '../../src/provider/errors.js';
import type {
  AdapterContext,
  NormalizedEvent,
  ProviderAdapter,
  ProviderConfig,
} from '../../src/provider/types.js';
import { ScriptedAdapter } from '../support/scripted-adapter.js';

function provider(id: string): ProviderConfig {
  return {
    id,
    name: id,
    protocol: 'openai-chat',
    baseUrl: 'https://example.test/v1',
    apiKeyRef: 'env:TEST_KEY',
    headers: {},
    timeoutMs: 30_000,
    models: [{ id: 'model-a' }],
    enabled: true,
    allowInsecureHttp: false,
    allowPrivateNetwork: false,
  };
}

function contextFor(config: ProviderConfig): AdapterContext {
  return { config, apiKey: 'test-key' };
}

function fallbackEntry(
  adapter: ProviderAdapter,
  modelId: string,
): {
  provider: ProviderConfig;
  modelId: string;
  adapter: ProviderAdapter;
  adapterContext: AdapterContext;
} {
  const config = provider(`fallback-${modelId}`);
  return { provider: config, modelId, adapter, adapterContext: contextFor(config) };
}

async function collect(iterator: AsyncGenerator<AgentEvent>): Promise<AgentEvent[]> {
  const events: AgentEvent[] = [];
  for await (const event of iterator) {
    events.push(event);
  }

  return events;
}

const okEvents: NormalizedEvent[] = [
  { type: 'message_start', model: 'model-a' },
  { type: 'text_delta', text: 'jawaban fallback' },
  { type: 'message_end', stopReason: 'stop' },
];

describe('runAgent — fallback', () => {
  it('fallback ke provider berikutnya setelah error sementara', async () => {
    const primary = new ScriptedAdapter([
      { error: new ProviderError('down', { category: 'server_error' }) },
    ]);
    const secondary = new ScriptedAdapter([{ events: okEvents }]);

    const events = await collect(
      runAgent('halo', {
        adapter: primary,
        adapterContext: contextFor(provider('primary')),
        model: 'model-a',
        fallback: [fallbackEntry(secondary, 'model-b')],
        budget: { maxRetries: 0 },
        retryDelay: () => Promise.resolve(),
      }),
    );

    const completed = events.at(-1);
    expect(completed?.type).toBe('completed');
    if (completed?.type === 'completed') {
      expect(completed.stopReason).toBe('completed');
      expect(completed.text).toBe('jawaban fallback');
    }

    // Model yang dikirim ke fallback adalah model kandidat, bukan model aktif.
    expect(secondary.requests[0]?.model).toBe('model-b');
    expect(events.some((event) => event.type === 'notice')).toBe(true);
  });

  it('tidak fallback untuk error autentikasi', async () => {
    const primary = new ScriptedAdapter([
      { error: new ProviderError('bad key', { category: 'authentication' }) },
    ]);
    const secondary = new ScriptedAdapter([{ events: okEvents }]);

    const events = await collect(
      runAgent('halo', {
        adapter: primary,
        adapterContext: contextFor(provider('primary')),
        model: 'model-a',
        fallback: [fallbackEntry(secondary, 'model-b')],
        budget: { maxRetries: 0 },
        retryDelay: () => Promise.resolve(),
      }),
    );

    const completed = events.at(-1);
    expect(completed?.type).toBe('completed');
    if (completed?.type === 'completed') {
      expect(completed.stopReason).toBe('provider_error');
      expect(completed.error?.category).toBe('authentication');
    }

    expect(secondary.calls).toBe(0);
  });

  it('tidak fallback untuk request invalid (bad_request)', async () => {
    const primary = new ScriptedAdapter([
      { error: new ProviderError('invalid', { category: 'bad_request' }) },
    ]);
    const secondary = new ScriptedAdapter([{ events: okEvents }]);

    const events = await collect(
      runAgent('halo', {
        adapter: primary,
        adapterContext: contextFor(provider('primary')),
        model: 'model-a',
        fallback: [fallbackEntry(secondary, 'model-b')],
        budget: { maxRetries: 0 },
        retryDelay: () => Promise.resolve(),
      }),
    );

    expect(events.at(-1)?.type).toBe('completed');
    expect(secondary.calls).toBe(0);
  });

  it('tidak fallback setelah teks sudah diteruskan (mencegah duplikasi)', async () => {
    const primary = new ScriptedAdapter([
      {
        events: [{ type: 'text_delta', text: 'sebagian' }],
        error: new ProviderError('putus', { category: 'stream_interrupted' }),
        errorAfterEvents: true,
      },
    ]);
    const secondary = new ScriptedAdapter([{ events: okEvents }]);

    const events = await collect(
      runAgent('halo', {
        adapter: primary,
        adapterContext: contextFor(provider('primary')),
        model: 'model-a',
        fallback: [fallbackEntry(secondary, 'model-b')],
        budget: { maxRetries: 0 },
        retryDelay: () => Promise.resolve(),
      }),
    );

    expect(secondary.calls).toBe(0);
    expect(events.some((event) => event.type === 'text_delta')).toBe(true);
  });

  it('tanpa fallback tetap melaporkan provider_error', async () => {
    const primary = new ScriptedAdapter([
      { error: new ProviderError('down', { category: 'server_error' }) },
    ]);

    const events = await collect(
      runAgent('halo', {
        adapter: primary,
        adapterContext: contextFor(provider('primary')),
        model: 'model-a',
        budget: { maxRetries: 0 },
        retryDelay: () => Promise.resolve(),
      }),
    );

    const completed = events.at(-1);
    expect(completed?.type).toBe('completed');
    if (completed?.type === 'completed') {
      expect(completed.stopReason).toBe('provider_error');
    }
  });

  it('mencoba retry model aktif dulu sebelum fallback', async () => {
    const primary = new ScriptedAdapter([
      { error: new ProviderError('down', { category: 'server_error' }) },
      { events: okEvents },
    ]);
    const secondary = new ScriptedAdapter([{ events: okEvents }]);

    const events = await collect(
      runAgent('halo', {
        adapter: primary,
        adapterContext: contextFor(provider('primary')),
        model: 'model-a',
        fallback: [fallbackEntry(secondary, 'model-b')],
        budget: { maxRetries: 1 },
        retryDelay: () => Promise.resolve(),
      }),
    );

    expect(primary.calls).toBe(2);
    expect(secondary.calls).toBe(0);
    expect(events.at(-1)?.type).toBe('completed');
  });
});
