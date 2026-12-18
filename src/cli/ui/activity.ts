// © 2026 Velanawa · Dibuat oleh Xavier · MIT License · VLNW-XVR-20261214

import { sanitizeTerminal } from '../../shared/terminal.js';

/**
 * Indikator kerja untuk sesi interaktif.
 *
 * Animasi hanya mengisi jeda sebelum token pertama sebuah turn, jadi tidak
 * pernah bercampur dengan output model. Non-TTY tidak menulis apa pun, dan
 * `stop()` selalu membersihkan baris sehingga prompt tetap rapi walau run
 * berakhir karena error.
 */

/** Bingkai animasi braille; urutannya tetap agar mudah diuji. */
export const ACTIVITY_FRAMES = ['⠋', '⠙', '⠹', '⠸', '⠼', '⠴', '⠦', '⠧', '⠇', '⠏'] as const;

/** Ikon tetap per peran, dipakai pada baris dispatch. */
export const AGENT_ICONS: Readonly<Record<string, string>> = Object.freeze({
  build: '⚒',
  plan: '◇',
  lead: '✦',
  explorer: '⌕',
  reviewer: '✓',
  editor: '✎',
});

export function iconFor(role: string): string {
  return AGENT_ICONS[role] ?? '•';
}

/** Baris dispatch antar-agent, misalnya `✦ lead → ⌕ explorer · cari konteks`. */
export function dispatchLine(from: string, to: string, objective: string): string {
  const short = objective.length <= 60 ? objective : `${objective.slice(0, 57)}...`;
  return `${iconFor(from)} ${from} → ${iconFor(to)} ${to} · ${short}`;
}

/**
 * Dispatch dari argumen JSON `subagent_run`.
 *
 * Argumen bisa saja belum/tidak valid; dalam hal itu tetap ditampilkan sebagai
 * delegasi tanpa detail, bukan melempar error ke UI.
 */
export function describeDispatch(from: string, argumentsJson: string): string {
  try {
    const parsed: unknown = JSON.parse(argumentsJson);
    if (typeof parsed !== 'object' || parsed === null) {
      return dispatchLine(from, 'subagent', '');
    }

    const record = parsed as { readonly profile?: unknown; readonly objective?: unknown };
    const profile = typeof record.profile === 'string' ? record.profile : 'subagent';
    const objective = typeof record.objective === 'string' ? record.objective : '';
    return dispatchLine(from, profile, objective);
  } catch {
    return dispatchLine(from, 'subagent', '');
  }
}

/**
 * Profil dan objective dari argumen `subagent_run`.
 *
 * Dipakai papan tugas: hanya profil yang dikenal yang boleh mengklaim tugas,
 * supaya nama agent di sidebar tetap konsisten.
 */
export function parseDispatch(
  argumentsJson: string,
): { readonly profile: string; readonly objective: string } | null {
  try {
    const parsed: unknown = JSON.parse(argumentsJson);
    if (typeof parsed !== 'object' || parsed === null) {
      return null;
    }

    const record = parsed as { readonly profile?: unknown; readonly objective?: unknown };
    if (typeof record.profile !== 'string') {
      return null;
    }

    return {
      profile: record.profile,
      objective: typeof record.objective === 'string' ? record.objective : '',
    };
  } catch {
    return null;
  }
}

export interface WorkingIndicatorOptions {
  /** Tulis ke stderr supaya stdout tetap bersih untuk data/pipa. */
  readonly write: (text: string) => void;
  readonly enabled: boolean;
  readonly intervalMs?: number | undefined;
}

/**
 * Satu baris animasi berputar.
 *
 * `start` aman dipanggil berulang; timer lama dibersihkan lebih dulu.
 */
export class WorkingIndicator {
  readonly #write: (text: string) => void;
  readonly #enabled: boolean;
  readonly #intervalMs: number;
  #timer: NodeJS.Timeout | undefined;
  #frame = 0;
  #label = '';

  constructor(options: WorkingIndicatorOptions) {
    this.#write = options.write;
    this.#enabled = options.enabled;
    this.#intervalMs = options.intervalMs ?? 120;
  }

  get active(): boolean {
    return this.#timer !== undefined;
  }

  start(role: string, label: string): void {
    if (!this.#enabled) {
      return;
    }

    this.#label = `${iconFor(role)} ${role} · ${label}`;
    this.stop();
    this.render();
    this.#timer = setInterval(() => {
      this.#frame = (this.#frame + 1) % ACTIVITY_FRAMES.length;
      this.render();
    }, this.#intervalMs);
    this.#timer.unref?.();
  }

  /** Berhenti dan bersihkan baris; idempoten. */
  stop(): void {
    if (this.#timer !== undefined) {
      clearInterval(this.#timer);
      this.#timer = undefined;
    }

    if (this.#enabled) {
      this.#write('\r\u001b[K');
    }
  }

  private render(): void {
    const frame = ACTIVITY_FRAMES[this.#frame] ?? ACTIVITY_FRAMES[0];
    this.#write(`\r${frame} ${this.#label}\u001b[K`);
  }
}

export interface StreamMirrorOptions {
  readonly write: (text: string) => void;
  readonly enabled: boolean;
  /** Dipanggil sebelum potongan pertama; dipakai untuk membersihkan spinner. */
  readonly beforeWrite?: (() => void) | undefined;
  /** Prefiks tiap baris; default `│ `. */
  readonly prefix?: string | undefined;
}

/**
 * Menampilkan output command yang sedang berjalan (paritas terminal).
 *
 * Baris dipotong per newline supaya prefiks tidak tertanam di tengah output dan
 * supaya baris terakhir yang belum selesai bisa disimpan sampai potongan
 * berikutnya. Non-TTY tidak menulis apa pun: output tetap hanya ada di hasil
 * tool, jadi pipa tidak tercampur output mentah command.
 */
export class StreamMirror {
  readonly #write: (text: string) => void;
  readonly #enabled: boolean;
  readonly #beforeWrite: (() => void) | undefined;
  readonly #prefix: string;
  #carry = '';

  constructor(options: StreamMirrorOptions) {
    this.#write = options.write;
    this.#enabled = options.enabled;
    this.#beforeWrite = options.beforeWrite;
    this.#prefix = options.prefix ?? '│ ';
  }

  /** `true` bila output benar-benar ditampilkan (TTY). */
  get enabled(): boolean {
    return this.#enabled;
  }

  push(text: string): void {
    if (!this.#enabled || text.length === 0) {
      return;
    }

    this.#beforeWrite?.();
    const parts = `${this.#carry}${text}`.split('\n');
    // Potongan terakhir belum tentu satu baris utuh.
    this.#carry = parts.pop() ?? '';

    for (const line of parts) {
      this.#write(`${this.#prefix}${sanitizeTerminal(line)}\n`);
    }
  }

  /** Menutup baris yang masih menggantung; dipanggil saat command selesai. */
  flush(): void {
    if (!this.#enabled || this.#carry.length === 0) {
      this.#carry = '';
      return;
    }

    this.#beforeWrite?.();
    this.#write(`${this.#prefix}${sanitizeTerminal(this.#carry)}\n`);
    this.#carry = '';
  }
}
