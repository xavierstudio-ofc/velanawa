// © 2026 Velanawa · Dibuat oleh Xavier · All Rights Reserved · VLNW-XVR-20261214

import { describe, expect, it } from 'vitest';

import { SessionLog } from '../../src/agent/session.js';

describe('SessionLog', () => {
  it('memberi urutan dan timestamp yang stabil', () => {
    let tick = 0;
    const session = new SessionLog({
      id: 'ses-test',
      now: () => new Date(Date.UTC(2026, 0, 1, 0, 0, tick++)),
    });

    session.append({ type: 'run_started', instruction: 'halo', model: 'mock-model' });
    session.append({ type: 'turn_started', iteration: 1 });
    session.append({ type: 'assistant_text', text: 'jawaban' });

    const events = session.events();
    expect(events.map((event) => event.seq)).toEqual([1, 2, 3]);
    expect(events[0]?.at).toBe('2026-01-01T00:00:01.000Z');
    expect(events[1]?.at).toBe('2026-01-01T00:00:02.000Z');
    expect(session.size).toBe(3);
  });

  it('toRecord mengembalikan salinan event', () => {
    const session = new SessionLog({ id: 'ses-1', now: () => new Date(0) });
    session.append({ type: 'run_started', instruction: 'x', model: 'm' });

    const record = session.toRecord();
    expect(record.id).toBe('ses-1');
    expect(record.createdAt).toBe('1970-01-01T00:00:00.000Z');
    expect(record.events).toHaveLength(1);

    const snapshot = session.events();
    expect(snapshot).not.toBe(session.events());
  });

  it('menerima event hasil tool dengan kode opsional', () => {
    const session = new SessionLog({ now: () => new Date(0) });
    session.append({
      type: 'tool_result',
      id: 'call-1',
      name: 'demo',
      ok: false,
      code: 'timeout',
      durationMs: 100,
      outputBytes: 0,
    });

    expect(session.events()[0]).toMatchObject({ type: 'tool_result', code: 'timeout' });
  });
});
