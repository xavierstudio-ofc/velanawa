// © 2026 Velanawa · Dibuat oleh Xavier · MIT License · VLNW-XVR-20261214

import { describe, expect, it } from 'vitest';

import { runProcess } from '../../src/tools/process-runner.js';

const SIGNAL = new AbortController().signal;

function baseEnv(): Readonly<Record<string, string>> {
  const env: Record<string, string> = {};
  for (const name of ['PATH', 'SystemRoot', 'TEMP', 'TMP']) {
    const value = process.env[name];
    if (value !== undefined) {
      env[name] = value;
    }
  }

  return env;
}

function runNode(script: string, maxOutputBytes = 16 * 1024): ReturnType<typeof runProcess> {
  return runProcess({
    executable: process.execPath,
    args: ['-e', script],
    cwd: process.cwd(),
    env: baseEnv(),
    timeoutMs: 3_000,
    maxOutputBytes,
    signal: SIGNAL,
  });
}

describe('runProcess', () => {
  it('menggabungkan chunk UTF-8 yang terbelah tanpa karakter rusak', async () => {
    // Byte euro (€ = e2 82 ac) ditulis pada dua chunk terpisah.
    const result = await runNode(
      'process.stdout.write(Buffer.from([0xe2, 0x82])); setTimeout(() => process.stdout.write(Buffer.from([0xac])), 30);',
    );

    expect(result.code).toBe(0);
    expect(result.stdout).toBe('€');
    expect(result.stdout).not.toContain('\uFFFD');
    expect(result.stdoutTruncated).toBe(false);
  });

  it('tidak memotong di tengah karakter multibyte saat output dibatasi', async () => {
    // 'aaa€' = 6 byte; batas 5 byte berhenti di tengah karakter euro.
    const result = await runNode("process.stdout.write('aaa€');", 5);

    expect(result.stdout).toBe('aaa');
    expect(result.stdoutTruncated).toBe(true);
    expect(result.truncated).toBe(true);
    expect(result.stdout).not.toContain('\uFFFD');
  });

  it('selesai walau anak proses masih memegang pipe stdout', async () => {
    const script =
      "const { spawn } = require('node:child_process');" +
      "const child = spawn(process.execPath, ['-e', 'setTimeout(() => {}, 4000)'], { stdio: ['ignore', 1, 2] });" +
      'child.unref();' +
      "process.stdout.write('selesai');";

    const result = await runNode(script);

    expect(result.code).toBe(0);
    expect(result.timedOut).toBe(false);
    expect(result.stdout).toContain('selesai');
    expect(result.durationMs).toBeLessThan(2_500);
  });

  it('mengalirkan potongan output ke onStream sambil tetap menyimpan hasil', async () => {
    const chunks: { stream: string; text: string }[] = [];
    const result = await runProcess({
      executable: process.execPath,
      args: ['-e', "process.stdout.write('a'); setTimeout(() => process.stderr.write('b'), 20);"],
      cwd: process.cwd(),
      env: baseEnv(),
      timeoutMs: 3_000,
      maxOutputBytes: 16 * 1024,
      signal: SIGNAL,
      onStream: (chunk) => chunks.push({ stream: chunk.stream, text: chunk.text }),
    });

    expect(result.stdout).toBe('a');
    expect(result.stderr).toBe('b');
    expect(chunks.map((chunk) => chunk.text).join('')).toBe('ab');
    expect(chunks.map((chunk) => chunk.stream)).toContain('stderr');
  });

  it('tidak mengalirkan byte di luar budget output', async () => {
    const chunks: string[] = [];
    await runProcess({
      executable: process.execPath,
      args: ['-e', "process.stdout.write('x'.repeat(200));"],
      cwd: process.cwd(),
      env: baseEnv(),
      timeoutMs: 3_000,
      maxOutputBytes: 10,
      signal: SIGNAL,
      onStream: (chunk) => chunks.push(chunk.text),
    });

    expect(chunks.join('').length).toBeLessThanOrEqual(10);
  });
});
