// © 2026 Velanawa · Dibuat oleh Xavier · All Rights Reserved · VLNW-XVR-20261214

import type { NormalizedMessage } from '../provider/types.js';
import type { SessionEvent } from './session.js';

/**
 * Ringkasan konteks untuk compaction/resume.
 *
 * Ringkasan selalu ditandai sebagai ringkasan (`bukan pesan asli`) agar model
 * tidak menganggapnya sebagai instruksi pengguna. Isi yang dipertahankan sesuai
 * `spesifikasi runtime`: tujuan, keputusan, file berubah, test,
 * error, dan pekerjaan tersisa.
 */

export const SUMMARY_MARKER = '[RINGKASAN KONTEKS: ringkasan, bukan pesan asli]';

export interface CompactionInput {
  /** Instruksi awal run (tujuan utama). */
  readonly instruction: string;
  readonly events: readonly SessionEvent[];
  /** Ringkasan sebelumnya; digabung agar konteks lama tidak hilang. */
  readonly previousSummary?: string | undefined;
  /** Batas panjang ringkasan dalam karakter. */
  readonly maxChars?: number | undefined;
}

const DEFAULT_MAX_CHARS = 4_000;
const MAX_ITEMS_PER_SECTION = 20;

function clip(text: string, max: number): string {
  const singleLine = text.replace(/\s+/g, ' ').trim();
  return singleLine.length <= max ? singleLine : `${singleLine.slice(0, Math.max(0, max - 3))}...`;
}

function parseArguments(raw: string): Readonly<Record<string, unknown>> | null {
  try {
    const parsed = JSON.parse(raw) as unknown;
    return typeof parsed === 'object' && parsed !== null && !Array.isArray(parsed)
      ? (parsed as Readonly<Record<string, unknown>>)
      : null;
  } catch {
    return null;
  }
}

function touchedPath(name: string, raw: string): string | null {
  if (!['create_file', 'edit_file', 'apply_patch', 'delete_file'].includes(name)) {
    return null;
  }

  const args = parseArguments(raw);
  if (args === null) {
    return null;
  }

  if (typeof args.path === 'string') {
    return args.path;
  }

  if (Array.isArray(args.patches)) {
    const paths = args.patches
      .map((entry) =>
        typeof entry === 'object' && entry !== null
          ? (entry as Readonly<Record<string, unknown>>).path
          : undefined,
      )
      .filter((entry): entry is string => typeof entry === 'string');

    return paths.length > 0 ? [...new Set(paths)].join(', ') : null;
  }

  return null;
}

interface Collected {
  readonly goals: string[];
  readonly decisions: string[];
  readonly changes: string[];
  readonly commands: string[];
  readonly errors: string[];
  unfinished: boolean;
}

function collect(events: readonly SessionEvent[]): Collected {
  const goals: string[] = [];
  const decisions: string[] = [];
  const changes: string[] = [];
  const commands: string[] = [];
  const errors: string[] = [];
  let running = false;

  for (const event of events) {
    switch (event.type) {
      case 'run_started':
        goals.push(event.instruction);
        running = true;
        break;
      case 'assistant_text':
        if (event.text.trim().length > 0) {
          decisions.push(event.text);
        }
        break;
      case 'tool_call': {
        const path = touchedPath(event.name, event.arguments);
        if (path !== null) {
          changes.push(`${event.name}: ${path}`);
        }

        if (event.name === 'run_shell') {
          const args = parseArguments(event.arguments);
          const command = typeof args?.command === 'string' ? args.command : '?';
          const shellArgs = Array.isArray(args?.args)
            ? args.args.filter((entry): entry is string => typeof entry === 'string')
            : [];
          commands.push([command, ...shellArgs].join(' '));
        }
        break;
      }
      case 'tool_result':
        if (!event.ok) {
          errors.push(`${event.name}: ${event.code ?? 'gagal'}`);
        }
        break;
      case 'run_finished':
        running = false;
        break;
      default:
        break;
    }
  }

  return { goals, decisions, changes, commands, errors, unfinished: running };
}

function section(title: string, items: readonly string[], maxItemChars: number): string[] {
  const unique = [...new Set(items.map((entry) => clip(entry, maxItemChars)))];
  if (unique.length === 0) {
    return [];
  }

  const shown = unique.slice(-MAX_ITEMS_PER_SECTION);
  const lines = [`${title}:`, ...shown.map((entry) => `- ${entry}`)];

  if (unique.length > shown.length) {
    lines.push(`- (${unique.length - shown.length} item lebih lama dipotong)`);
  }

  return lines;
}

/**
 * Membuat ringkasan konteks dari event session.
 *
 * Deterministik (tanpa panggilan model) dan dibatasi `maxChars`. Bagian yang
 * tidak muat dipotong dari belakang (informasi lama) dengan penanda jujur.
 */
export function buildCompactionSummary(input: CompactionInput): string {
  const maxChars = input.maxChars ?? DEFAULT_MAX_CHARS;
  const collected = collect(input.events);
  const goal = collected.goals.at(-1) ?? input.instruction;

  const lines: string[] = [SUMMARY_MARKER];

  if (input.previousSummary !== undefined && input.previousSummary.trim().length > 0) {
    lines.push('Ringkasan sebelumnya:', clip(input.previousSummary, Math.floor(maxChars / 4)));
  }

  lines.push(`Tujuan: ${clip(goal, 500)}`);
  lines.push(...section('Keputusan/jawaban penting', collected.decisions, 240));
  lines.push(...section('File berubah', collected.changes, 200));
  lines.push(...section('Command/test dijalankan', collected.commands, 200));
  lines.push(...section('Error tool', collected.errors, 160));
  lines.push(
    collected.unfinished
      ? 'Pekerjaan tersisa: run terakhir belum selesai (dibatalkan/timeout/berhenti).'
      : 'Pekerjaan tersisa: tidak ada run yang belum selesai.',
  );

  const joined = lines.join('\n');
  if (joined.length <= maxChars) {
    return joined;
  }

  const suffix = '\n[... ringkasan dipotong pada batas konteks]';
  return `${joined.slice(0, Math.max(0, maxChars - suffix.length))}${suffix}`;
}

/** `true` bila teks ini adalah ringkasan buatan Velanawa, bukan pesan asli. */
export function isCompactionSummary(text: string): boolean {
  return text.startsWith(SUMMARY_MARKER);
}

/**
 * Memilih event yang belum tercakup ringkasan sebelumnya.
 *
 * Ringkasan baru dibuat dari gabungan ringkasan lama + event baru. Ini
 * memungkinkan resume inkremental: setelah resume, event yang sudah diringkas
 * tidak perlu diringkas ulang dan event baru tetap ikut masuk ringkasan.
 */
export function compactSession(input: {
  readonly previousSummary?: string | undefined;
  readonly compactedThrough?: number | undefined;
  readonly events: readonly SessionEvent[];
  readonly maxChars?: number | undefined;
}): { readonly summary: string; readonly compactedThrough: number } {
  const through = input.compactedThrough ?? 0;
  const additional = input.events.slice(through);

  if (additional.length === 0 && input.previousSummary !== undefined) {
    return { summary: input.previousSummary, compactedThrough: through };
  }

  const lastRun = [...input.events]
    .reverse()
    .find(
      (event): event is Extract<SessionEvent, { type: 'run_started' }> =>
        event.type === 'run_started',
    );

  const summary = buildCompactionSummary({
    instruction: lastRun?.instruction ?? '',
    events: additional,
    previousSummary: input.previousSummary,
    maxChars: input.maxChars,
  });

  return { summary, compactedThrough: input.events.length };
}

/**
 * Perkiraan token dari karakter (pendekatan kasar, bukan penghitungan model).
 *
 * Dipakai hanya untuk memutuskan kapan konteks perlu dipadatkan; bukan angka
 * yang diklaim sebagai penggunaan nyata provider.
 */
export function estimateTokens(text: string): number {
  return Math.ceil(text.length / 4);
}

/**
 * Compaction aktif saat konteks mendekati batas (spesifikasi runtime).
 *
 * Aturan:
 * - pasangan tool call/tool result selalu utuh: tool result tanpa call-nya
 *   dibuang agar riwayat tidak rusak;
 * - ringkasan ditandai `SUMMARY_MARKER` (bukan pesan asli);
 * - policy inti tidak pernah dipadatkan.
 */
export function shouldCompact(contextChars: number, budgetChars: number, threshold = 0.8): boolean {
  return budgetChars > 0 && contextChars >= budgetChars * threshold;
}

/**
 * memadatkan riwayat percakapan aktif: pesan lama diringkas menjadi satu
 * pesan ringkasan, pesan terbaru dipertahankan utuh.
 *
 * `keepRecent` adalah jumlah pesan terakhir yang tidak dipadatkan (harus
 * genap agar pasangan assistant(toolCalls) + tool(result) tidak terputus).
 */
export function compactMessages(input: {
  readonly messages: readonly NormalizedMessage[];
  readonly summary?: string | undefined;
  readonly keepRecent?: number | undefined;
  readonly maxChars?: number | undefined;
}): { readonly messages: readonly NormalizedMessage[]; readonly compacted: boolean } {
  const keep = Math.max(0, input.keepRecent ?? 6);
  const aligned = keep % 2 === 0 ? keep : keep + 1;
  const split = Math.max(0, input.messages.length - aligned);

  if (split === 0) {
    return { messages: input.messages, compacted: false };
  }

  const older = input.messages.slice(0, split);
  const recent = input.messages.slice(split);

  if (older.length === 0) {
    return { messages: input.messages, compacted: false };
  }

  const events = older
    .map((message, index): SessionEvent | null => {
      if (message.role === 'user') {
        return {
          type: 'run_started',
          seq: index + 1,
          at: '',
          instruction: message.content,
          model: '',
        };
      }

      if (message.role === 'assistant') {
        return {
          type: 'assistant_text',
          seq: index + 1,
          at: '',
          text: message.content,
        };
      }

      return null;
    })
    .filter((event): event is SessionEvent => event !== null);

  const summary = buildCompactionSummary({
    instruction: older.find((message) => message.role === 'user')?.content ?? '',
    events,
    ...(input.summary === undefined ? {} : { previousSummary: input.summary }),
    ...(input.maxChars === undefined ? {} : { maxChars: input.maxChars }),
  });

  return {
    messages: [{ role: 'system', content: summary }, ...recent],
    compacted: true,
  };
}
