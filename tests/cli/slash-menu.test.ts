// © 2026 Velanawa · Dibuat oleh Xavier · MIT License · VLNW-XVR-20261214

import { describe, expect, it } from 'vitest';

import { createSlashMenu, filterCommands } from '../../src/cli/ui/slash-menu.js';

const COMMANDS: readonly (readonly [string, string])[] = [
  ['/help', 'bantuan'],
  ['/hello', 'sapaan'],
  ['/exit', 'keluar'],
];

describe('filterCommands', () => {
  it('tidak aktif bila baris bukan perintah', () => {
    expect(filterCommands(COMMANDS, '')).toEqual([]);
    expect(filterCommands(COMMANDS, 'halo')).toEqual([]);
  });

  it('mencocokkan awalan nama perintah', () => {
    expect(filterCommands(COMMANDS, '/h').map((entry) => entry.name)).toEqual(['/help', '/hello']);
    expect(filterCommands(COMMANDS, '/hel').map((entry) => entry.name)).toEqual([
      '/help',
      '/hello',
    ]);
    expect(filterCommands(COMMANDS, '/HE')).toHaveLength(2);
  });

  it('menutup menu setelah argumen pertama', () => {
    expect(filterCommands(COMMANDS, '/help me')).toEqual([]);
  });

  it('mengembalikan kosong bila tidak ada yang cocok', () => {
    expect(filterCommands(COMMANDS, '/zzz')).toEqual([]);
  });
});

describe('createSlashMenu', () => {
  function harness(): {
    output: string[];
    heights: number[];
    menu: ReturnType<typeof createSlashMenu>;
  } {
    const output: string[] = [];
    const heights: number[] = [];
    let height = 0;

    const menu = createSlashMenu({
      commands: COMMANDS,
      columns: 80,
      host: {
        write: (text) => output.push(text),
        get height() {
          return height;
        },
        setHeight: (next) => {
          height = next;
          heights.push(next);
        },
      },
    });

    return { output, heights, menu };
  }

  it('menggambar lalu menghapus blok menu', () => {
    const { output, menu } = harness();
    menu.update('/h');
    expect(output.length).toBeGreaterThan(0);
    menu.clear();
    expect(output.some((chunk) => chunk.includes('\u001b[J'))).toBe(true);
  });

  it('tidak menggambar ulang bila hasil sama', () => {
    const { output, menu } = harness();
    menu.update('/h');
    const drawn = output.length;
    menu.update('/he');
    expect(output.length).toBe(drawn);
  });

  it('menutup menu saat baris no longer perintah', () => {
    const { output, menu } = harness();
    menu.update('/h');
    const drawn = output.length;
    menu.update('halo');
    expect(output.length).toBeGreaterThan(drawn);
  });
});
