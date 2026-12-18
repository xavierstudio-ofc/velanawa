// © 2026 Velanawa · Dibuat oleh Xavier · All Rights Reserved · VLNW-XVR-20261214

import { describe, expect, it } from 'vitest';

import { detectSchemaVersion, migrateConfig } from '../../src/config/migrate.js';

describe('migrateConfig', () => {
  it('mendeteksi versi 0 untuk config tanpa schemaVersion', () => {
    expect(detectSchemaVersion({ providers: [] })).toBe(0);
    expect(detectSchemaVersion(null)).toBe(0);
    expect(detectSchemaVersion({ schemaVersion: '1' })).toBe(0);
  });

  it('melengkapi field wajib pada config lama tanpa menghapus data', () => {
    const legacy = {
      providers: [{ id: 'mock' }],
      catatanPengguna: 'jangan hilang',
    };

    const result = migrateConfig(legacy);
    expect(result.fromVersion).toBe(0);
    expect(result.migrated).toBe(true);
    expect(result.config).toMatchObject({
      schemaVersion: 1,
      defaultModel: null,
      providers: [{ id: 'mock' }],
      catatanPengguna: 'jangan hilang',
    });
  });

  it('tidak mengubah config yang sudah versi terbaru', () => {
    const current = { schemaVersion: 1, defaultModel: null, providers: [] };
    const result = migrateConfig(current);

    expect(result.migrated).toBe(false);
    expect(result.config).toBe(current);
  });

  it('menolak config dari versi masa depan', () => {
    expect(() => migrateConfig({ schemaVersion: 99 })).toThrow(/lebih baru/);
  });
});
