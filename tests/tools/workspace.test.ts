// © 2026 Velanawa · Dibuat oleh Xavier · All Rights Reserved · VLNW-XVR-20261214

import { mkdir, mkdtemp, rm, symlink, writeFile } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import path from 'node:path';

import { afterEach, describe, expect, it } from 'vitest';

import {
  assertInside,
  isSensitivePath,
  normalizeRelativePath,
  Workspace,
} from '../../src/tools/workspace.js';

const roots: string[] = [];

async function tempRoot(): Promise<string> {
  const root = await mkdtemp(path.join(tmpdir(), 'velanawa-workspace-'));
  roots.push(root);
  return root;
}

afterEach(async () => {
  await Promise.all(roots.splice(0).map((root) => rm(root, { recursive: true, force: true })));
});

describe('normalizeRelativePath', () => {
  it('menerima path relatif dan menormalkan pemisah', () => {
    expect(normalizeRelativePath('src/a.ts')).toBe('src/a.ts');
    expect(normalizeRelativePath('src\\a.ts')).toBe('src/a.ts');
    expect(normalizeRelativePath('./src/./a.ts')).toBe('src/a.ts');
    expect(normalizeRelativePath('src//a.ts')).toBe('src/a.ts');
    expect(normalizeRelativePath('.')).toBe('.');
    expect(normalizeRelativePath('catatan ünïcode — 你好.txt')).toBe('catatan ünïcode — 你好.txt');
  });

  it('menolak traversal, path absolut, dan drive letter', () => {
    for (const value of [
      '../secret',
      'a/../../secret',
      '/etc/passwd',
      'C:\\Windows',
      '\\\\server\\share',
    ]) {
      expect(() => normalizeRelativePath(value)).toThrow();
    }
  });

  it('menolak karakter kontrol, bidi, dan karakter invalid Windows', () => {
    for (const value of [
      'a\u0000b',
      'a\u001bb',
      'a\u202eb',
      'a:b',
      'a?b',
      'a*b',
      'a|b',
      'a<b',
      'a"b',
    ]) {
      expect(() => normalizeRelativePath(value)).toThrow();
    }
  });

  it('menolak nama device Windows dan akhiran titik/spasi', () => {
    for (const value of ['CON', 'con.txt', 'NUL', 'COM1', 'LPT9', 'a.', 'a ']) {
      expect(() => normalizeRelativePath(value)).toThrow();
    }
  });

  it('menolak path kosong dan segmen terlalu panjang', () => {
    expect(() => normalizeRelativePath('')).toThrow();
    expect(() => normalizeRelativePath('a'.repeat(256))).toThrow();
  });
});

describe('isSensitivePath', () => {
  it('mendeteksi env, private key, credential, dan metadata', () => {
    for (const value of [
      '.env',
      '.env.local',
      'src/.env',
      'id_rsa',
      'keys/id_ed25519',
      'certs/server.pem',
      'credentials.json',
      'secrets.yaml',
      '.git/config',
      '.ssh/config',
      '.velanawa/backups/x',
    ]) {
      expect(isSensitivePath(value), value).toBe(true);
    }
  });

  it('mengizinkan file biasa dan template env', () => {
    for (const value of [
      '.env.example',
      '.env.sample',
      'src/app.ts',
      '.gitignore',
      'docs/key.md',
    ]) {
      expect(isSensitivePath(value), value).toBe(false);
    }
  });
});

describe('Workspace', () => {
  it('membuka root kanonik dan me-resolve file di dalamnya', async () => {
    const root = await tempRoot();
    await mkdir(path.join(root, 'src'));
    await writeFile(path.join(root, 'src', 'a.ts'), 'halo');

    const workspace = await Workspace.open(root);
    const target = await workspace.resolve('read', 'src/a.ts');

    expect(target.exists).toBe(true);
    expect(target.kind).toBe('file');
    expect(target.relative).toBe('src/a.ts');
    expect(target.absolute).toContain('a.ts');
  });

  it('menolak traversal dan path di luar workspace', async () => {
    const root = await tempRoot();
    const workspace = await Workspace.open(root);

    await expect(workspace.resolve('read', '../rahasia.txt')).rejects.toThrow();
    await expect(workspace.resolve('create', 'sub/../../luar.txt')).rejects.toThrow();
  });

  it('menolak file sensitif untuk operasi baca', async () => {
    const root = await tempRoot();
    await writeFile(path.join(root, '.env'), 'SECRET=1');

    const workspace = await Workspace.open(root);
    await expect(workspace.resolve('read', '.env')).rejects.toThrow(/sensitif/);
  });

  it('menolak symlink yang mengarah keluar workspace', async (context) => {
    const root = await tempRoot();
    const outside = await tempRoot();
    await writeFile(path.join(outside, 'data.txt'), 'RAHASIA-LUAR');

    const link = path.join(root, 'escape');
    try {
      await symlink(outside, link, process.platform === 'win32' ? 'junction' : 'dir');
    } catch {
      context.skip();
      return;
    }

    const workspace = await Workspace.open(root);
    await expect(workspace.resolve('read', 'escape/data.txt')).rejects.toThrow(/keluar|symlink/i);
  });

  it('menolak operasi tulis melalui symlink file', async (context) => {
    const root = await tempRoot();
    const target = path.join(root, 'target.txt');
    await writeFile(target, 'asli');

    const link = path.join(root, 'alias.txt');
    try {
      await symlink(target, link, 'file');
    } catch {
      context.skip();
      return;
    }

    const workspace = await Workspace.open(root);
    await expect(workspace.resolve('edit', 'alias.txt')).rejects.toThrow(/symlink/i);
  });

  it('assertInside membandingkan batas direktori, bukan awalan string', () => {
    const root = path.resolve('workspace-root');
    expect(() => assertInside(root, path.join(root, 'a.txt'))).not.toThrow();
    expect(() => assertInside(root, path.join(root, '..', 'lain.txt'))).toThrow(/keluar/);
  });
});
