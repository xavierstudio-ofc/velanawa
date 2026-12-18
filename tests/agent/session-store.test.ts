// © 2026 Velanawa · Dibuat oleh Xavier · All Rights Reserved · VLNW-XVR-20261214

import { mkdtempSync, readFileSync, readdirSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';

import { afterEach, beforeEach, describe, expect, it } from 'vitest';

import { SessionStore } from '../../src/agent/session-store.js';
import { SessionLog } from '../../src/agent/session.js';

let root = '';
let store: SessionStore;

const fixedNow = (): Date => new Date(Date.UTC(2026, 0, 1, 0, 0, 0));

beforeEach(() => {
  root = mkdtempSync(join(tmpdir(), 'velanawa-session-'));
  store = new SessionStore({ dataDir: root });
});

afterEach(() => {
  rmSync(root, { recursive: true, force: true });
});

async function seededSession(id = 'ses-uji'): Promise<SessionLog> {
  const session = await store.create({
    id,
    workspace: 'C:/proyek',
    model: 'mock-model',
    provider: 'mock',
    now: fixedNow,
  });

  for (const event of [
    session.append({ type: 'run_started', instruction: 'perbaiki bug', model: 'mock-model' }),
    session.append({ type: 'assistant_text', text: 'sedang menganalisis' }),
  ]) {
    await store.append(session.id, event);
  }

  return session;
}

describe('SessionStore', () => {
  it('menyimpan meta dan event lalu memuat ulang (round-trip)', async () => {
    const session = await seededSession();
    const record = await store.get(session.id);

    expect(record?.id).toBe('ses-uji');
    expect(record?.meta).toMatchObject({
      workspace: 'C:/proyek',
      model: 'mock-model',
      provider: 'mock',
    });
    expect(record?.events.map((event) => event.type)).toEqual(['run_started', 'assistant_text']);
    expect(record?.corrupted).toBe(0);
  });

  it('memulihkan dari file rusak: baris valid tetap terbaca, baris rusak dihitung', async () => {
    const session = await seededSession();
    const file = join(root, 'sessions', `${session.id}.jsonl`);
    const original = readFileSync(file, 'utf8');

    // Potong baris terakhir di tengah (simulasi crash) + tambah JSON rusak.
    writeFileSync(file, `${original}{"type":"event","event":{"type":"tool_ca`, 'utf8');

    const record = await store.get(session.id);
    expect(record?.events).toHaveLength(2);
    expect(record?.corrupted).toBe(1);
  });

  it('mengabaikan event dengan bentuk tidak valid (bukan dipercaya)', async () => {
    const session = await seededSession();
    await store.append(
      session.id,
      session.append({
        type: 'tool_result',
        id: 'x',
        name: 'run_shell',
        ok: true,
        durationMs: 1,
        outputBytes: 2,
      }),
    );

    // Baris meta tidak boleh menyamar jadi event, dan tipe asing ditolak.
    const file = join(root, 'sessions', `${session.id}.jsonl`);
    writeFileSync(
      file,
      `${readFileSync(file, 'utf8')}{"type":"event","event":{"type":"bukan-event","seq":9,"at":"x"}}\n`,
      'utf8',
    );

    const record = await store.get(session.id);
    expect(record?.events.some((event) => event.type === ('bukan-event' as never))).toBe(false);
    expect(record?.corrupted).toBe(1);
  });

  it('tidak menyimpan credential yang muncul di teks model', async () => {
    const session = await store.create({
      id: 'ses-secret',
      workspace: 'C:/proyek',
      model: 'm',
      provider: 'p',
    });

    await store.append(
      session.id,
      session.append({
        type: 'assistant_text',
        text: 'token: sk-abcdefghijklmnop1234 jangan disimpan',
      }),
    );
    session.setSummary('Authorization: Bearer abcdefghijklmnop');
    await store.saveMeta(session);

    const raw = readFileSync(join(root, 'sessions', 'ses-secret.jsonl'), 'utf8');
    expect(raw).not.toContain('sk-abcdefghijklmnop1234');
    expect(raw).not.toContain('Bearer abcdefghijklmnop');
    expect(raw).toContain('[REDACTED]');
  });

  it('list mengembalikan meta dan jumlah event, terbaru lebih dulu', async () => {
    await seededSession('ses-a');
    const newer = await store.create({
      id: 'ses-b',
      workspace: 'C:/lain',
      model: 'm2',
      provider: 'p2',
      now: () => new Date(Date.UTC(2026, 1, 1)),
    });
    await store.append(newer.id, newer.append({ type: 'turn_started', iteration: 1 }));

    const entries = await store.list();
    expect(entries.map((entry) => entry.id)).toEqual(['ses-b', 'ses-a']);
    expect(entries[1]?.eventCount).toBe(2);
  });

  it('delete menghapus satu session dan menolak id yang hilang', async () => {
    const session = await seededSession();

    expect(await store.delete(session.id)).toBe(true);
    expect(await store.get(session.id)).toBeNull();
    expect(await store.delete(session.id)).toBe(false);
  });

  it('menolak id session yang tidak aman sebagai nama file', async () => {
    await expect(store.get('../../config')).rejects.toThrow('ID session tidak valid');
  });

  it('clear hanya menghapus file session di direktorinya', async () => {
    await seededSession('ses-a');
    await seededSession('ses-b');
    writeFileSync(join(root, 'sessions', 'catatan.txt'), 'bukan session', 'utf8');

    expect(await store.clear()).toBe(2);
    expect(readdirSync(join(root, 'sessions'))).toEqual(['catatan.txt']);
  });

  it('list deterministik saat createdAt sama', async () => {
    await seededSession('ses-b');
    await seededSession('ses-a');

    const entries = await store.list();
    expect(entries.map((entry) => entry.id)).toEqual(['ses-a', 'ses-b']);
  });

  it('melanjutkan seq setelah baris event rusak tanpa duplikasi', async () => {
    const session = await seededSession();
    await store.append(session.id, session.append({ type: 'turn_started', iteration: 2 }));

    const file = join(root, 'sessions', `${session.id}.jsonl`);
    const lines = readFileSync(file, 'utf8')
      .split('\n')
      .filter((line) => line.length > 0);
    // Hapus event seq 2 (meta, seq 1, seq 2, seq 3) untuk simulasi korupsi.
    lines.splice(2, 1);
    writeFileSync(file, `${lines.join('\n')}\n`, 'utf8');

    const record = await store.get(session.id);
    expect(record?.events.map((event) => event.seq)).toEqual([1, 3]);

    const restored = SessionLog.restore(record!);
    const next = restored.append({ type: 'turn_started', iteration: 3 });
    expect(next.seq).toBe(4);
  });

  it('saveMeta menulis atomik tanpa file sementara tersisa', async () => {
    const session = await seededSession();
    session.setSummary('ringkasan baru', 2);
    await store.saveMeta(session);

    const files = readdirSync(join(root, 'sessions'));
    expect(files).toEqual([`${session.id}.jsonl`]);

    const record = await store.get(session.id);
    expect(record?.meta?.summary).toBe('ringkasan baru');
    expect(record?.meta?.compactedThrough).toBe(2);
  });
});

describe('SessionLog.restore', () => {
  it('mengembalikan id, meta, dan event untuk resume', async () => {
    const session = await seededSession();
    session.setSummary('konteks penting', 1);
    await store.saveMeta(session);

    const record = await store.get(session.id);
    const restored = SessionLog.restore(record!);

    expect(restored.id).toBe(session.id);
    expect(restored.size).toBe(2);
    expect(restored.summary).toBe('konteks penting');
    expect(restored.meta.compactedThrough).toBe(1);

    // Event baru melanjutkan nomor urut lama (bukan mulai dari 1 lagi).
    const next = restored.append({ type: 'turn_started', iteration: 2 });
    expect(next.seq).toBe(3);
  });
});
