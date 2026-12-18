// © 2026 Velanawa · Dibuat oleh Xavier · All Rights Reserved · VLNW-XVR-20261214

import { ProviderError } from '../provider/errors.js';
import { CONFIG_SCHEMA_VERSION } from '../provider/types.js';

/**
 * Migrasi schema `config.json`.
 *
 * Aturan (aturan konfigurasi):
 * - setiap perubahan schema punya migration;
 * - backup dibuat sebelum migration destruktif;
 * - bila migration gagal, data lama tidak dihapus.
 *
 * Config yang lebih baru dari aplikasi ini ditolak (bukan "dibersihkan"),
 * karena field baru bisa hilang bila ditulis ulang oleh versi lama.
 */

export interface ConfigMigrationResult {
  readonly config: unknown;
  readonly fromVersion: number;
  readonly migrated: boolean;
}

type Migration = (config: Readonly<Record<string, unknown>>) => Record<string, unknown>;

/**
 * Migration berdasarkan versi sumber.
 *
 * Versi 0 = config sebelum versioning (tanpa `schemaVersion`): lengkapi field
 * wajib dengan default yang tidak menghapus data pengguna.
 */
const MIGRATIONS: Readonly<Record<number, Migration>> = {
  0: (config) => ({
    ...config,
    schemaVersion: 1,
    defaultModel: config.defaultModel ?? null,
    providers: Array.isArray(config.providers) ? config.providers : [],
  }),
};

/** Versi schema dari data mentah; 0 bila tidak ada/ tidak valid. */
export function detectSchemaVersion(raw: unknown): number {
  if (typeof raw !== 'object' || raw === null || Array.isArray(raw)) {
    return 0;
  }

  const value = (raw as Record<string, unknown>).schemaVersion;
  return typeof value === 'number' && Number.isInteger(value) && value >= 0 ? value : 0;
}

/**
 * Menerapkan migration berurutan sampai versi saat ini.
 *
 * Melempar `ERR_CONFIG_SCHEMA_NEWER` untuk config masa depan dan
 * `ERR_CONFIG_MIGRATION_MISSING` bila tidak ada jalur migration; pemanggil
 * tidak boleh menulis apa pun pada kedua kasus itu.
 */
export function migrateConfig(raw: unknown): ConfigMigrationResult {
  const fromVersion = detectSchemaVersion(raw);
  let version = fromVersion;
  let config: unknown = raw;

  if (version > CONFIG_SCHEMA_VERSION) {
    throw new ProviderError(
      `config.json memakai schemaVersion ${version}, lebih baru dari yang didukung (${CONFIG_SCHEMA_VERSION}). Perbarui Velanawa.`,
      { category: 'invalid_configuration', code: 'ERR_CONFIG_SCHEMA_NEWER' },
    );
  }

  while (version < CONFIG_SCHEMA_VERSION) {
    const migration = MIGRATIONS[version];
    if (
      migration === undefined ||
      typeof config !== 'object' ||
      config === null ||
      Array.isArray(config)
    ) {
      throw new ProviderError(`Tidak ada migration dari schemaVersion ${version}.`, {
        category: 'invalid_configuration',
        code: 'ERR_CONFIG_MIGRATION_MISSING',
      });
    }

    config = migration(config as Readonly<Record<string, unknown>>);
    const next = detectSchemaVersion(config);
    if (next <= version) {
      throw new ProviderError(`Migration schemaVersion ${version} tidak menaikkan versi.`, {
        category: 'invalid_configuration',
        code: 'ERR_CONFIG_MIGRATION_STUCK',
      });
    }

    version = next;
  }

  return { config, fromVersion, migrated: fromVersion !== version };
}
