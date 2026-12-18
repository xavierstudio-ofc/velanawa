// © 2026 Velanawa · Dibuat oleh Xavier · All Rights Reserved · VLNW-XVR-20261214

import { describe, expect, it } from 'vitest';

import { ProviderError } from '../../src/provider/errors.js';
import {
  assertAddressesAllowed,
  isLoopbackHost,
  isMetadataAddress,
  isPrivateAddress,
  joinEndpoint,
  validateBaseUrl,
  validateRedirectUrl,
} from '../../src/provider/url-policy.js';

function expectCode(fn: () => unknown, code: string): void {
  try {
    fn();
  } catch (error) {
    expect(error).toBeInstanceOf(ProviderError);
    expect((error as ProviderError).code).toBe(code);
    return;
  }

  throw new Error(`Seharusnya melempar ${code}`);
}

describe('validateBaseUrl', () => {
  it('menerima HTTPS biasa', () => {
    const url = validateBaseUrl('https://api.example.com/v1/');
    expect(url.toString()).toBe('https://api.example.com/v1');
  });

  it('menolak HTTP non-loopback', () => {
    expectCode(() => validateBaseUrl('http://api.example.com/v1'), 'ERR_PROVIDER_URL_INVALID');
  });

  it('menolak HTTP loopback tanpa opt-in', () => {
    expectCode(() => validateBaseUrl('http://localhost:8080'), 'ERR_PROVIDER_URL_INVALID');
  });

  it('menerima HTTP loopback dengan opt-in', () => {
    const url = validateBaseUrl('http://127.0.0.1:8080/v1', { allowInsecureHttp: true });
    expect(url.origin).toBe('http://127.0.0.1:8080');
  });

  it('menolak HTTP untuk host non-loopback walau opt-in', () => {
    expectCode(
      () => validateBaseUrl('http://example.com/v1', { allowInsecureHttp: true }),
      'ERR_PROVIDER_URL_INVALID',
    );
  });

  it('menolak credential di URL', () => {
    expectCode(
      () => validateBaseUrl('https://user:pass@example.com/v1'),
      'ERR_PROVIDER_URL_INVALID',
    );
  });

  it('menolak query dan fragment', () => {
    expectCode(() => validateBaseUrl('https://example.com/v1?key=abc'), 'ERR_PROVIDER_URL_INVALID');
    expectCode(() => validateBaseUrl('https://example.com/v1#x'), 'ERR_PROVIDER_URL_INVALID');
  });

  it('menolak skema selain http/https', () => {
    expectCode(() => validateBaseUrl('file:///etc/passwd'), 'ERR_PROVIDER_URL_INVALID');
    expectCode(() => validateBaseUrl('ftp://example.com'), 'ERR_PROVIDER_URL_INVALID');
  });

  it('menolak IP private kecuali diizinkan', () => {
    expectCode(
      () => validateBaseUrl('https://10.0.0.5/v1'),
      'ERR_PROVIDER_PRIVATE_NETWORK_BLOCKED',
    );
    expect(validateBaseUrl('https://10.0.0.5/v1', { allowPrivateNetwork: true }).hostname).toBe(
      '10.0.0.5',
    );
  });

  it('menolak alamat metadata cloud bahkan bila private network diizinkan', () => {
    expectCode(
      () => validateBaseUrl('https://169.254.169.254/latest', { allowPrivateNetwork: true }),
      'ERR_PROVIDER_METADATA_BLOCKED',
    );
  });
});

describe('validateRedirectUrl', () => {
  it('menolak redirect ke HTTP non-loopback', () => {
    expectCode(() => validateRedirectUrl('http://example.com/x'), 'ERR_PROVIDER_URL_INVALID');
  });

  it('menolak redirect ke metadata', () => {
    expectCode(
      () => validateRedirectUrl('https://169.254.169.254/x', { allowPrivateNetwork: true }),
      'ERR_PROVIDER_REDIRECT_REJECTED',
    );
  });

  it('menolak redirect ke IP private', () => {
    expectCode(() => validateRedirectUrl('https://10.0.0.5/x'), 'ERR_PROVIDER_REDIRECT_REJECTED');
    expect(validateRedirectUrl('https://10.0.0.5/x', { allowPrivateNetwork: true }).hostname).toBe(
      '10.0.0.5',
    );
  });
});

describe('pemeriksaan alamat', () => {
  it('mengenali loopback', () => {
    expect(isLoopbackHost('localhost')).toBe(true);
    expect(isLoopbackHost('127.0.0.1')).toBe(true);
    expect(isLoopbackHost('::1')).toBe(true);
    expect(isLoopbackHost('example.com')).toBe(false);
  });

  it('mengenali alamat private dan metadata', () => {
    expect(isPrivateAddress('10.1.2.3')).toBe(true);
    expect(isPrivateAddress('192.168.1.1')).toBe(true);
    expect(isPrivateAddress('172.20.0.1')).toBe(true);
    expect(isPrivateAddress('8.8.8.8')).toBe(false);
    expect(isPrivateAddress('fd00::1')).toBe(true);
    expect(isPrivateAddress('fe80::1')).toBe(true);
    expect(isPrivateAddress('::ffff:10.0.0.1')).toBe(true);
    expect(isPrivateAddress('::ffff:a00:1')).toBe(true);
    expect(isPrivateAddress('2001:db8::1')).toBe(true);
    expect(isPrivateAddress('198.18.0.1')).toBe(true);
    expect(isPrivateAddress('224.0.0.1')).toBe(true);
    expect(isMetadataAddress('169.254.169.254')).toBe(true);
    expect(isMetadataAddress('169.254.170.2')).toBe(true);
    expect(isMetadataAddress('100.100.100.200')).toBe(true);
    expect(isMetadataAddress('10.0.0.1')).toBe(false);
  });

  it('menolak hostname yang resolve ke private (SSRF)', () => {
    expect(() => assertAddressesAllowed('evil.test', ['10.0.0.1'])).toThrow(ProviderError);
    expect(() => assertAddressesAllowed('evil.test', ['127.0.0.1'])).toThrow(ProviderError);
    expect(() => assertAddressesAllowed('api.example.com', ['93.184.216.34'])).not.toThrow();
  });

  it('tetap menolak metadata walau private network diizinkan', () => {
    expect(() =>
      assertAddressesAllowed('metadata.test', ['169.254.169.254'], {
        allowPrivateNetwork: true,
      }),
    ).toThrow(ProviderError);
  });

  it('mengizinkan loopback dengan opt-in lokal', () => {
    expect(() =>
      assertAddressesAllowed('localhost', ['127.0.0.1'], { allowInsecureHttp: true }),
    ).not.toThrow();
  });
});

describe('joinEndpoint', () => {
  it('menggabungkan baseUrl dan path tanpa slash ganda', () => {
    expect(joinEndpoint('https://api.example.com/v1/', '/chat/completions').toString()).toBe(
      'https://api.example.com/v1/chat/completions',
    );
  });
});
