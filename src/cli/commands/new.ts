// © 2026 Velanawa · Dibuat oleh Xavier · MIT License · VLNW-XVR-20261214

import { mkdir, readdir, writeFile } from 'node:fs/promises';
import path from 'node:path';

import { sanitizeTerminal } from '../../shared/terminal.js';
import { toError } from '../../shared/errors.js';
import type { CliContext } from '../context.js';
import { writeErrorLine, writeLine } from '../ui/output.js';
import { runInteractive } from './interactive.js';

/**
 * Membuat folder project baru lalu langsung masuk sesi interaktif di dalamnya.
 *
 * Folder wajib: tidak ada mode "buat project di direktori saat ini". Semua file
 * yang dibuat agent tetap relatif terhadap folder ini, sehingga project baru
 * tidak pernah tercampur dengan isi direktori kerja pengguna.
 */
export async function runNewProject(
  context: CliContext,
  folder: string | undefined,
): Promise<number> {
  const name = folder?.trim() ?? '';

  if (name.length === 0) {
    writeErrorLine(
      context,
      `${context.theme.paint('error', 'Nama folder wajib diisi')}: velanawa new <folder>`,
    );
    return 1;
  }

  // `path.isAbsolute` bergantung host: `C:\x` tidak absolut di Linux dan
  // `/x` tidak absolut di Windows. Kedua bentuk ditolak agar aturannya sama.
  const absolute = path.win32.isAbsolute(name) || path.posix.isAbsolute(name);

  if (absolute || name.split(/[\\/]/).includes('..')) {
    writeErrorLine(
      context,
      `${context.theme.paint('error', 'Folder harus relatif di dalam direktori kerja')}: ${sanitizeTerminal(name)}`,
    );
    return 1;
  }

  const target = path.resolve(context.cwd, name);

  try {
    await mkdir(target, { recursive: true, mode: 0o755 });

    const existing = await readdir(target);
    if (existing.length > 0) {
      writeErrorLine(
        context,
        `${context.theme.paint('error', 'Folder sudah berisi file')}: ${sanitizeTerminal(target)}. Pilih folder lain, atau jalankan "velanawa ${sanitizeTerminal(name)}" untuk membukanya.`,
      );
      return 1;
    }

    await writeFile(
      path.join(target, 'AGENTS.md'),
      `# ${path.basename(target)}\n\nInstruksi project untuk Velanawa. Tulis aturan, gaya kode, dan perintah verifikasi di sini.\n`,
      'utf8',
    );
  } catch (error) {
    writeErrorLine(
      context,
      `${context.theme.paint('error', 'Folder gagal disiapkan')}: ${sanitizeTerminal(toError(error).message)}`,
    );
    return 1;
  }

  writeLine(
    context,
    `${context.theme.paint('success', 'Project dibuat')}: ${sanitizeTerminal(target)}`,
  );
  writeLine(
    context,
    context.theme.dim('AGENTS.md disiapkan; semua file baru dibuat di dalam folder ini.'),
  );

  return runInteractive(context, target);
}
