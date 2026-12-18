// © 2026 Velanawa · Dibuat oleh Xavier · All Rights Reserved · VLNW-XVR-20261214

import { randomUUID } from 'node:crypto';
import { chmod, mkdir, readFile, rename, unlink, writeFile } from 'node:fs/promises';
import { join } from 'node:path';

import { MCP_CONFIG_FILE_NAME, DEFAULT_MCP_CONFIG, McpError, type McpConfig } from './types.js';
import { parseMcpConfig, validateMcpConfig } from './schema.js';

/**
 * Membaca dan menulis `mcp.json` secara atomik.
 *
 * File yang belum ada berarti belum ada server MCP (bukan error). JSON rusak
 * atau schema tidak valid adalah error eksplisit agar data pengguna tidak
 * direset diam-diam. Tidak ada koneksi jaringan/proses di modul ini.
 */
export class McpConfigStore {
  readonly configDir: string;
  readonly filePath: string;

  constructor(options: { readonly configDir: string }) {
    this.configDir = options.configDir;
    this.filePath = join(options.configDir, MCP_CONFIG_FILE_NAME);
  }

  async exists(): Promise<boolean> {
    try {
      await readFile(this.filePath, 'utf8');
      return true;
    } catch {
      return false;
    }
  }

  async load(): Promise<McpConfig> {
    let raw: string;
    try {
      raw = await readFile(this.filePath, 'utf8');
    } catch (error) {
      if (isNotFound(error)) {
        return DEFAULT_MCP_CONFIG;
      }

      throw new McpError('Konfigurasi MCP tidak dapat dibaca.', 'ERR_MCP_CONFIG_UNREADABLE', {
        cause: error,
      });
    }

    let parsed: unknown;
    try {
      parsed = JSON.parse(raw) as unknown;
    } catch (error) {
      throw new McpError('mcp.json bukan JSON valid.', 'ERR_MCP_CONFIG_MALFORMED', {
        cause: error,
      });
    }

    try {
      return parseMcpConfig(parsed);
    } catch (error) {
      if (error instanceof McpError) {
        throw new McpError(error.message, 'ERR_MCP_CONFIG_MALFORMED', { cause: error });
      }
      throw error;
    }
  }

  /** Menulis `mcp.json` lewat file sementara lalu `rename` (atomik). */
  async save(config: McpConfig): Promise<void> {
    const issues = validateMcpConfig(config);
    if (issues.length > 0) {
      throw new McpError(
        `Konfigurasi MCP tidak valid: ${issues.join('; ')}`,
        'ERR_MCP_CONFIG_INVALID',
      );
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
      throw new McpError('Konfigurasi MCP gagal disimpan.', 'ERR_MCP_CONFIG_WRITE_FAILED', {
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
    (error as { readonly code?: unknown }).code === 'ENOENT'
  );
}
