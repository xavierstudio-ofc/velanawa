// © 2026 Velanawa · Dibuat oleh Xavier · MIT License · VLNW-XVR-20261214

import { sanitizeTerminal } from '../../shared/terminal.js';
import type { CliContext } from '../context.js';
import { writeErrorLine } from './output.js';

/**
 * Prompt approval untuk aksi berisiko (delete, shell, git-write, dsb.).
 *
 * Hanya menampilkan detail penting yang bisa dipertanggungjawabkan: nama tool,
 * permission class, alasan policy, dan ringkasan input. Teks input adalah data
 * tidak tepercaya dari model; semua ditampilkan lewat `sanitizeTerminal`.
 *
 * Tanpa TTY (stdin bukan terminal) approval otomatis ditolak (fail closed):
 * command berisiko tidak pernah berjalan tanpa persetujuan manusia.
 *
 * Pembacaan jawaban disuntik oleh pemanggil (`readLine`) agar CLI interaktif
 * memakai readline yang sama dengan prompt utama: baris jawaban approval tidak
 * bocor menjadi perintah berikutnya.
 */

function summarizeInput(input: Readonly<Record<string, unknown>>, maxLength: number): string {
  const sorted = Object.entries(input).sort(([a], [b]) => a.localeCompare(b));
  const fields = sorted.map(([key, value]) => {
    const rendered = typeof value === 'string' ? value : JSON.stringify(value);
    return `${key}: ${rendered.length > maxLength ? `${rendered.slice(0, maxLength)}...` : rendered}`;
  });

  return fields.join(' · ');
}

/**
 * Menafsirkan jawaban approval. Hanya `yes/y/ya` yang berarti setuju; jawaban
 * kosong, tak dikenal, atau `cancel` selalu ditolak (default aman).
 */
export function parseDecision(raw: string, cancelValue = 'cancel'): 'yes' | 'no' | 'cancel' {
  const line = raw.trim().toLowerCase();

  if (line === 'y' || line === 'yes' || line === 'ya') {
    return 'yes';
  }

  if (line === 'n' || line === 'no' || line === 'tidak') {
    return 'no';
  }

  if (line === cancelValue) {
    return 'cancel';
  }

  return 'no';
}

/**
 * Membaca satu baris dari stream sampai newline.
 *
 * Mengembalikan `null` saat stream berakhir tanpa data tersisa. Dipakai sebagai
 * default non-readline (mis. test atau UI lain).
 */
export function readLineFrom(input: NodeJS.ReadableStream): Promise<string | null> {
  return new Promise<string | null>((resolve) => {
    let buffer = '';

    const onData = (chunk: Buffer | string): void => {
      buffer += chunk.toString('utf8');
      const newline = buffer.indexOf('\n');

      if (newline < 0) {
        return;
      }

      cleanup();
      resolve(buffer.slice(0, newline).replace(/\r$/, ''));
    };

    const onEnd = (): void => {
      cleanup();
      resolve(buffer.length > 0 ? buffer : null);
    };

    const cleanup = (): void => {
      input.removeListener('data', onData);
      input.removeListener('end', onEnd);
    };

    input.on('data', onData);
    input.on('end', onEnd);
  });
}

/**
 * Path yang harus diketik ulang untuk menyetujui penghapusan file.
 *
 * `null` berarti aksi bukan penghapusan file dan cukup memakai jawaban yes/no.
 * Hanya tool `delete_file` yang diperlakukan khusus; penghapusan lain (misal
 * `rm` lewat shell) tetap memakai alur approval biasa.
 */
function confirmPath(request: {
  readonly toolName: string;
  readonly input: Readonly<Record<string, unknown>>;
}): string | null {
  if (request.toolName !== 'delete_file') {
    return null;
  }

  const path = request.input['path'];
  return typeof path === 'string' && path.trim().length > 0 ? path.trim() : null;
}

export interface ApprovalPromptOptions {
  /** Sumber satu baris jawaban; default membaca `process.stdin`. */
  readonly readLine?: (() => Promise<string | null>) | undefined;
}

/**
 * Menampilkan detail permintaan approval dan meminta keputusan ke stderr.
 *
 * Mengembalikan `true` untuk disetujui, `false` untuk ditolak/dibatalkan.
 * Saat stdin bukan TTY, langsung mengembalikan `false` tanpa menampilkan prompt.
 * `readLine` dapat diinjeksi pengujian atau diganti readline CLI.
 */
export function buildApprovalPrompt(
  context: CliContext,
  options: ApprovalPromptOptions = {},
): (request: {
  readonly toolName: string;
  readonly permission: string;
  readonly description: string;
  readonly input: Readonly<Record<string, unknown>>;
  readonly reason?: string | undefined;
}) => Promise<boolean> {
  const readLine = options.readLine ?? (() => readLineFrom(process.stdin));

  return async (request) => {
    if (!request || typeof request.toolName !== 'string') {
      return false;
    }

    // Fail closed: tanpa TTY tidak ada approval.
    if (!context.stdinIsTTY) {
      writeErrorLine(
        context,
        context.theme.paint(
          'warning',
          `Persetujuan dibutuhkan untuk ${request.toolName} (${request.permission}), tetapi stdin bukan TTY; tool tidak dijalankan.`,
        ),
      );
      return false;
    }

    writeErrorLine(context, context.theme.bold(`Persetujuan diperlukan: ${request.toolName}`));
    writeErrorLine(context, `  permission: ${request.permission}`);
    if (request.reason !== undefined && request.reason.length > 0) {
      writeErrorLine(context, `  alasan     : ${sanitizeTerminal(request.reason)}`);
    }
    writeErrorLine(
      context,
      `  detail     : ${sanitizeTerminal(summarizeInput(request.input ?? {}, 120))}`,
    );

    // Penghapusan file tidak cukup dengan "yes": pengguna harus mengetik ulang
    // path persisnya. Salah ketik berarti batal, bukan setuju.
    const deletion = confirmPath(request);
    if (deletion !== null) {
      writeErrorLine(
        context,
        context.theme.paint('warning', `  Hapus permanen: ${sanitizeTerminal(deletion)}`),
      );
      writeErrorLine(
        context,
        context.theme.dim('  ketik path persis itu untuk melanjutkan, atau Enter untuk batal'),
      );

      const typed = await readLine();
      return typed !== null && typed.trim() === deletion;
    }

    writeErrorLine(
      context,
      context.theme.dim('  ketik  yes/y  untuk setuju · no/n  untuk tolak · cancel untuk batal'),
    );

    const answer = await readLine();
    return answer !== null && parseDecision(answer) === 'yes';
  };
}
