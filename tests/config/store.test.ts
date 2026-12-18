// © 2026 Velanawa · Dibuat oleh Xavier · All Rights Reserved · VLNW-XVR-20261214

import { mkdirSync, mkdtempSync, readFileSync, readdirSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';

import { afterEach, beforeEach, describe, expect, it } from 'vitest';

import { ConfigStore } from '../../src/config/store.js';
import { ProviderError } from '../../src/provider/errors.js';
import { ProviderRegistry } from '../../src/provider/registry.js';
import type { ProviderConfig } from '../../src/provider/types.js';

let root = '';
let store: ConfigStore;

function provider(id = 'mock'): ProviderConfig {
  return {
    id,
    name: 'Mock',
    protocol: 'openai-chat',
    baseUrl: 'https://api.example.com/v1',
    apiKeyRef: 'env:MOCK_API_KEY',
    headers: {},
    timeoutMs: 30_000,
    models: [{ id: 'model-a' }],
    enabled: true,
    allowInsecureHttp: false,
    allowPrivateNetwork: false,
  };
}

beforeEach(() => {
  root = mkdtempSync(join(tmpdir(), 'velanawa-store-'));
  store = new ConfigStore({ configDir: join(root, 'nested', 'config') });
});

afterEach(() => {
  rmSync(root, { recursive: true, force: true });
});

describe('ConfigStore', () => {
  it('mengembalikan konfigurasi default bila file belum ada', async () => {
    const config = await store.load();
    expect(config).toEqual({
      schemaVersion: 1,
      defaultModel: null,
      providers: [],
      routing: { fallback: [], rateLimitCooldownMs: 30_000 },
    });
    expect(await store.exists()).toBe(false);
  });

  it('menyimpan dan memuat ulang konfigurasi (atomik)', async () => {
    await store.save({
      schemaVersion: 1,
      defaultModel: { providerId: 'mock', modelId: 'model-a' },
      providers: [provider()],
      routing: { fallback: [], rateLimitCooldownMs: 30_000 },
    });

    expect(await store.exists()).toBe(true);
    const loaded = await store.load();
    expect(loaded.providers[0]?.id).toBe('mock');
    expect(loaded.defaultModel).toEqual({ providerId: 'mock', modelId: 'model-a' });

    const files = readdirSync(join(root, 'nested', 'config'));
    expect(files).toEqual(['config.json']);
    expect(readFileSync(store.filePath, 'utf8')).not.toContain('MOCK_API_KEY_VALUE');
  });

  it('menolak JSON rusak tanpa mereset file pengguna', async () => {
    await store.save({
      schemaVersion: 1,
      defaultModel: null,
      providers: [],
      routing: { fallback: [], rateLimitCooldownMs: 30_000 },
    });
    writeFileSync(store.filePath, '{rusak', 'utf8');

    await expect(store.load()).rejects.toMatchObject({ code: 'ERR_CONFIG_MALFORMED' });
    expect(readFileSync(store.filePath, 'utf8')).toBe('{rusak');
  });

  it('menolak konfigurasi yang tidak sesuai skema', async () => {
    await store.save({
      schemaVersion: 1,
      defaultModel: null,
      providers: [],
      routing: { fallback: [], rateLimitCooldownMs: 30_000 },
    });
    writeFileSync(
      store.filePath,
      JSON.stringify({ schemaVersion: 1, defaultModel: null, providers: [{ id: 'BAD' }] }),
      'utf8',
    );

    await expect(store.load()).rejects.toMatchObject({ code: 'ERR_PROVIDER_CONFIG_INVALID' });
  });

  it('menolak save dengan data tidak valid', async () => {
    await expect(
      store.save({
        schemaVersion: 1,
        defaultModel: null,
        providers: [provider('BAD ID')],
        routing: { fallback: [], rateLimitCooldownMs: 30_000 },
      }),
    ).rejects.toBeInstanceOf(ProviderError);
    expect(await store.exists()).toBe(false);
  });

  it('memigrasi config lama ke schema terbaru dan menyimpan backup', async () => {
    store = new ConfigStore({ configDir: join(root, 'legacy') });
    mkdirSync(join(root, 'legacy'), { recursive: true });

    const legacy = { providers: [provider()] };
    writeFileSync(store.filePath, JSON.stringify(legacy), 'utf8');

    const config = await store.load({ now: () => new Date(Date.UTC(2026, 0, 1)) });
    expect(config.schemaVersion).toBe(1);
    expect(config.providers).toHaveLength(1);

    // File config sudah dimigrasi dan backup asli tersedia.
    const files = readdirSync(join(root, 'legacy'));
    expect(files).toContain('config.json');
    expect(files.some((file) => file.startsWith('config.json.bak-'))).toBe(true);

    const backup = files.find((file) => file.startsWith('config.json.bak-'));
    expect(JSON.parse(readFileSync(join(root, 'legacy', backup!), 'utf8'))).toEqual(legacy);
  });

  it('migration gagal: config lama tetap utuh', async () => {
    store = new ConfigStore({ configDir: join(root, 'future') });
    mkdirSync(join(root, 'future'), { recursive: true });

    const future = JSON.stringify({ schemaVersion: 99, providers: [] });
    writeFileSync(store.filePath, future, 'utf8');

    await expect(store.load()).rejects.toMatchObject({ code: 'ERR_CONFIG_SCHEMA_NEWER' });
    expect(readFileSync(store.filePath, 'utf8')).toBe(future);
    expect(readdirSync(join(root, 'future'))).toEqual(['config.json']);
  });
});

describe('ProviderRegistry', () => {
  async function loadRegistry(): Promise<ProviderRegistry> {
    return ProviderRegistry.load(store);
  }

  it('menambah provider dan menolak id duplikat', async () => {
    const registry = await loadRegistry();
    await registry.add(provider());

    expect(registry.get('mock').name).toBe('Mock');
    await expect(registry.add(provider())).rejects.toMatchObject({
      code: 'ERR_PROVIDER_DUPLICATE_ID',
    });
  });

  it('gagal dengan not_found untuk id yang tidak ada', async () => {
    const registry = await loadRegistry();
    expect(registry.find('hilang')).toBeUndefined();
    expect(() => registry.get('hilang')).toThrow(ProviderError);

    try {
      registry.get('hilang');
    } catch (error) {
      expect((error as ProviderError).category).toBe('not_found');
    }
  });

  it('menghapus provider dan membersihkan defaultModel', async () => {
    const registry = await loadRegistry();
    await registry.add(provider());
    await registry.setDefaultModel('mock', 'model-a');

    await registry.remove('mock');
    expect(registry.list()).toEqual([]);
    expect(registry.config.defaultModel).toBeNull();
    expect(registry.defaultModel()).toBeUndefined();
  });

  it('addModel idempoten dan setDefaultModel menambah model yang belum ada', async () => {
    const registry = await loadRegistry();
    await registry.add(provider());

    await registry.addModel('mock', { id: 'model-a' });
    await registry.addModel('mock', { id: 'model-b', label: 'Model B' });
    await registry.setDefaultModel('mock', 'model-c');

    const models = registry.get('mock').models.map((model) => model.id);
    expect(models).toEqual(['model-a', 'model-b', 'model-c']);
    expect(registry.defaultModel()).toEqual({
      provider: registry.get('mock'),
      modelId: 'model-c',
    });
    expect(registry.config.defaultModel).toEqual({ providerId: 'mock', modelId: 'model-c' });
  });

  it('menolak setDefaultModel untuk model id kosong', async () => {
    const registry = await loadRegistry();
    await registry.add(provider());

    await expect(registry.setDefaultModel('mock', '  ')).rejects.toMatchObject({
      code: 'ERR_MODEL_ID_EMPTY',
    });
  });

  it('setEnabled menulis perubahan ke disk', async () => {
    const registry = await loadRegistry();
    await registry.add(provider());
    await registry.setEnabled('mock', false);

    const reloaded = await loadRegistry();
    expect(reloaded.get('mock').enabled).toBe(false);
  });
});
