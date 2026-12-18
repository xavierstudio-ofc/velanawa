// © 2026 Velanawa · Dibuat oleh Xavier · All Rights Reserved · VLNW-XVR-20261214

import { describe, expect, it } from 'vitest';

import { createUnifiedDiff } from '../../src/tools/diff.js';

describe('createUnifiedDiff', () => {
  it('menghasilkan header dan hunk untuk penggantian baris', () => {
    const diff = createUnifiedDiff('a\nb\nc\n', 'a\nB\nc\n', 'src/x.txt');

    expect(diff.added).toBe(1);
    expect(diff.removed).toBe(1);
    expect(diff.simplified).toBe(false);
    expect(diff.text).toContain('--- a/src/x.txt');
    expect(diff.text).toContain('+++ b/src/x.txt');
    expect(diff.text).toContain('@@ -1,3 +1,3 @@');
    expect(diff.text).toContain('-b');
    expect(diff.text).toContain('+B');
    expect(diff.text).toContain(' a');
  });

  it('menandai file baru dengan /dev/null', () => {
    const diff = createUnifiedDiff('', 'hello\n', 'src/baru.txt', { newFile: true });

    expect(diff.text).toContain('--- /dev/null');
    expect(diff.text).toContain('+++ b/src/baru.txt');
    expect(diff.text).toContain('+hello');
    expect(diff.added).toBe(1);
  });

  it('memakai -0,0 untuk penyisipan di awal file', () => {
    const diff = createUnifiedDiff('b\n', 'a\nb\n', 'x.txt');

    expect(diff.text).toContain('@@ -0,0 +1,2 @@');
    expect(diff.text).toContain('+a');
  });

  it('tidak menghasilkan diff untuk isi yang sama', () => {
    const diff = createUnifiedDiff('sama\n', 'sama\n', 'x.txt');
    expect(diff.text).toBe('');
    expect(diff.added).toBe(0);
    expect(diff.removed).toBe(0);
  });

  it('melaporkan perbedaan line ending secara jujur', () => {
    const diff = createUnifiedDiff('a\r\nb\r\n', 'a\nb\n', 'x.txt');
    expect(diff.text).toContain('line ending');
  });

  it('menyederhanakan diff yang melebihi batas sel', () => {
    const diff = createUnifiedDiff('a\nb\nc\n', 'x\ny\nz\n', 'x.txt', { maxCells: 1 });

    expect(diff.simplified).toBe(true);
    expect(diff.text).toContain('Diff disederhanakan');
    expect(diff.added).toBe(3);
    expect(diff.removed).toBe(3);
  });

  it('menggabungkan perubahan berdekatan dalam satu hunk dan memisahkan yang jauh', () => {
    const oldText = Array.from({ length: 30 }, (_, index) => `baris-${index}`).join('\n');
    const newText = oldText.replace('baris-1', 'baris-1-ubah').replace('baris-25', 'baris-25-ubah');

    const diff = createUnifiedDiff(oldText, newText, 'x.txt');
    const hunks = diff.text.split('\n').filter((line) => line.startsWith('@@'));
    expect(hunks).toHaveLength(2);
  });
});
