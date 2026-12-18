// © 2026 Velanawa · Dibuat oleh Xavier · MIT License · VLNW-XVR-20261214

import { describe, expect, it } from 'vitest';

import { TaskBoard } from '../../src/agent/tasks.js';

describe('TaskBoard', () => {
  it('mengklaim tugas satu kali per agent', () => {
    const board = new TaskBoard();
    expect(board.claim('explorer', 'cari konteks', 1)).toBe(true);
    expect(board.claim('explorer', 'tugas lain', 2)).toBe(false);
    expect(board.size).toBe(1);
  });

  it('mengizinkan agent berbeda memegang tugas berbeda', () => {
    const board = new TaskBoard();
    board.claim('explorer', 'cari', 1);
    board.claim('reviewer', 'tinjau', 2);
    expect(board.list().map((task) => task.agent)).toEqual(['explorer', 'reviewer']);
  });

  it('melepas tugas dan aman dipanggil berulang', () => {
    const board = new TaskBoard();
    board.claim('editor', 'ubah', 1);
    board.finish('editor');
    board.finish('editor');
    expect(board.size).toBe(0);
    expect(board.taskOf('editor')).toBeUndefined();
  });

  it('mengurutkan tugas sesuai waktu mulai', () => {
    const board = new TaskBoard();
    board.claim('reviewer', 'kedua', 20);
    board.claim('explorer', 'pertama', 10);
    expect(board.list().map((task) => task.objective)).toEqual(['pertama', 'kedua']);
  });
});
