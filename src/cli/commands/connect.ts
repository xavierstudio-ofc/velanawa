// © 2026 Velanawa · Dibuat oleh Xavier · All Rights Reserved · VLNW-XVR-20261214

import { adapterFor, prepareContext } from '../../provider/client.js';
import { envSecretRef } from '../../provider/secret.js';
import type { ModelConfig, ProviderConfig } from '../../provider/types.js';
import { VelanawaError } from '../../shared/errors.js';
import type { CliContext } from '../context.js';
import type { Preset } from '../../provider/presets.js';
import { loadRegistry } from './provider.js';

export interface ConnectResult {
  readonly provider: ProviderConfig;
  /** Nama variabel environment yang dipakai (kosong = tanpa auth). */
  readonly envName: string;
  /** `true` bila nilainya sudah ada di environment proses ini. */
  readonly secretReady: boolean;
  /** Model hasil discovery; kosong bila endpoint tidak menyediakan daftar. */
  readonly models: readonly ModelConfig[];
  readonly discoveryFailed: boolean;
  readonly defaultModel: { readonly providerId: string; readonly modelId: string } | null;
}

/**
 * Mendaftarkan endpoint dari preset, menyimpan model hasil discovery, lalu
 * memilih model default bila belum ada.
 *
 * Secret hanya disimpan sebagai referensi nama variabel; tidak pernah dibaca
 * dari argumen CLI agar tidak tersimpan di riwayat shell.
 */
export async function connectPreset(
  context: CliContext,
  preset: Preset,
  options: { readonly envName?: string } = {},
): Promise<ConnectResult> {
  const registry = await loadRegistry(context);
  if (registry.find(preset.id) !== undefined) {
    throw new VelanawaError(
      `Provider "${preset.id}" sudah terdaftar. Hapus dulu: velanawa provider remove ${preset.id}`,
      { code: 'ERR_PROVIDER_DUPLICATE_ID', details: { providerId: preset.id } },
    );
  }

  const envName = options.envName ?? preset.env;
  const provider = await registry.add({
    id: preset.id,
    name: preset.name,
    protocol: preset.protocol,
    baseUrl: preset.baseUrl,
    apiKeyRef: envName === '' ? '' : envSecretRef(envName),
    headers: {},
    timeoutMs: 30_000,
    models: [],
    enabled: true,
    allowInsecureHttp: preset.allowInsecureHttp === true,
    allowPrivateNetwork: preset.allowPrivateNetwork === true,
  });

  let models: readonly ModelConfig[] | undefined;
  try {
    models = await adapterFor(provider).listModels(prepareContext(provider, context.env));
  } catch {
    // Discovery bersifat opsional; provider tetap bisa dipakai dengan model manual.
    models = undefined;
  }

  for (const model of models ?? []) {
    await registry.addModel(provider.id, model);
  }

  if (registry.defaultModel() === undefined) {
    const first = models?.[0] ?? provider.models[0];
    if (first !== undefined) {
      await registry.setDefaultModel(provider.id, first.id);
    }
  }

  return {
    provider,
    envName,
    secretReady: envName === '' || (context.env[envName]?.trim() ?? '') !== '',
    models: models ?? [],
    discoveryFailed: models === undefined,
    defaultModel: registry.config.defaultModel,
  };
}
