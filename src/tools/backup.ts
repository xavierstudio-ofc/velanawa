// © 2026 Velanawa · Dibuat oleh Xavier · All Rights Reserved · VLNW-XVR-20261214

import { randomUUID } from 'node:crypto';
import { constants } from 'node:fs';
import { chmod, copyFile, lstat, mkdir } from 'node:fs/promises';
import path from 'node:path';

/**
 * Backup sebelum file diubah/dihapus.
 *
 * Backup disimpan di `<workspace>/.velanawa/backups/<run>/<path>` dan
 * dikembalikan sebagai path relatif agar pengguna bisa memulihkan manual.
 * Tool filesystem menolak symlink pada `.velanawa`, sehingga backup tidak bisa
 * ditembakkan keluar workspace lewat link.
 */

export class BackupError extends Error {
  readonly code: string;

  constructor(message: string, code: string) {
    super(message);
    this.name = 'BackupError';
    this.code = code;
  }
}

function errnoCode(error: unknown): string | undefined {
  if (typeof error === 'object' && error !== null && 'code' in error) {
    const code = (error as { readonly code?: unknown }).code;
    return typeof code === 'string' ? code : undefined;
  }

  return undefined;
}

function toStringPosix(value: string): string {
  return value.split(path.sep).join('/');
}

export class BackupStore {
  readonly #workspaceRoot: string;
  #runDirectory: string | undefined;

  constructor(workspaceRoot: string) {
    this.#workspaceRoot = workspaceRoot;
  }

  /**
   * Menyalin `sourceAbsolute` ke backup dan mengembalikan path relatif backup.
   *
   * Gagal keras bila direktori backup tidak aman (misalnya `.velanawa` berupa
   * symlink); pemanggil harus membatalkan operasi tulis. Bila file backup untuk
   * `relative` sudah ada pada run yang sama (file diedit dua kali), suffix unik
   * ditambahkan alih-alih gagal.
   */
  async save(sourceAbsolute: string, relative: string): Promise<string> {
    const runDirectory = await this.#ensureRunDirectory();
    let destination = path.join(runDirectory, ...relative.split('/'));

    await mkdir(path.dirname(destination), { recursive: true, mode: 0o700 });

    try {
      await copyFile(sourceAbsolute, destination, constants.COPYFILE_EXCL);
    } catch (error) {
      if (errnoCode(error) !== 'EEXIST') {
        throw new BackupError(
          `Backup gagal ditulis (${errnoCode(error) ?? 'unknown'}).`,
          'ERR_BACKUP_WRITE',
        );
      }

      // File diedit lebih dari sekali pada run yang sama: simpan versi kedua
      // dengan suffix unik, jangan gagalkan edit.
      const segments = relative.split('/');
      const basename = segments.pop() ?? 'file';
      segments.push(`${basename}.${randomUUID().slice(0, 8)}.bak`);
      destination = path.join(runDirectory, ...segments);
      await mkdir(path.dirname(destination), { recursive: true, mode: 0o700 });

      try {
        await copyFile(sourceAbsolute, destination, constants.COPYFILE_EXCL);
      } catch (retryError) {
        throw new BackupError(
          `Backup gagal ditulis (${errnoCode(retryError) ?? 'unknown'}).`,
          'ERR_BACKUP_WRITE',
        );
      }
    }

    if (process.platform !== 'win32') {
      await chmod(destination, 0o600);
    }

    return toStringPosix(path.relative(this.#workspaceRoot, destination));
  }

  async #ensureRunDirectory(): Promise<string> {
    if (this.#runDirectory !== undefined) {
      return this.#runDirectory;
    }

    const base = path.join(this.#workspaceRoot, '.velanawa');
    await ensureSafeDirectory(base);

    const backups = path.join(base, 'backups');
    await ensureSafeDirectory(backups);

    const now = new Date();
    const stamp = [
      now.getUTCFullYear(),
      String(now.getUTCMonth() + 1).padStart(2, '0'),
      String(now.getUTCDate()).padStart(2, '0'),
      '-',
      String(now.getUTCHours()).padStart(2, '0'),
      String(now.getUTCMinutes()).padStart(2, '0'),
      String(now.getUTCSeconds()).padStart(2, '0'),
    ].join('');

    const runDirectory = path.join(backups, `${stamp}-${randomUUID().slice(0, 8)}`);
    await mkdir(runDirectory, { recursive: false, mode: 0o700 });

    this.#runDirectory = runDirectory;
    return runDirectory;
  }
}

async function ensureSafeDirectory(directory: string): Promise<void> {
  try {
    const info = await lstat(directory);

    if (info.isSymbolicLink()) {
      throw new BackupError(
        'Direktori backup adalah symlink; operasi dibatalkan.',
        'ERR_BACKUP_SYMLINK',
      );
    }

    if (!info.isDirectory()) {
      throw new BackupError(
        'Direktori backup bukan direktori; operasi dibatalkan.',
        'ERR_BACKUP_NOT_DIRECTORY',
      );
    }
  } catch (error) {
    if (error instanceof BackupError) {
      throw error;
    }

    if (errnoCode(error) !== 'ENOENT') {
      throw new BackupError('Direktori backup tidak dapat diperiksa.', 'ERR_BACKUP_UNSAFE');
    }

    await mkdir(directory, { mode: 0o700 });
  }
}
