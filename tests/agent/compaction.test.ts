// © 2026 Velanawa · Dibuat oleh Xavier · All Rights Reserved · VLNW-XVR-20261214

import { describe, expect, it } from 'vitest';

import {
  buildCompactionSummary,
  compactMessages,
  compactSession,
  estimateTokens,
  isCompactionSummary,
  shouldCompact,
  SUMMARY_MARKER,
} from '../../src/agent/compaction.js';
import { SessionLog } from '../../src/agent/session.js';
import type { NormalizedMessage } from '../../src/provider/types.js';

const now = (): Date => new Date(Date.UTC(2026, 0, 1));

function sessionWithEvents(): SessionLog {
  const session = new SessionLog({ id: 'ses-1', now });
  session.append({ type: 'run_started', instruction: 'tambahkan login', model: 'm' });
  session.append({ type: 'assistant_text', text: 'saya akan mengubah auth.ts' });
  session.append({
    type: 'tool_call',
    id: 'c1',
    name: 'edit_file',
    arguments: JSON.stringify({ path: 'src/auth.ts', oldText: 'a', newText: 'b' }),
  });
  session.append({
    type: 'tool_call',
    id: 'c2',
    name: 'run_shell',
    arguments: JSON.stringify({ command: 'npm', args: ['test'] }),
  });
  session.append({
    type: 'tool_result',
    id: 'c2',
    name: 'run_shell',
    ok: false,
    code: 'tool_failed',
    durationMs: 5,
    outputBytes: 10,
  });
  session.append({ type: 'run_finished', stopReason: 'completed', iterations: 2 });
  return session;
}

describe('buildCompactionSummary', () => {
  it('menyimpan tujuan, keputusan, file berubah, command, error, dan sisa pekerjaan', () => {
    const session = sessionWithEvents();
    const summary = buildCompactionSummary({
      instruction: 'tambahkan login',
      events: session.events(),
    });

    expect(isCompactionSummary(summary)).toBe(true);
    expect(summary).toContain('Tujuan: tambahkan login');
    expect(summary).toContain('src/auth.ts');
    expect(summary).toContain('npm test');
    expect(summary).toContain('Error tool');
    expect(summary).toContain('tool_failed');
    expect(summary).toContain('tidak ada run yang belum selesai');
  });

  it('menandai run yang belum selesai sebagai pekerjaan tersisa', () => {
    const session = new SessionLog({ now });
    session.append({ type: 'run_started', instruction: 'refactor', model: 'm' });

    const summary = buildCompactionSummary({ instruction: 'refactor', events: session.events() });
    expect(summary).toContain('run terakhir belum selesai');
  });

  it('membatasi panjang dan menandai pemotongan secara jujur', () => {
    const session = new SessionLog({ now });
    session.append({ type: 'run_started', instruction: 'tugas', model: 'm' });
    for (let index = 0; index < 50; index += 1) {
      session.append({ type: 'assistant_text', text: `keputusan ${index} `.repeat(20) });
    }

    const summary = buildCompactionSummary({
      instruction: 'tugas',
      events: session.events(),
      maxChars: 800,
    });

    expect(summary.length).toBeLessThanOrEqual(800);
    expect(summary).toContain('dipotong');
  });

  it('menggabungkan ringkasan sebelumnya tanpa menghilangkannya', () => {
    const summary = buildCompactionSummary({
      instruction: 'lanjut',
      events: [],
      previousSummary: 'konteks lama penting',
    });

    expect(summary.startsWith(SUMMARY_MARKER)).toBe(true);
    expect(summary).toContain('konteks lama penting');
  });
});

describe('compactSession', () => {
  it('hanya memproses event baru dan mencatat posisi terpadatkan', () => {
    const session = sessionWithEvents();
    const first = compactSession({ events: session.events() });
    expect(first.compactedThrough).toBe(session.events().length);

    session.append({ type: 'run_started', instruction: 'lanjutkan test', model: 'm' });
    const second = compactSession({
      events: session.events(),
      previousSummary: first.summary,
      compactedThrough: first.compactedThrough,
    });

    expect(second.compactedThrough).toBe(session.events().length);
    expect(second.summary).toContain('lanjutkan test');
    // Ringkasan lama tetap terbawa.
    expect(second.summary).toContain('Ringkasan sebelumnya');
  });

  it('mempertahankan ringkasan bila tidak ada event baru', () => {
    const result = compactSession({
      events: [],
      previousSummary: 'ringkasan stabil',
      compactedThrough: 0,
    });

    expect(result.summary).toBe('ringkasan stabil');
  });
});

describe('compaction lanjutan', () => {
  it('shouldCompact benar saat konteks mendekati batas', () => {
    expect(shouldCompact(700, 1_000)).toBe(false);
    expect(shouldCompact(800, 1_000)).toBe(true);
    expect(shouldCompact(10_000, 0)).toBe(false);
  });

  it('estimateTokens kasar dari karakter', () => {
    expect(estimateTokens('abcd')).toBe(1);
    expect(estimateTokens('a'.repeat(400))).toBe(100);
  });

  it('compactMessages meringkas pesan lama dan menyisakan pesan terbaru utuh', () => {
    const messages: NormalizedMessage[] = [
      { role: 'user', content: 'tujuan awal' },
      { role: 'assistant', content: 'keputusan pertama' },
      { role: 'tool', toolCallId: 'c1', content: 'hasil tool lama' },
      { role: 'user', content: 'permintaan terbaru' },
      { role: 'assistant', content: 'jawaban terbaru' },
    ];

    const result = compactMessages({ messages, keepRecent: 2 });

    expect(result.compacted).toBe(true);
    const first = result.messages[0];
    expect(first?.role).toBe('system');
    expect(isCompactionSummary(first?.content ?? '')).toBe(true);
    expect(first?.content).toContain('tujuan awal');

    // Pesan terbaru tetap utuh (2 pesan terakhir).
    expect(result.messages.at(-1)?.content).toBe('jawaban terbaru');
    expect(result.messages.at(-2)?.content).toBe('permintaan terbaru');
  });

  it('compactMessages tidak memadatkan bila pesan sedikit', () => {
    const messages: NormalizedMessage[] = [
      { role: 'user', content: 'halo' },
      { role: 'assistant', content: 'hai' },
    ];

    const result = compactMessages({ messages, keepRecent: 6 });
    expect(result.compacted).toBe(false);
    expect(result.messages).toBe(messages);
  });
});
