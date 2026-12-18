// © 2026 Velanawa · Dibuat oleh Xavier · All Rights Reserved · VLNW-XVR-20261214

import { describe, expect, it } from 'vitest';

import { isVelanawaError, toError, VelanawaError } from '../../src/shared/errors.js';

describe('VelanawaError', () => {
  it('menyimpan kode, pesan, dan detail', () => {
    const error = new VelanawaError('Workspace tidak ditemukan.', {
      code: 'ERR_WORKSPACE_NOT_FOUND',
      details: { workspace: 'C:/work' },
    });

    expect(error).toBeInstanceOf(Error);
    expect(error).toBeInstanceOf(VelanawaError);
    expect(error.name).toBe('VelanawaError');
    expect(error.code).toBe('ERR_WORKSPACE_NOT_FOUND');
    expect(error.message).toBe('Workspace tidak ditemukan.');
    expect(error.details).toEqual({ workspace: 'C:/work' });
  });

  it('mempertahankan penyebab asli', () => {
    const cause = new Error('koneksi ditolak');
    const error = new VelanawaError('Provider tidak dapat dihubungi.', {
      code: 'ERR_PROVIDER_UNREACHABLE',
      cause,
    });

    expect(error.cause).toBe(cause);
    expect(error.details).toBeUndefined();
  });

  it('menolak kode error kosong', () => {
    expect(() => new VelanawaError('gagal', { code: '   ' })).toThrow(TypeError);
  });

  it('dikenali oleh isVelanawaError, error lain tidak', () => {
    expect(isVelanawaError(new VelanawaError('x', { code: 'ERR_X' }))).toBe(true);
    expect(isVelanawaError(new Error('x'))).toBe(false);
    expect(isVelanawaError('x')).toBe(false);
    expect(isVelanawaError(null)).toBe(false);
  });
});

describe('toError', () => {
  it('mengembalikan instance Error apa adanya', () => {
    const original = new Error('asli');
    expect(toError(original)).toBe(original);
  });

  it('membungkus string menjadi Error', () => {
    const converted = toError('gagal total');
    expect(converted).toBeInstanceOf(Error);
    expect(converted.message).toBe('gagal total');
  });

  it('membungkus nilai non-Error dengan pesan aman', () => {
    const converted = toError({ rahasia: 'api-key' });
    expect(converted).toBeInstanceOf(Error);
    expect(converted.message).toBe('Terjadi error yang tidak dikenali.');
    expect(converted.cause).toEqual({ rahasia: 'api-key' });
  });
});
