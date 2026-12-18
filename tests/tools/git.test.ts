// © 2026 Velanawa · Dibuat oleh Xavier · All Rights Reserved · VLNW-XVR-20261214

import { execFileSync } from 'node:child_process';
import { mkdtemp, rm, writeFile } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import path from 'node:path';

import { afterEach, beforeEach, describe, expect, it } from 'vitest';

import { DEFAULT_AGENT_BUDGET, type ToolDefinition } from '../../src/agent/types.js';
import { createGitTools } from '../../src/tools/git.js';

let root = '';
let tools: readonly ToolDefinition[];

function git(args: readonly string[]): string {
  return execFileSync('git', [...args], {
    cwd: root,
    encoding: 'utf8',
    stdio: ['ignore', 'pipe', 'pipe'],
  });
}

beforeEach(async () => {
  root = await mkdtemp(path.join(tmpdir(), 'velanawa-git-'));
  git(['init', '-b', 'main']);
  git(['config', 'user.email', 'test@velanawa.local']);
  git(['config', 'user.name', 'Velanawa Test']);
  git(['config', 'commit.gpgsign', 'false']);
  await writeFile(path.join(root, 'catatan.txt'), 'versi satu\n', 'utf8');
  git(['add', 'catatan.txt']);
  git(['commit', '-m', 'komit awal']);
  tools = await createGitTools({ workspaceRoot: root });
});

afterEach(async () => {
  await rm(root, { recursive: true, force: true });
});

function byName(name: string): ToolDefinition {
  const tool = tools.find((entry) => entry.name === name);
  if (tool === undefined) {
    throw new Error(`Tool ${name} tidak terdaftar.`);
  }

  return tool;
}

const SIGNAL = new AbortController().signal;

async function run(
  name: string,
  input: Readonly<Record<string, unknown>> = {},
  signal: AbortSignal = SIGNAL,
): Promise<{ ok: boolean; output: string }> {
  const outcome = await byName(name).execute(input, {
    workspace: root,
    signal,
    budget: DEFAULT_AGENT_BUDGET,
  });

  return { ok: outcome.isError !== true, output: outcome.output };
}

describe('git tools', () => {
  it('mendaftarkan empat tool read-only dengan permission git-read', () => {
    expect(tools.map((tool) => tool.name).sort()).toEqual([
      'git_diff',
      'git_log',
      'git_show',
      'git_status',
    ]);

    for (const tool of tools) {
      expect(tool.permission).toBe('git-read');
      expect(tool.timeoutMs).toBeGreaterThan(0);
    }
  });

  it('git_status menampilkan file berubah dan untracked', async () => {
    await writeFile(path.join(root, 'catatan.txt'), 'versi dua\n', 'utf8');
    await writeFile(path.join(root, 'baru.txt'), 'baru\n', 'utf8');

    const result = await run('git_status');
    expect(result.ok).toBe(true);
    expect(result.output).toContain('## main');
    expect(result.output).toContain(' M catatan.txt');
    expect(result.output).toContain('?? baru.txt');
  });

  it('git_status dengan untracked:false menyembunyikan file untracked', async () => {
    await writeFile(path.join(root, 'baru.txt'), 'baru\n', 'utf8');

    const result = await run('git_status', { untracked: false });
    expect(result.ok).toBe(true);
    expect(result.output).not.toContain('?? baru.txt');
  });

  it('git_diff menampilkan perubahan working tree dan path tertentu', async () => {
    await writeFile(path.join(root, 'catatan.txt'), 'versi dua\n', 'utf8');
    await writeFile(path.join(root, 'lain.txt'), 'lain\n', 'utf8');

    const result = await run('git_diff', { path: 'catatan.txt' });
    expect(result.ok).toBe(true);
    expect(result.output).toContain('-versi satu');
    expect(result.output).toContain('+versi dua');
    expect(result.output).not.toContain('lain.txt');
  });

  it('git_diff staged memakai --cached', async () => {
    await writeFile(path.join(root, 'catatan.txt'), 'versi tiga\n', 'utf8');
    git(['add', 'catatan.txt']);

    const result = await run('git_diff', { staged: true });
    expect(result.ok).toBe(true);
    expect(result.output).toContain('+versi tiga');
  });

  it('menolak staged yang digabung dengan base/target', async () => {
    const result = await run('git_diff', { staged: true, base: 'HEAD' });
    expect(result.ok).toBe(false);
    expect(result.output).toMatch(/tidak dapat digabung/i);
  });

  it('git_log menampilkan riwayat dan menghormati batas n', async () => {
    const result = await run('git_log', { n: 1 });
    expect(result.ok).toBe(true);
    expect(result.output).toContain('komit awal');
  });

  it('git_show menampilkan detail komit', async () => {
    const result = await run('git_show', { revision: 'HEAD' });
    expect(result.ok).toBe(true);
    expect(result.output).toContain('komit awal');
    expect(result.output).toContain('catatan.txt');
  });

  it('menolak revisi yang menyerupai option git (option injection)', async () => {
    const result = await run('git_show', { revision: '--output=jahat.txt' });
    expect(result.ok).toBe(false);
    expect(result.output).toMatch(/tidak boleh dimulai dengan "-"/i);
  });

  it('menolak path traversal dan path absolut', async () => {
    const traversal = await run('git_diff', { path: '../luar.txt' });
    expect(traversal.ok).toBe(false);
    expect(traversal.output).toMatch(/traversal|ditolak/i);

    const absolute = await run('git_diff', { path: 'C:/Windows/win.ini' });
    expect(absolute.ok).toBe(false);
    expect(absolute.output).toMatch(/absolut|drive|ditolak/i);
  });

  it('menolak path sensitif seperti .env', async () => {
    await writeFile(path.join(root, '.env'), 'SECRET=1\n', 'utf8');

    const result = await run('git_diff', { path: '.env' });
    expect(result.ok).toBe(false);
    expect(result.output).toMatch(/sensitif/i);
  });

  it('melaporkan kegagalan jelas di direktori bukan repository git', async () => {
    const plain = await mkdtemp(path.join(tmpdir(), 'velanawa-nogit-'));
    try {
      const plainTools = await createGitTools({ workspaceRoot: plain });
      const tool = plainTools.find((entry) => entry.name === 'git_status');
      const outcome = await tool!.execute(
        {},
        { workspace: plain, signal: SIGNAL, budget: DEFAULT_AGENT_BUDGET },
      );

      expect(outcome.isError).toBe(true);
      expect(outcome.output).toMatch(/not a git repository/i);
    } finally {
      await rm(plain, { recursive: true, force: true });
    }
  });

  it('membatalkan operasi saat signal sudah abort', async () => {
    const controller = new AbortController();
    controller.abort();

    const result = await run('git_status', {}, controller.signal);
    expect(result.ok).toBe(false);
    expect(result.output).toMatch(/dibatalkan/i);
  });
});
