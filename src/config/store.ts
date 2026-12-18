// © 2026 Velanawa · Dibuat oleh Xavier · All Rights Reserved · VLNW-XVR-20261214

import { randomUUID } from 'node:crypto';
import { chmod, copyFile, mkdir, readFile, rename, unlink, writeFile } from 'node:fs/promises';
import { join } from 'node:path';

import { ProviderError } from '../provider/errors.js';
import { parseAppConfig, validateAppConfig } from '../provider/schema.js';
import { CONFIG_SCHEMA_VERSION, DEFAULT_CONFIG, type AppConfig } from '../provider/types.js';
import { migrateConfig } from './migrate.js';

export const CONFIG_FILE_NAME = 'config.json';

/** Suffix file backup sebelum migration menulis ulang config. */
export const CONFIG_BACKUP_SUFFIX = '.bak';

/** Membaca dan menulis `config.json` secara atomik. */
export class ConfigStore {
  readonly configDir: string;
  readonly filePath: string;

  constructor(options: { readonly configDir: string }) {
    this.configDir = options.configDir;
    this.filePath = join(options.configDir, CONFIG_FILE_NAME);
  }

  /** `true` bila file konfigurasi sudah ada. */
  async exists(): Promise<boolean> {
    try {
      await readFile(this.filePath, 'utf8');
      return true;
    } catch {
      return false;
    }
  }

  /**
   * Memuat konfigurasi; file yang belum ada menghasilkan konfigurasi default.
   *
   * JSON rusak atau skema tidak valid adalah error eksplisit, bukan diam-diam
   * direset, agar data pengguna tidak hilang.
   */
  async load(options: { readonly now?: (() => Date) | undefined } = {}): Promise<AppConfig> {
    let raw: string;
    try {
      raw = await readFile(this.filePath, 'utf8');
    } catch (error) {
      if (isNotFound(error)) {
        return DEFAULT_CONFIG;
      }

      throw new ProviderError('Konfigurasi tidak dapat dibaca.', {
        category: 'invalid_configuration',
        code: 'ERR_CONFIG_UNREADABLE',
        cause: error,
      });
    }

    let parsed: unknown;
    try {
      parsed = JSON.parse(raw) as unknown;
    } catch (error) {
      throw new ProviderError('config.json bukan JSON valid.', {
        category: 'invalid_configuration',
        code: 'ERR_CONFIG_MALFORMED',
        cause: error,
      });
    }

    const migration = migrateConfig(parsed);
    const config = parseAppConfig(migration.config);

    if (migration.migrated) {
      // Backup dulu; bila penulisan migration gagal, file lama tetap ada dan
      // backup tetap bisa dipulihkan manual.
      const timestamp = (options.now ?? (() => new Date()))().toISOString().replace(/[:.]/g, '-');
      await copyFile(this.filePath, `${this.filePath}${CONFIG_BACKUP_SUFFIX}-${timestamp}`);
      await this.save(config);
    }

    return config;
  }

  /** Versi schema yang diharapkan aplikasi ini. */
  get schemaVersion(): number {
    return CONFIG_SCHEMA_VERSION;
  }

  /** Menulis konfigurasi ke file sementara lalu `rename` (atomik). */
  async save(config: AppConfig): Promise<void> {
    const issues = validateAppConfig(config);
    if (issues.length > 0) {
      throw new ProviderError(`Konfigurasi tidak valid: ${issues.join('; ')}`, {
        category: 'invalid_configuration',
        code: 'ERR_CONFIG_INVALID',
        details: { issues },
      });
    }

    await mkdir(this.configDir, { recursive: true });

    const temporary = `${this.filePath}.tmp-${process.pid}-${randomUUID()}`;
    const contents = `${JSON.stringify(config, null, 2)}\n`;

    try {
      await writeFile(temporary, contents, { encoding: 'utf8', mode: 0o600 });
      await rename(temporary, this.filePath);
      if (process.platform !== 'win32') {
        await chmod(this.filePath, 0o600);
      }
    } catch (error) {
      await unlink(temporary).catch(() => undefined);
      throw new ProviderError('Konfigurasi gagal disimpan.', {
        category: 'invalid_configuration',
        code: 'ERR_CONFIG_WRITE_FAILED',
        cause: error,
      });
    }
  }
}

function isNotFound(error: unknown): boolean {
  return (
    typeof error === 'object' &&
    error !== null &&
    'code' in error &&
    (error as { code?: unknown }).code === 'ENOENT'
  );
}
