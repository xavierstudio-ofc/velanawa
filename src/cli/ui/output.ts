// © 2026 Velanawa · Dibuat oleh Xavier · All Rights Reserved · VLNW-XVR-20261214

import type { CliContext } from '../context.js';

/** Menulis satu baris ke stdout. */
export function writeLine(context: CliContext, text = ''): void {
  context.stdout.write(`${text}\n`);
}

/** Menulis satu baris ke stderr (diagnostik, bukan data). */
export function writeErrorLine(context: CliContext, text: string): void {
  context.stderr.write(`${text}\n`);
}

/**
 * Keluaran JSON stabil untuk automasi.
 *
 * Selalu ke stdout dan tanpa warna/ANSI; diagnostik tetap di stderr.
 */
export function printJson(context: CliContext, value: unknown): void {
  context.stdout.write(`${JSON.stringify(value, null, 2)}\n`);
}

/** Menulis potongan data tanpa newline di akhir. */
export function writeRaw(context: CliContext, text: string): void {
  context.stdout.write(text);
}
