// © 2026 Velanawa · Dibuat oleh Xavier · All Rights Reserved · VLNW-XVR-20261214

import { describe, expect, it } from 'vitest';

import { ProviderError } from '../../src/provider/errors.js';
import { Redactor, redact, truncate } from '../../src/provider/redact.js';
import { envSecretRef, parseSecretRef, resolveSecret } from '../../src/provider/secret.js';

describe('referensi secret', () => {
  it('menerima format env:NAMA', () => {
    expect(parseSecretRef('env:OPENAI_API_KEY')).toEqual({
      kind: 'env',
      name: 'OPENAI_API_KEY',
    });
  });

  it('menolak format lain', () => {
    expect(() => parseSecretRef('plain-key-value')).toThrow(ProviderError);
    expect(() => parseSecretRef('env:')).toThrow(ProviderError);
    expect(() => parseSecretRef('env:1INVALID')).toThrow(ProviderError);
    expect(() => parseSecretRef('file:/tmp/key')).toThrow(ProviderError);
  });

  it('membuat referensi dari nama variabel valid', () => {
    expect(envSecretRef('MOCK_KEY')).toBe('env:MOCK_KEY');
    expect(() => envSecretRef('bad-name')).toThrow(ProviderError);
  });

  it('mendukung endpoint tanpa auth (referensi kosong)', () => {
    expect(parseSecretRef('')).toEqual({ kind: 'none' });
    expect(parseSecretRef('   ')).toEqual({ kind: 'none' });
    expect(resolveSecret('', {})).toBe('');
  });

  it('mengambil nilai dari environment saat dipakai', () => {
    expect(resolveSecret('env:MOCK_KEY', { MOCK_KEY: '  rahasia  ' })).toBe('rahasia');
  });

  it('gagal dengan kode secret_unavailable bila variabel kosong/tidak ada', () => {
    for (const env of [{}, { MOCK_KEY: '' }, { MOCK_KEY: '   ' }]) {
      try {
        resolveSecret('env:MOCK_KEY', env);
        throw new Error('seharusnya gagal');
      } catch (error) {
        expect(error).toBeInstanceOf(ProviderError);
        expect((error as ProviderError).category).toBe('secret_unavailable');
        expect((error as ProviderError).code).toBe('ERR_PROVIDER_SECRET_MISSING');
      }
    }
  });

  it('menolak secret dengan baris baru (header injection)', () => {
    for (const value of ['kunci\r\nx-injected: yes', 'kunci\nlain']) {
      expect(() => resolveSecret('env:MOCK_KEY', { MOCK_KEY: value })).toThrow(ProviderError);
    }
  });
});

describe('redaksi', () => {
  it('menghapus secret yang diketahui dari teks', () => {
    const secret = 'super-secret-value';
    const output = redact(`key=${secret} dan lagi ${secret}`, [secret]);
    expect(output).not.toContain(secret);
    expect(output).toContain('[REDACTED]');
  });

  it('menghapus pola umum (sk-, Bearer, JSON api_key)', () => {
    expect(redact('token sk-abcdefgh12345678')).toBe('token [REDACTED]');
    expect(redact('Authorization: Bearer abcdefgh123')).toBe('Authorization: [REDACTED]');
    expect(redact('{"api_key":"abcdef123456"}')).toContain('[REDACTED]');
    expect(redact('x-api-key: abcdef123456')).toContain('[REDACTED]');
  });

  it('tidak mengubah teks biasa', () => {
    expect(redact('halo dunia')).toBe('halo dunia');
  });

  it('Redactor melacak secret yang diketahui', () => {
    const redactor = new Redactor().addSecret('rahasia-1234');
    expect(redactor.containsSecret('isi rahasia-1234 di sini')).toBe(true);
    expect(redactor.redact('isi rahasia-1234 di sini')).not.toContain('rahasia-1234');
  });

  it('truncate memotong teks panjang', () => {
    const long = 'x'.repeat(500);
    expect(truncate(long, 10)).toContain('…');
    expect(truncate('pendek', 10)).toBe('pendek');
  });
});
