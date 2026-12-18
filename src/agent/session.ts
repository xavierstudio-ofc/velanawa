// © 2026 Velanawa · Dibuat oleh Xavier · All Rights Reserved · VLNW-XVR-20261214

import { randomUUID } from 'node:crypto';

import type { AgentStopReason } from './types.js';

/** Event session yang stabil dan serializable. */
export type SessionEvent =
  | {
      readonly type: 'run_started';
      readonly seq: number;
      readonly at: string;
      readonly instruction: string;
      readonly model: string;
    }
  | {
      readonly type: 'turn_started';
      readonly seq: number;
      readonly at: string;
      readonly iteration: number;
    }
  | {
      readonly type: 'assistant_text';
      readonly seq: number;
      readonly at: string;
      readonly text: string;
    }
  | {
      readonly type: 'tool_call';
      readonly seq: number;
      readonly at: string;
      readonly id: string;
      readonly name: string;
      readonly arguments: string;
    }
  | {
      readonly type: 'tool_result';
      readonly seq: number;
      readonly at: string;
      readonly id: string;
      readonly name: string;
      readonly ok: boolean;
      readonly code?: string | undefined;
      readonly durationMs: number;
      readonly outputBytes: number;
    }
  | {
      readonly type: 'run_finished';
      readonly seq: number;
      readonly at: string;
      readonly stopReason: AgentStopReason;
      readonly iterations: number;
    }
  | {
      readonly type: 'provider_fallback';
      readonly seq: number;
      readonly at: string;
      /** Model yang gagal sementara (provider/model aktif). */
      readonly from: string;
      /** Model tujuan fallback. */
      readonly to: string;
    };

type PayloadOf<T> = T extends { readonly seq: number; readonly at: string }
  ? Omit<T, 'seq' | 'at'>
  : never;

export type SessionEventInput = PayloadOf<SessionEvent>;

export interface SessionRecord {
  readonly id: string;
  readonly createdAt: string;
  readonly events: readonly SessionEvent[];
  /** Metadata konteks; dipertahankan oleh SessionStore. */
  readonly meta?: SessionMeta | undefined;
  /** Jumlah baris JSONL rusak yang dilewati saat memuat (0 bila utuh). */
  readonly corrupted?: number | undefined;
}

export interface SessionLogOptions {
  readonly id?: string;
  readonly now?: () => Date;
  readonly workspace?: string | undefined;
  readonly model?: string | undefined;
  readonly provider?: string | undefined;
}

/** Metadata yang disimpan bersama session; tidak pernah memuat secret. */
export interface SessionMeta {
  readonly workspace: string;
  readonly model: string;
  readonly provider: string;
  /** Ringkasan konteks terbaru; diupdate oleh compaction. */
  readonly summary?: string | undefined;
  readonly summaryAt?: string | undefined;
  /** Jumlah event yang sudah dipadatkan ke dalam `summary` (resume inkremental). */
  readonly compactedThrough?: number | undefined;
}

/**
 * Event log session in-memory.
 *
 * Persistence, list, dan resume ditangani SessionStore; kelas ini menetapkan model
 * event yang stabil (urutan, waktu, dan payload) agar nanti bisa ditulis ke
 * disk tanpa mengubah runtime.
 */
export class SessionLog {
  readonly id: string;
  readonly #now: () => Date;
  #createdAt: string;
  readonly #events: SessionEvent[] = [];
  #meta: SessionMeta;
  /** Nomor urut berikutnya; selalu di atas seq maksimum yang pernah ada. */
  #nextSeq = 1;

  constructor(options: SessionLogOptions = {}) {
    this.id = options.id ?? randomUUID();
    this.#now = options.now ?? (() => new Date());
    this.#createdAt = this.#now().toISOString();
    this.#meta = {
      workspace: options.workspace ?? '',
      model: options.model ?? '',
      provider: options.provider ?? '',
    };
  }

  append(input: SessionEventInput): SessionEvent {
    const event = {
      ...input,
      seq: this.#nextSeq,
      at: this.#now().toISOString(),
    } as SessionEvent;

    this.#nextSeq += 1;
    this.#events.push(event);
    return event;
  }

  events(): readonly SessionEvent[] {
    return [...this.#events];
  }

  get size(): number {
    return this.#events.length;
  }

  toRecord(): SessionRecord {
    return {
      id: this.id,
      createdAt: this.#createdAt,
      events: this.events(),
      meta: this.meta,
    };
  }

  /** Metadata session (workspace, model, provider, summary). */
  get meta(): SessionMeta {
    return { ...this.#meta };
  }

  /**
   * Menyimpan ringkasan konteks terbaru untuk resume/compaction.
   *
   * `compactedThrough` adalah jumlah event yang tercakup ringkasan; dipakai
   * saat resume agar run berikutnya hanya memadatkan event baru.
   */
  setSummary(summary: string, compactedThrough?: number): void {
    this.#meta = {
      ...this.#meta,
      summary,
      summaryAt: this.#now().toISOString(),
      ...(compactedThrough === undefined ? {} : { compactedThrough }),
    };
  }

  /** Memuat ulang session yang sudah ada (resume) dari record tersimpan. */
  static restore(record: SessionRecord): SessionLog {
    const session = new SessionLog({
      id: record.id,
      now: () => new Date(),
      workspace: record.meta?.workspace ?? '',
      model: record.meta?.model ?? '',
      provider: record.meta?.provider ?? '',
    });

    session.#createdAt = record.createdAt;
    session.#events.push(...record.events);

    // File session bisa kehilangan baris di tengah (korup); seq berikutnya
    // dihitung dari seq maksimum agar tidak pernah menduplikasi nomor lama.
    const highestSeq = record.events.reduce(
      (max, event) => (Number.isInteger(event.seq) && event.seq > max ? event.seq : max),
      0,
    );
    session.#nextSeq = highestSeq + 1;

    if (record.meta !== undefined) {
      session.#meta = { ...record.meta };
    }

    return session;
  }

  /** Mencatat provider/model aktif pada metadata session (bukan secret). */
  setActiveModel(provider: string, model: string): void {
    this.#meta = { ...this.#meta, provider, model };
  }

  get summary(): string | undefined {
    return this.#meta.summary;
  }
}
