// © 2026 Velanawa · Dibuat oleh Xavier · All Rights Reserved · VLNW-XVR-20261214

import type { ConfigStore } from '../config/store.js';
import { ProviderError } from './errors.js';
import { parseProviderConfig } from './schema.js';
import type { AppConfig, FallbackEntry, ModelConfig, ProviderConfig } from './types.js';

/**
 * Registry provider dan model di atas satu file konfigurasi.
 *
 * Setiap mutasi divalidasi lalu ditulis atomik; kegagalan validasi tidak
 * mengubah file yang sudah ada.
 */
export class ProviderRegistry {
  readonly #store: ConfigStore;
  #config: AppConfig;

  private constructor(store: ConfigStore, config: AppConfig) {
    this.#store = store;
    this.#config = config;
  }

  static async load(store: ConfigStore): Promise<ProviderRegistry> {
    return new ProviderRegistry(store, await store.load());
  }

  get config(): AppConfig {
    return this.#config;
  }

  list(): readonly ProviderConfig[] {
    return this.#config.providers;
  }

  find(id: string): ProviderConfig | undefined {
    return this.#config.providers.find((provider) => provider.id === id);
  }

  get(id: string): ProviderConfig {
    const provider = this.find(id);
    if (provider === undefined) {
      throw new ProviderError(`Provider tidak ditemukan: ${id}`, {
        category: 'not_found',
        code: 'ERR_PROVIDER_NOT_FOUND',
        details: { providerId: id },
      });
    }

    return provider;
  }

  async add(input: unknown): Promise<ProviderConfig> {
    const provider = parseProviderConfig(input);

    if (this.find(provider.id) !== undefined) {
      throw new ProviderError(`Provider dengan id "${provider.id}" sudah ada.`, {
        category: 'invalid_configuration',
        code: 'ERR_PROVIDER_DUPLICATE_ID',
      });
    }

    await this.#persist({
      ...this.#config,
      providers: [...this.#config.providers, provider],
    });

    return provider;
  }

  async remove(id: string): Promise<void> {
    const provider = this.get(id);
    const providers = this.#config.providers.filter((entry) => entry.id !== provider.id);
    const defaultModel =
      this.#config.defaultModel?.providerId === id ? null : this.#config.defaultModel;
    // Fallback yang menunjuk provider ini ikut dibersihkan agar config tetap valid.
    const fallback = this.#config.routing.fallback.filter((entry) => entry.providerId !== id);

    await this.#persist({
      ...this.#config,
      providers,
      defaultModel,
      routing: { ...this.#config.routing, fallback },
    });
  }

  async setEnabled(id: string, enabled: boolean): Promise<ProviderConfig> {
    const provider = this.get(id);
    const updated: ProviderConfig = { ...provider, enabled };
    // Menonaktifkan provider yang dipakai fallback harus membuang fallback itu
    // (schema melarang fallback ke provider nonaktif).
    const fallback = enabled
      ? this.#config.routing.fallback
      : this.#config.routing.fallback.filter((entry) => entry.providerId !== id);

    await this.#persist({
      ...this.#config,
      providers: this.#config.providers.map((entry) => (entry.id === id ? updated : entry)),
      routing: { ...this.#config.routing, fallback },
    });

    return updated;
  }

  /** Menambahkan model ke provider; model dengan id sama tidak diduplikasi. */
  async addModel(providerId: string, model: ModelConfig): Promise<ProviderConfig> {
    const provider = this.get(providerId);
    if (provider.models.some((entry) => entry.id === model.id)) {
      return provider;
    }

    const updated = parseProviderConfig({
      ...provider,
      models: [...provider.models, model],
    });

    await this.#persist({
      ...this.#config,
      providers: this.#config.providers.map((entry) => (entry.id === providerId ? updated : entry)),
    });

    return updated;
  }

  async setDefaultModel(providerId: string, modelId: string): Promise<void> {
    this.get(providerId);

    if (modelId.trim().length === 0) {
      throw new ProviderError('model id tidak boleh kosong.', {
        category: 'invalid_configuration',
        code: 'ERR_MODEL_ID_EMPTY',
      });
    }

    await this.addModel(providerId, { id: modelId });
    await this.#persist({
      ...this.#config,
      defaultModel: { providerId, modelId },
    });
  }

  defaultModel(): { readonly provider: ProviderConfig; readonly modelId: string } | undefined {
    const selection = this.#config.defaultModel;
    if (selection === null) {
      return undefined;
    }

    const provider = this.find(selection.providerId);
    if (provider === undefined) {
      return undefined;
    }

    return { provider, modelId: selection.modelId };
  }

  /** Daftar fallback yang tersimpan (sudah terurut sesuai `priority`). */
  fallback(): readonly FallbackEntry[] {
    return [...this.#config.routing.fallback].sort((a, b) => (a.priority ?? 1) - (b.priority ?? 1));
  }

  /** Menimpa seluruh daftar fallback dan memvalidasi terhadap provider terdaftar. */
  async setFallback(entries: readonly FallbackEntry[]): Promise<readonly FallbackEntry[]> {
    for (const entry of entries) {
      const provider = this.find(entry.providerId);
      if (provider === undefined) {
        throw new ProviderError(`Provider fallback tidak ditemukan: ${entry.providerId}`, {
          category: 'not_found',
          code: 'ERR_PROVIDER_NOT_FOUND',
          details: { providerId: entry.providerId },
        });
      }

      if (!provider.models.some((model) => model.id === entry.modelId)) {
        await this.addModel(entry.providerId, { id: entry.modelId });
      }
    }

    const normalized = entries.map((entry, index) => ({
      providerId: entry.providerId,
      modelId: entry.modelId,
      priority: entry.priority ?? index + 1,
    }));

    await this.#persist({
      ...this.#config,
      routing: { ...this.#config.routing, fallback: normalized },
    });
    return normalized;
  }

  /** Mengatur cooldown provider setelah `429`. */
  async setRateLimitCooldownMs(rateLimitCooldownMs: number): Promise<void> {
    if (!Number.isInteger(rateLimitCooldownMs) || rateLimitCooldownMs < 0) {
      throw new ProviderError('Cooldown rate limit harus bilangan bulat >= 0.', {
        category: 'invalid_configuration',
        code: 'ERR_CONFIG_INVALID',
      });
    }

    await this.#persist({
      ...this.#config,
      routing: { ...this.#config.routing, rateLimitCooldownMs },
    });
  }

  async #persist(config: AppConfig): Promise<void> {
    await this.#store.save(config);
    this.#config = config;
  }
}
