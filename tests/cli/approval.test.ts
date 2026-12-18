// © 2026 Velanawa · Dibuat oleh Xavier · MIT License · VLNW-XVR-20261214

import { PassThrough, Writable } from 'node:stream';

import { describe, expect, it } from 'vitest';

import { createCliContext } from '../../src/cli/context.js';
import { buildApprovalPrompt, parseDecision, readLineFrom } from '../../src/cli/ui/approval.js';

function createContext(stdinIsTTY: boolean): {
  ctx: ReturnType<typeof createCliContext>;
  error: () => string;
} {
  let err = '';

  const stderr = new Writable({
    write(chunk: Buffer | string, _encoding, callback) {
      err += String(chunk);
      callback();
    },
  });

  const context = createCliContext({
    cwd: process.cwd(),
    env: { ...process.env, NO_COLOR: '1' },
    stdinIsTTY,
    stdoutIsTTY: stdinIsTTY,
    stderr,
  });

  return { ctx: context, error: () => err };
}

const request = {
  toolName: 'run_shell',
  permission: 'shell',
  description: 'Menjalankan command.',
  input: { command: 'rm -rf /', args: [] },
};

describe('parseDecision', () => {
  it('menerima yes dalam beberapa ejaan dan menolak sisanya secara aman', () => {
    expect(parseDecision('yes')).toBe('yes');
    expect(parseDecision(' Y ')).toBe('yes');
    expect(parseDecision('ya')).toBe('yes');
    expect(parseDecision('no')).toBe('no');
    expect(parseDecision('n')).toBe('no');
    expect(parseDecision('cancel')).toBe('cancel');
    expect(parseDecision('')).toBe('no');
    expect(parseDecision('mungkin')).toBe('no');
  });
});

describe('readLineFrom', () => {
  it('membaca satu baris sampai newline dan mengabaikan CR', async () => {
    const input = new PassThrough();
    const pending = readLineFrom(input);
    input.write('halo\r\n');

    await expect(pending).resolves.toBe('halo');
  });

  it('mengembalikan null saat stream berakhir tanpa data', async () => {
    const input = new PassThrough();
    const pending = readLineFrom(input);
    input.end();

    await expect(pending).resolves.toBeNull();
  });

  it('mengembalikan sisa buffer saat stream berakhir tanpa newline', async () => {
    const input = new PassThrough();
    const pending = readLineFrom(input);
    input.end('sisa');

    await expect(pending).resolves.toBe('sisa');
  });
});

describe('buildApprovalPrompt', () => {
  it('menyetujui hanya saat jawaban yes', async () => {
    const { ctx } = createContext(true);
    const prompt = buildApprovalPrompt(ctx, { readLine: () => Promise.resolve('yes') });

    await expect(prompt(request)).resolves.toBe(true);
  });

  it('penghapusan file butuh path persis, bukan "yes"', async () => {
    const { ctx, error } = createContext(true);
    const deletion = buildApprovalPrompt(ctx, { readLine: () => Promise.resolve('yes') });

    await expect(
      deletion({ ...request, toolName: 'delete_file', input: { path: 'src/a.ts' } }),
    ).resolves.toBe(false);
    expect(error()).toContain('Hapus permanen');

    const exact = buildApprovalPrompt(ctx, { readLine: () => Promise.resolve('src/a.ts') });
    await expect(
      exact({ ...request, toolName: 'delete_file', input: { path: 'src/a.ts' } }),
    ).resolves.toBe(true);

    const spaced = buildApprovalPrompt(ctx, { readLine: () => Promise.resolve('  src/a.ts  ') });
    await expect(
      spaced({ ...request, toolName: 'delete_file', input: { path: 'src/a.ts' } }),
    ).resolves.toBe(true);
  });

  it('Enter kosong membatalkan penghapusan', async () => {
    const { ctx } = createContext(true);
    const prompt = buildApprovalPrompt(ctx, { readLine: () => Promise.resolve('') });

    await expect(
      prompt({ ...request, toolName: 'delete_file', input: { path: 'src/a.ts' } }),
    ).resolves.toBe(false);
  });

  it('menolak saat jawaban no, cancel, atau stream berakhir', async () => {
    const { ctx } = createContext(true);

    for (const answer of ['no', 'cancel', '']) {
      const prompt = buildApprovalPrompt(ctx, { readLine: () => Promise.resolve(answer) });
      await expect(prompt(request)).resolves.toBe(false);
    }

    const ended = buildApprovalPrompt(ctx, { readLine: () => Promise.resolve(null) });
    await expect(ended(request)).resolves.toBe(false);
  });

  it('menolak tanpa TTY (fail closed) dan menampilkan peringatan', async () => {
    const { ctx, error } = createContext(false);
    const prompt = buildApprovalPrompt(ctx);

    await expect(prompt(request)).resolves.toBe(false);
    expect(error()).toContain('stdin bukan TTY');
  });

  it('menampilkan detail aksi dan menyamarkan karakter kontrol dari model', async () => {
    const { ctx, error } = createContext(true);
    const prompt = buildApprovalPrompt(ctx, { readLine: () => Promise.resolve('no') });

    await prompt({
      ...request,
      reason: 'memerlukan persetujuan',
      input: { command: 'echo \u001b[31mmerah' },
    });

    const output = error();
    expect(output).toContain('run_shell');
    expect(output).toContain('permission: shell');
    expect(output).toContain('memerlukan persetujuan');
    expect(output).not.toContain('\u001b[31m');
  });
});
