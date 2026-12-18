// © 2026 Velanawa · Dibuat oleh Xavier · All Rights Reserved · VLNW-XVR-20261214

import type {
  AdapterContext,
  NormalizedEvent,
  NormalizedRequest,
  ProviderAdapter,
  ProviderConfig,
} from '../../src/provider/types.js';

export const TEST_API_KEY = 'sk-test-SECRET-1234567890';

/** Provider fixture yang diarahkan ke mock server lokal. */
export function makeProvider(overrides: Partial<ProviderConfig>): ProviderConfig {
  return {
    id: 'mock',
    name: 'Mock',
    protocol: 'openai-chat',
    baseUrl: 'http://127.0.0.1:1/v1',
    apiKeyRef: 'env:MOCK_API_KEY',
    headers: {},
    timeoutMs: 5_000,
    models: [{ id: 'mock-model' }],
    enabled: true,
    allowInsecureHttp: true,
    allowPrivateNetwork: true,
    ...overrides,
  };
}

export function makeContext(
  provider: ProviderConfig,
  overrides: Partial<AdapterContext> = {},
): AdapterContext {
  return {
    config: provider,
    apiKey: TEST_API_KEY,
    ...overrides,
  };
}

/** Mengumpulkan seluruh event dari adapter. */
export async function collectEvents(
  adapter: ProviderAdapter,
  request: NormalizedRequest,
  context: AdapterContext,
): Promise<NormalizedEvent[]> {
  const events: NormalizedEvent[] = [];
  for await (const event of adapter.stream(request, context)) {
    events.push(event);
  }

  return events;
}
