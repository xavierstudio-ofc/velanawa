// © 2026 Velanawa · Dibuat oleh Xavier · All Rights Reserved · VLNW-XVR-20261214

import { describe, expect, it } from 'vitest';

import { ProviderError } from '../../src/provider/errors.js';
import { parseAppConfig, parseProviderConfig } from '../../src/provider/schema.js';
import { DEFAULT_CONFIG } from '../../src/provider/types.js';

function validProvider(): Record<string, unknown> {
  return {
    id: 'openai',
    name: 'OpenAI',
    protocol: 'openai-chat',
    baseUrl: 'https://api.openai.com/v1',
    apiKeyRef: 'env:OPENAI_API_KEY',
    headers: {},
    timeoutMs: 30_000,
    models: [{ id: 'gpt-4.1-mini' }],
    enabled: true,
    allowInsecureHttp: false,
    allowPrivateNetwork: false,
  };
}

function expectInvalid(input: unknown): void {
  try {
    parseProviderConfig(input);
    throw new Error('Seharusnya validasi gagal');
  } catch (error) {
    expect(error).toBeInstanceOf(ProviderError);
    expect((error as ProviderError).category).toBe('invalid_configuration');
    expect((error as ProviderError).code).toBe('ERR_PROVIDER_CONFIG_INVALID');
  }
}

describe('schema provider', () => {
  it('menerima provider tanpa autentikasi untuk gateway lokal', () => {
    const provider = parseProviderConfig({ ...validProvider(), apiKeyRef: '' });
    expect(provider.apiKeyRef).toBe('');
  });

  it('menolak referensi secret dengan format tak dikenal', () => {
    expectInvalid({ ...validProvider(), apiKeyRef: 'plain-key' });
  });

  it('menerima provider valid dan mengisi default', () => {
    const provider = parseProviderConfig({
      ...validProvider(),
      headers: undefined,
      models: undefined,
      enabled: undefined,
      allowInsecureHttp: undefined,
      allowPrivateNetwork: undefined,
    });

    expect(provider).toMatchObject({
      id: 'openai',
      protocol: 'openai-chat',
      headers: {},
      models: [],
      enabled: true,
      allowInsecureHttp: false,
      allowPrivateNetwork: false,
    });
  });

  it('menolak id provider yang tidak aman', () => {
    expectInvalid({ ...validProvider(), id: 'OpenAI Provider' });
    expectInvalid({ ...validProvider(), id: '../../etc' });
    expectInvalid({ ...validProvider(), id: '' });
  });

  it('menolak protokol yang belum didukung', () => {
    expectInvalid({ ...validProvider(), protocol: 'gemini' });
  });

  it('menolak field tak dikenal (strict)', () => {
    expectInvalid({ ...validProvider(), admin: true });
  });

  it('menolak baseUrl HTTP non-loopback', () => {
    expectInvalid({ ...validProvider(), baseUrl: 'http://api.openai.com/v1' });
  });

  it('menerima baseUrl HTTP loopback hanya dengan opt-in', () => {
    expect(
      parseProviderConfig({
        ...validProvider(),
        baseUrl: 'http://127.0.0.1:8080/v1',
        allowInsecureHttp: true,
      }).baseUrl,
    ).toBe('http://127.0.0.1:8080/v1');

    expectInvalid({ ...validProvider(), baseUrl: 'http://127.0.0.1:8080/v1' });
  });

  it('menolak alamat metadata walau jaringan private diizinkan', () => {
    expectInvalid({
      ...validProvider(),
      baseUrl: 'https://169.254.169.254/latest',
      allowPrivateNetwork: true,
    });
  });

  it('menolak referensi secret plaintext', () => {
    expectInvalid({ ...validProvider(), apiKeyRef: 'sk-live-123456' });
    expectInvalid({ ...validProvider(), apiKeyRef: 'env:' });
    expectInvalid({ ...validProvider(), apiKeyRef: 'env:1BUKAN' });
  });

  it('menolak header terlarang, nama header invalid, dan CRLF', () => {
    expectInvalid({ ...validProvider(), headers: { authorization: 'Bearer x' } });
    expectInvalid({ ...validProvider(), headers: { 'x-api-key': 'x' } });
    expectInvalid({ ...validProvider(), headers: { 'proxy-authorization': 'x' } });
    expectInvalid({ ...validProvider(), headers: { cookie: 'session=1' } });
    expectInvalid({ ...validProvider(), headers: { 'bad header': 'x' } });
    expectInvalid({ ...validProvider(), headers: { 'x-custom': 'a\r\nb' } });
  });

  it('menolak nama/label yang membawa escape terminal', () => {
    expectInvalid({ ...validProvider(), name: 'evil\u001b[2J' });
    expectInvalid({ ...validProvider(), name: 'evil\nbaris' });
    expectInvalid({
      ...validProvider(),
      models: [{ id: 'ok', label: 'label\u001b]0;x\u0007' }],
    });
    expectInvalid({ ...validProvider(), models: [{ id: 'bad\u001b[0m' }] });
  });

  it('menerima header kustom biasa', () => {
    const provider = parseProviderConfig({
      ...validProvider(),
      headers: { 'x-app': 'velanawa', 'anthropic-beta': 'tools-2024' },
    });

    expect(provider.headers['x-app']).toBe('velanawa');
  });

  it('menolak timeout di luar batas', () => {
    expectInvalid({ ...validProvider(), timeoutMs: 10 });
    expectInvalid({ ...validProvider(), timeoutMs: 900_000 });
  });
});

describe('schema aplikasi', () => {
  it('menerima konfigurasi default', () => {
    expect(parseAppConfig(DEFAULT_CONFIG)).toEqual(DEFAULT_CONFIG);
  });

  it('menolak id provider duplikat', () => {
    expect(() =>
      parseAppConfig({
        schemaVersion: 1,
        defaultModel: null,
        providers: [validProvider(), validProvider()],
      }),
    ).toThrow(ProviderError);
  });

  it('menolak model duplikat dalam satu provider', () => {
    expect(() =>
      parseAppConfig({
        schemaVersion: 1,
        defaultModel: null,
        providers: [
          {
            ...validProvider(),
            models: [{ id: 'sama' }, { id: 'sama' }],
          },
        ],
      }),
    ).toThrow(ProviderError);
  });

  it('menolak defaultModel yang menunjuk provider tidak ada', () => {
    expect(() =>
      parseAppConfig({
        schemaVersion: 1,
        defaultModel: { providerId: 'hilang', modelId: 'x' },
        providers: [validProvider()],
      }),
    ).toThrow(ProviderError);
  });

  it('menolak schemaVersion lain', () => {
    expect(() => parseAppConfig({ schemaVersion: 2, defaultModel: null, providers: [] })).toThrow(
      ProviderError,
    );
  });

  it('mengisi routing default bila tidak ada', () => {
    const config = parseAppConfig({
      schemaVersion: 1,
      defaultModel: null,
      providers: [validProvider()],
    });

    expect(config.routing).toEqual({ fallback: [], rateLimitCooldownMs: 30_000 });
  });

  it('menerima fallback valid dengan prioritas default', () => {
    const config = parseAppConfig({
      schemaVersion: 1,
      defaultModel: null,
      providers: [
        validProvider(),
        { ...validProvider(), id: 'anthropic', models: [{ id: 'claude' }] },
      ],
      routing: {
        fallback: [{ providerId: 'anthropic', modelId: 'claude' }],
        rateLimitCooldownMs: 5_000,
      },
    });

    expect(config.routing.fallback[0]).toEqual({
      providerId: 'anthropic',
      modelId: 'claude',
      priority: 1,
    });
  });

  it('menolak fallback ke provider/model yang tidak ada', () => {
    expect(() =>
      parseAppConfig({
        schemaVersion: 1,
        defaultModel: null,
        providers: [validProvider()],
        routing: {
          fallback: [{ providerId: 'hilang', modelId: 'x' }],
          rateLimitCooldownMs: 30_000,
        },
      }),
    ).toThrow(ProviderError);

    expect(() =>
      parseAppConfig({
        schemaVersion: 1,
        defaultModel: null,
        providers: [validProvider()],
        routing: {
          fallback: [{ providerId: 'openai', modelId: 'tidak-ada' }],
          rateLimitCooldownMs: 30_000,
        },
      }),
    ).toThrow(ProviderError);
  });

  it('menolak fallback ke provider nonaktif dan duplikat', () => {
    expect(() =>
      parseAppConfig({
        schemaVersion: 1,
        defaultModel: null,
        providers: [{ ...validProvider(), enabled: false }],
        routing: {
          fallback: [{ providerId: 'openai', modelId: 'gpt-4.1-mini' }],
          rateLimitCooldownMs: 30_000,
        },
      }),
    ).toThrow(ProviderError);

    expect(() =>
      parseAppConfig({
        schemaVersion: 1,
        defaultModel: null,
        providers: [validProvider()],
        routing: {
          fallback: [
            { providerId: 'openai', modelId: 'gpt-4.1-mini' },
            { providerId: 'openai', modelId: 'gpt-4.1-mini' },
          ],
          rateLimitCooldownMs: 30_000,
        },
      }),
    ).toThrow(ProviderError);
  });

  it('menolak field routing tak dikenal (strict)', () => {
    expect(() =>
      parseAppConfig({
        schemaVersion: 1,
        defaultModel: null,
        providers: [validProvider()],
        routing: { fallback: [], rateLimitCooldownMs: 30_000, taskRouting: {} },
      }),
    ).toThrow(ProviderError);
  });
});
