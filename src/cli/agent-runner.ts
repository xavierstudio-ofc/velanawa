// © 2026 Velanawa · Dibuat oleh Xavier · All Rights Reserved · VLNW-XVR-20261214

import { ConfigStore } from '../config/store.js';
import { ProviderError } from '../provider/errors.js';
import { adapterFor, prepareContext } from '../provider/client.js';
import { ProviderRegistry } from '../provider/registry.js';
import { orderFallbackCandidates } from '../provider/routing.js';
import type {
  AdapterContext,
  FallbackEntry,
  ProviderAdapter,
  ProviderConfig,
} from '../provider/types.js';
import { VelanawaError } from '../shared/errors.js';
import type { CliContext } from './context.js';

export interface ActiveModel {
  readonly provider: ProviderConfig;
  readonly modelId: string;
  readonly adapter: ProviderAdapter;
  readonly adapterContext: AdapterContext;
  /** Kandidat fallback (sudah terurut, tanpa duplikat model aktif). */
  readonly fallback: readonly FallbackEntry[];
}

/**
 * Memilih provider/model aktif dari konfigurasi pengguna.
 *
 * Default diambil dari `config.json`; selector eksplisit harus berbentuk
 * `<provider>/<model>`. Secret di-resolve saat dipakai dan tidak pernah masuk
 * ke session/log.
 */
export async function resolveActiveModel(
  context: CliContext,
  selector?: string,
): Promise<ActiveModel> {
  const registry = await ProviderRegistry.load(
    new ConfigStore({ configDir: context.paths.configDir }),
  );

  let providerId: string;
  let modelId: string;

  if (selector !== undefined && selector.trim().length > 0) {
    const value = selector.trim();
    const slash = value.indexOf('/');

    if (slash <= 0 || slash === value.length - 1) {
      throw new VelanawaError('Format model harus <provider>/<model>.', {
        code: 'ERR_MODEL_SELECTOR_INVALID',
        details: { selector: value },
      });
    }

    providerId = value.slice(0, slash);
    modelId = value.slice(slash + 1);
  } else {
    const active = registry.defaultModel();
    if (active === undefined) {
      throw new VelanawaError(
        'Belum ada model default. Jalankan "velanawa model use <provider>/<model>".',
        { code: 'ERR_MODEL_NOT_CONFIGURED' },
      );
    }

    providerId = active.provider.id;
    modelId = active.modelId;
  }

  const provider = registry.get(providerId);

  if (!provider.enabled) {
    throw new ProviderError(`Provider ${provider.id} nonaktif.`, {
      category: 'invalid_configuration',
      code: 'ERR_PROVIDER_DISABLED',
    });
  }

  const fallback = orderFallbackCandidates(registry.fallback(), {
    providerId: provider.id,
    modelId,
  });

  return {
    provider,
    modelId,
    adapter: adapterFor(provider),
    adapterContext: prepareContext(provider, context.env),
    fallback,
  };
}
