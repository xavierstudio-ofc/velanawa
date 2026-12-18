// © 2026 Velanawa · Dibuat oleh Xavier · All Rights Reserved · VLNW-XVR-20261214

import { createAdapter } from './adapters/index.js';
import { resolveSecret } from './secret.js';
import type { AdapterContext, ProviderAdapter, ProviderConfig } from './types.js';

/**
 * Menyiapkan konteks adapter: secret di-resolve dari referensi pada saat
 * dipakai, lalu tidak pernah ditulis ke disk atau log.
 */
export function prepareContext(
  provider: ProviderConfig,
  env: Readonly<Record<string, string | undefined>>,
  overrides: Partial<AdapterContext> = {},
): AdapterContext {
  return {
    config: provider,
    apiKey: resolveSecret(provider.apiKeyRef, env),
    ...overrides,
  };
}

/** Adapter untuk provider tertentu. */
export function adapterFor(provider: ProviderConfig): ProviderAdapter {
  return createAdapter(provider.protocol);
}
