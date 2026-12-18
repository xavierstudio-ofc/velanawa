// © 2026 Velanawa · Dibuat oleh Xavier · All Rights Reserved · VLNW-XVR-20261214

import { randomUUID } from 'node:crypto';
import { mkdir, readdir, readFile, rm, rename, writeFile } from 'node:fs/promises';
import { basename, join } from 'node:path';

import { redact } from '../provider/redact.js';
import { SessionLog, type SessionEvent, type SessionMeta, type SessionRecord } from './session.js';

/**
 * SessionStore: persistence session append-only JSONL.
 *
 * Format `<dataDir>/sessions/<id>.jsonl`, satu objek JSON per baris:
 * - baris pertama `{ type: 'meta', id, createdAt, meta }` (tanpa secret);
 * - baris berikutnya `{ type: 'event', event }`.
 *
 * Keputusan (lihat ADR 0008): JSONL dipilih karena session bersifat
 * append-only, mudah diaudit manusia, dan tidak memerlukan dependency SQLite.
 * Penulisan event memakai append; meta ditulis atomik (temp + rename). Baris
 * rusak di tengah file dilewati dan dihitung, bukan menjatuhkan session.
 * Teks dari model di-redaksi sebelum ditulis agar secret tidak tersimpan.
 */

const SESSION_ID = /^[a-z0-9_-]{1,64}$/i;

const SESSION_EVENT_TYPES: ReadonlySet<string> = new Set([
  'run_started',
  'turn_started',
  'assistant_text',
  'tool_call',
  'tool_result',
  'run_finished',
]);

interface MetaLine {
  readonly type: 'meta';
  readonly id: string;
  readonly createdAt: string;
  readonly meta: SessionMeta;
}

interface EventLine {
  readonly type: 'event';
  readonly event: SessionEvent;
}

type Line = MetaLine | EventLine;

function isRecord(value: unknown): value is Record<string, unknown> {
  return typeof value === 'object' && value !== null && !Array.isArray(value);
}

function isNotFound(error: unknown): boolean {
  return (
    typeof error === 'object' &&
    error !== null &&
    'code' in error &&
    (error as { code?: unknown }).code === 'ENOENT'
  );
}

/**
 * Validasi bentuk minimum event saat memuat.
 *
 * File session adalah data di disk yang bisa diubah manual atau rusak; event
 * yang tidak berbentuk benar dihitung sebagai baris rusak, bukan dipercaya.
 */
function isSessionEvent(value: unknown): value is SessionEvent {
  if (!isRecord(value)) {
    return false;
  }

  return (
    typeof value.type === 'string' &&
    SESSION_EVENT_TYPES.has(value.type) &&
    Number.isInteger(value.seq) &&
    typeof value.at === 'string'
  );
}

function parseLine(raw: string): Line | null {
  const trimmed = raw.trim();
  if (trimmed.length === 0) {
    return null;
  }

  try {
    const value = JSON.parse(trimmed) as unknown;
    if (!isRecord(value)) {
      return null;
    }

    if (value.type === 'meta' && isRecord(value.meta)) {
      const meta = value.meta;
      return {
        type: 'meta',
        id: typeof value.id === 'string' ? value.id : '',
        createdAt: typeof value.createdAt === 'string' ? value.createdAt : '',
        meta: {
          workspace: typeof meta.workspace === 'string' ? meta.workspace : '',
          model: typeof meta.model === 'string' ? meta.model : '',
          provider: typeof meta.provider === 'string' ? meta.provider : '',
          ...(typeof meta.summary === 'string' ? { summary: meta.summary } : {}),
          ...(typeof meta.summaryAt === 'string' ? { summaryAt: meta.summaryAt } : {}),
          ...(Number.isInteger(meta.compactedThrough)
            ? { compactedThrough: meta.compactedThrough as number }
            : {}),
        },
      };
    }

    if (value.type === 'event' && isSessionEvent(value.event)) {
      return { type: 'event', event: value.event };
    }
  } catch {
    return null;
  }

  return null;
}

export interface SessionStoreOptions {
  readonly dataDir: string;
  /** Nama folder tempat session disimpan; default `sessions`. */
  readonly directoryName?: string | undefined;
}

export interface SessionListEntry {
  readonly id: string;
  readonly createdAt: string;
  readonly meta: SessionMeta;
  readonly eventCount: number;
}

/**
 * Redaksi teks model sebelum disimpan.
 *
 * Session menyimpan argumen tool dan jawaban model; keduanya bisa memuat
 * credential yang diketik model. Nilai rahasia dari environment tidak pernah
 * masuk session, dan pola credential umum dihapus di sini.
 */
function redactEvent(event: SessionEvent): SessionEvent {
  switch (event.type) {
    case 'run_started':
      return { ...event, instruction: redact(event.instruction) };
    case 'assistant_text':
      return { ...event, text: redact(event.text) };
    case 'tool_call':
      return { ...event, arguments: redact(event.arguments) };
    default:
      return event;
  }
}

export class SessionStore {
  readonly #directory: string;

  constructor(options: SessionStoreOptions) {
    this.#directory = join(options.dataDir, options.directoryName ?? 'sessions');
  }

  get directory(): string {
    return this.#directory;
  }

  #path(id: string): string {
    if (!SESSION_ID.test(id)) {
      throw new Error('ID session tidak valid.');
    }

    return join(this.#directory, `${id}.jsonl`);
  }

  /** Membuat session kosong (meta awal ditulis atomik). */
  async create(input: {
    readonly workspace: string;
    readonly model: string;
    readonly provider: string;
    readonly id?: string | undefined;
    readonly now?: (() => Date) | undefined;
  }): Promise<SessionLog> {
    const session = new SessionLog({
      ...(input.id === undefined ? {} : { id: input.id }),
      ...(input.now === undefined ? {} : { now: input.now }),
      workspace: input.workspace,
      model: input.model,
      provider: input.provider,
    });

    await this.saveMeta(session);
    return session;
  }

  /** Menambahkan satu event ke file session (append + newline). */
  async append(id: string, event: SessionEvent): Promise<void> {
    await mkdir(this.#directory, { recursive: true });
    const line: EventLine = { type: 'event', event: redactEvent(event) };
    await writeFile(this.#path(id), `${JSON.stringify(line)}\n`, {
      encoding: 'utf8',
      flag: 'a',
    });
  }

  /** Memuat satu session; baris rusak dilewati dan dihitung. */
  async get(id: string): Promise<SessionRecord | null> {
    let raw: string;
    try {
      raw = await readFile(this.#path(id), 'utf8');
    } catch (error) {
      if (isNotFound(error)) {
        return null;
      }

      throw error;
    }

    const events: SessionEvent[] = [];
    let meta: SessionMeta | undefined;
    let createdAt = '';
    let corrupted = 0;

    for (const line of raw.split('\n')) {
      if (line.trim().length === 0) {
        continue;
      }

      const parsed = parseLine(line);
      if (parsed === null) {
        corrupted += 1;
        continue;
      }

      if (parsed.type === 'meta') {
        meta = parsed.meta;
        createdAt = parsed.createdAt;
        continue;
      }

      events.push(parsed.event);
    }

    return { id, createdAt, events, meta, corrupted };
  }

  /** Daftar session (meta + jumlah event). File rusak dilewati. */
  async list(): Promise<SessionListEntry[]> {
    let files: string[];
    try {
      files = await readdir(this.#directory);
    } catch {
      return [];
    }

    const entries: SessionListEntry[] = [];
    for (const file of files) {
      if (!file.endsWith('.jsonl')) {
        continue;
      }

      const id = basename(file, '.jsonl');
      if (!SESSION_ID.test(id)) {
        continue;
      }

      try {
        const record = await this.get(id);
        if (record?.meta === undefined) {
          continue;
        }

        entries.push({
          id: record.id,
          createdAt: record.createdAt,
          meta: record.meta,
          eventCount: record.events.length,
        });
      } catch {
        continue;
      }
    }

    return entries.sort((a, b) => {
      if (a.createdAt !== b.createdAt) {
        return a.createdAt < b.createdAt ? 1 : -1;
      }

      return a.id.localeCompare(b.id);
    });
  }

  /** Menghapus satu file session; `true` bila file hilang/tidak ada lagi. */
  async delete(id: string): Promise<boolean> {
    const file = this.#path(id);
    try {
      await rm(file);
      return true;
    } catch (error) {
      if (isNotFound(error)) {
        return false;
      }

      throw error;
    }
  }

  /** Menghapus semua session; mengembalikan jumlah file yang dihapus. */
  async clear(): Promise<number> {
    let files: string[];
    try {
      files = await readdir(this.#directory);
    } catch {
      return 0;
    }

    let count = 0;
    for (const file of files) {
      if (!file.endsWith('.jsonl')) {
        continue;
      }

      try {
        await rm(join(this.#directory, file));
        count += 1;
      } catch {
        // File terkunci/izin: lewati, jumlah hanya menghitung yang benar-benar terhapus.
      }
    }

    return count;
  }

  /**
   * Menulis ulang file session dari record (meta + semua event) secara atomik.
   *
   * Dipakai saat compaction mengupdate summary. Event yang sudah ada
   * dipertahankan apa adanya.
   */
  async saveMeta(session: SessionLog): Promise<void> {
    const record = session.toRecord();
    const meta: SessionMeta = {
      ...session.meta,
      ...(session.meta.summary === undefined ? {} : { summary: redact(session.meta.summary) }),
    };
    const lines: string[] = [
      JSON.stringify({
        type: 'meta',
        id: record.id,
        createdAt: record.createdAt,
        meta,
      } satisfies MetaLine),
    ];

    for (const event of record.events) {
      lines.push(JSON.stringify({ type: 'event', event: redactEvent(event) } satisfies EventLine));
    }

    await mkdir(this.#directory, { recursive: true });

    const file = this.#path(record.id);
    const temporary = `${file}.tmp-${process.pid}-${randomUUID()}`;
    try {
      await writeFile(temporary, `${lines.join('\n')}\n`, 'utf8');
      await rename(temporary, file);
    } catch (error) {
      await rm(temporary, { force: true }).catch(() => undefined);
      throw error;
    }
  }
}
