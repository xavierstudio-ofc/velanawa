// © 2026 Velanawa · Dibuat oleh Xavier · MIT License · VLNW-XVR-20261214

import { describe, expect, it } from 'vitest';

import {
  ACTIVITY_FRAMES,
  AGENT_ICONS,
  StreamMirror,
  WorkingIndicator,
  describeDispatch,
  dispatchLine,
  iconFor,
} from '../../src/cli/ui/activity.js';

describe('ikon agent', () => {
  it('memiliki ikon untuk setiap peran sidebar', () => {
    for (const role of ['build', 'plan', 'lead', 'explorer', 'reviewer', 'editor']) {
      expect(iconFor(role)).toBe(AGENT_ICONS[role]);
      expect(iconFor(role)).not.toBe('•');
    }
  });

  it('memakai ikon netral untuk peran tak dikenal', () => {
    expect(iconFor('turbo')).toBe('•');
  });
});

describe('dispatchLine', () => {
  it('menampilkan asal, tujuan, dan objective singkat', () => {
    expect(dispatchLine('lead', 'explorer', 'cari konteks')).toBe(
      '✦ lead → ⌕ explorer · cari konteks',
    );
  });

  it('memotong objective yang panjang', () => {
    const line = dispatchLine('lead', 'editor', 'x'.repeat(200));
    expect(line.length).toBeLessThan(100);
    expect(line).toContain('...');
  });
});

describe('describeDispatch', () => {
  it('membaca profil dan objective dari argumen JSON', () => {
    expect(
      describeDispatch('lead', JSON.stringify({ profile: 'reviewer', objective: 'tinjau diff' })),
    ).toBe('✦ lead → ✓ reviewer · tinjau diff');
  });

  it('bertahan pada argumen tidak valid atau field hilang', () => {
    expect(describeDispatch('lead', '{bukan json')).toContain('lead →');
    expect(describeDispatch('lead', JSON.stringify({ profile: 'editor' }))).toContain('editor');
    expect(describeDispatch('lead', 'null')).toContain('subagent');
  });
});

describe('StreamMirror', () => {
  it('tidak menulis apa pun saat non-interaktif', () => {
    const out: string[] = [];
    const mirror = new StreamMirror({ write: (text) => out.push(text), enabled: false });

    mirror.push('halo\n');
    mirror.flush();

    expect(out).toEqual([]);
    expect(mirror.enabled).toBe(false);
  });

  it('memberi prefiks per baris dan menahan baris yang belum utuh', () => {
    const out: string[] = [];
    const mirror = new StreamMirror({ write: (text) => out.push(text), enabled: true });

    mirror.push('satu\ndu');
    expect(out).toEqual(['│ satu\n']);

    mirror.push('a\n');
    expect(out.at(-1)).toBe('│ dua\n');

    mirror.push('belum selesai');
    mirror.flush();
    expect(out.at(-1)).toBe('│ belum selesai\n');
  });

  it('membersihkan escape sequence dari output command', () => {
    const out: string[] = [];
    const mirror = new StreamMirror({ write: (text) => out.push(text), enabled: true });

    mirror.push('\u001b[31mmerah\u001b[0m\n');

    expect(out.join('')).toBe('│ merah\n');
  });

  it('memanggil beforeWrite sebelum potongan pertama', () => {
    const calls: string[] = [];
    const mirror = new StreamMirror({
      write: (text) => calls.push(text),
      enabled: true,
      beforeWrite: () => calls.push('stop'),
    });

    mirror.push('a\n');
    expect(calls[0]).toBe('stop');
  });
});

describe('WorkingIndicator', () => {
  it('tidak menulis apa pun saat non-interaktif', () => {
    const out: string[] = [];
    const indicator = new WorkingIndicator({ write: (text) => out.push(text), enabled: false });

    indicator.start('build', 'berpikir');
    indicator.stop();

    expect(out).toEqual([]);
    expect(indicator.active).toBe(false);
  });

  it('menggambar bingkai, lalu membersihkan baris saat berhenti', () => {
    const out: string[] = [];
    const indicator = new WorkingIndicator({
      write: (text) => out.push(text),
      enabled: true,
      intervalMs: 10_000,
    });

    indicator.start('lead', 'mendelegasikan');
    expect(indicator.active).toBe(true);
    const painted = out.join('');
    expect(painted).toContain(ACTIVITY_FRAMES[0]);
    expect(painted).toContain('lead');
    expect(painted).toContain('mendelegasikan');

    indicator.stop();
    indicator.stop();
    expect(indicator.active).toBe(false);
    expect(out.at(-1)).toBe('\r\u001b[K');
  });

  it('restart aman tanpa menumpuk timer', () => {
    const out: string[] = [];
    const indicator = new WorkingIndicator({
      write: (text) => out.push(text),
      enabled: true,
      intervalMs: 10_000,
    });

    indicator.start('build', 'satu');
    indicator.start('build', 'dua');
    expect(out.filter((line) => line.includes('dua')).length).toBe(1);
    indicator.stop();
  });
});
