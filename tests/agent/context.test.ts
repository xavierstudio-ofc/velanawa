// © 2026 Velanawa · Dibuat oleh Xavier · All Rights Reserved · VLNW-XVR-20261214

import { mkdirSync, mkdtempSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';

import { afterEach, beforeEach, describe, expect, it } from 'vitest';

import {
  buildSystemPrompt,
  loadProjectInstructions,
  PROJECT_INSTRUCTIONS_FILE,
} from '../../src/agent/context.js';

let root = '';

beforeEach(() => {
  root = mkdtempSync(join(tmpdir(), 'velanawa-context-'));
});

afterEach(() => {
  rmSync(root, { recursive: true, force: true });
});

describe('loadProjectInstructions', () => {
  it('mengembalikan null bila AGENTS.md tidak ada', async () => {
    expect(await loadProjectInstructions(root)).toBeNull();
  });

  it('memuat AGENTS.md dari root workspace', async () => {
    writeFileSync(join(root, PROJECT_INSTRUCTIONS_FILE), 'Gunakan npm test.\n', 'utf8');

    const loaded = await loadProjectInstructions(root);
    expect(loaded?.path).toBe('AGENTS.md');
    expect(loaded?.content).toBe('Gunakan npm test.');
    expect(loaded?.truncated).toBe(false);
  });

  it('memotong instruksi panjang dengan penanda', async () => {
    writeFileSync(join(root, PROJECT_INSTRUCTIONS_FILE), 'x'.repeat(500), 'utf8');

    const loaded = await loadProjectInstructions(root, { maxChars: 100 });
    expect(loaded?.truncated).toBe(true);
    expect(loaded?.content.length).toBeLessThanOrEqual(100);
    expect(loaded?.content).toContain('dipotong');
  });

  it('mengabaikan AGENTS.md yang berupa direktori', async () => {
    mkdirSync(join(root, PROJECT_INSTRUCTIONS_FILE));
    expect(await loadProjectInstructions(root)).toBeNull();
  });
});

describe('buildSystemPrompt', () => {
  it('menempatkan policy inti lebih dulu lalu konteks, ringkasan, dan instruksi project', () => {
    const system = buildSystemPrompt({
      corePolicy: 'POLICY INTI',
      base: 'workspace: C:/proyek',
      summary: 'ringkasan sesi',
      instructions: 'selalu jalankan test',
    });

    const order = ['POLICY INTI', 'workspace: C:/proyek', 'ringkasan sesi', 'selalu jalankan test'];
    const positions = order.map((part) => system.indexOf(part));
    expect(positions.every((position) => position >= 0)).toBe(true);
    expect([...positions].sort((a, b) => a - b)).toEqual(positions);
    expect(system).toContain('[instruksi project (AGENTS.md)]');
  });

  it('tidak pernah memotong policy inti', () => {
    const system = buildSystemPrompt({
      corePolicy: 'POLICY INTI',
      instructions: 'y'.repeat(2_000),
      contextBudgetChars: 1_200,
    });

    expect(system.startsWith('POLICY INTI')).toBe(true);
    expect(system).toContain('batas budget');
    expect(system.length).toBeLessThan(1_400);
  });

  it('menghasilkan policy saja bila tidak ada konteks tambahan', () => {
    expect(buildSystemPrompt({ corePolicy: 'POLICY' })).toBe('POLICY');
  });
});
