// © 2026 Velanawa · Dibuat oleh Xavier · MIT License · VLNW-XVR-20261214

import { describe, expect, it } from 'vitest';

import {
  ENTER_SCREEN,
  LEAVE_SCREEN,
  fitLine,
  openScreen,
  paintScreen,
  statusLine,
} from '../../src/cli/ui/screen.js';

describe('openScreen', () => {
  it('tidak menulis escape saat bukan TTY', () => {
    const out: string[] = [];
    const close = openScreen((text) => out.push(text), { interactive: false });

    close();
    expect(out).toEqual([]);
  });

  it('masuk lalu keluar alternate screen tepat sekali', () => {
    const out: string[] = [];
    const close = openScreen((text) => out.push(text), { interactive: true });

    expect(out[0]).toBe(ENTER_SCREEN);
    close();
    close();
    expect(out).toHaveLength(2);
    expect(out[1]).toContain(LEAVE_SCREEN);
  });
});

describe('paintScreen', () => {
  it('menggambar baris dengan CRLF dan menyembunyikan kursor saat menulis', () => {
    const out: string[] = [];
    paintScreen((text) => out.push(text), ['satu', 'dua']);

    expect(out[0]).toContain('satu\r\ndua');
    expect(out[0]?.endsWith('\u001b[?25h')).toBe(true);
  });
});

describe('fitLine', () => {
  it('membiarkan baris pendek apa adanya', () => {
    expect(fitLine('halo', 20)).toBe('halo');
  });

  it('memotong baris panjang dan menambah elipsis', () => {
    const result = fitLine('abcdefghij', 4);
    expect(result).toBe('abcd\u001b[0m…');
  });

  it('tidak menghitung escape warna sebagai lebar', () => {
    const line = '\u001b[31mmerah\u001b[0m';
    expect(fitLine(line, 5)).toBe(line);
  });
});

describe('statusLine', () => {
  it('menampilkan mode, effort, model, dan nama folder', () => {
    expect(
      statusLine({
        mode: 'build',
        effort: 'max',
        model: 'lokal/model-a',
        workspace: 'C:\\kerja\\project-baru',
      }),
    ).toBe('build · effort max · lokal/model-a · project-baru');
  });

  it('menandai model yang belum dipilih', () => {
    expect(
      statusLine({ mode: 'plan', effort: 'low', model: null, workspace: '/tmp/project' }),
    ).toBe('plan · effort low · belum ada model · project');
  });
});
