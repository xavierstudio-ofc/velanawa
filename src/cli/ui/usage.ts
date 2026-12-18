// © 2026 Velanawa · Dibuat oleh Xavier · All Rights Reserved · VLNW-XVR-20261214

import type { CliContext } from '../context.js';
import { writeLine } from './output.js';

/**
 * Tampilan penggunaan token Rilis stabil.
 *
 * Angka hanya ditampilkan bila provider benar-benar mengirim `usage`.
 * Tidak ada estimasi yang diklaim sebagai angka nyata; bila tidak tersedia,
 * ditampilkan "tidak dilaporkan provider" (jujur, bukan dikarang).
 */

export interface UsageSummary {
  readonly inputTokens?: number | undefined;
  readonly outputTokens?: number | undefined;
}

/** Format satu baris "usage" yang jujur tentang sumber angkanya. */
export function formatUsage(usage: UsageSummary | undefined): string {
  if (usage === undefined) {
    return 'usage tidak dilaporkan provider';
  }

  const input = usage.inputTokens === undefined ? '?' : String(usage.inputTokens);
  const output = usage.outputTokens === undefined ? '?' : String(usage.outputTokens);
  return `usage ${input} masuk / ${output} keluar (dari provider)`;
}

/** Cetak ringkasan penggunaan setelah run selesai. */
export function printUsage(context: CliContext, usage: UsageSummary | undefined): void {
  writeLine(context, context.theme.dim(formatUsage(usage)));
}
