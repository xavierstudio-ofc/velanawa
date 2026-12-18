// © 2026 Velanawa · Dibuat oleh Xavier · All Rights Reserved · VLNW-XVR-20261214

import { mkdtemp, rm, writeFile } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import path from 'node:path';

import { afterEach, beforeEach, describe, expect, it } from 'vitest';

import { ToolCoordinator } from '../../src/agent/coordinator.js';
import { PolicyEngine } from '../../src/agent/policy.js';
import { parseAgentBudget } from '../../src/agent/schema.js';
import { ToolRegistry } from '../../src/agent/tools.js';
import { DEFAULT_AGENT_BUDGET, type ToolDefinition } from '../../src/agent/types.js';
import { createShellTools, type ShellToolOptions } from '../../src/tools/shell.js';

let root = '';
let tools: readonly ToolDefinition[];

const isWindows = process.platform === 'win32';

interface RunResult {
  readonly ok: boolean;
  readonly output: string;
}

beforeEach(async () => {
  root = await mkdtemp(path.join(tmpdir(), 'velanawa-shell-'));
  tools = await createShellTools({ workspaceRoot: root });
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

function makeTools(options: Omit<ShellToolOptions, 'workspaceRoot'> = {}) {
  return createShellTools({ workspaceRoot: root, ...options });
}

const SIGNAL = new AbortController().signal;

async function run(
  input: Readonly<Record<string, unknown>>,
  signal: AbortSignal = SIGNAL,
): Promise<RunResult> {
  const outcome = await byName('run_shell').execute(input, {
    workspace: root,
    signal,
    budget: DEFAULT_AGENT_BUDGET,
  });

  return { ok: outcome.isError !== true, output: outcome.output };
}

async function expectError(
  input: Readonly<Record<string, unknown>>,
  pattern: RegExp,
  signal: AbortSignal = SIGNAL,
): Promise<RunResult> {
  const result = await run(input, signal);
  expect(result.ok).toBe(false);
  expect(result.output).toMatch(pattern);
  return result;
}

/** Command node satu proses yang menulis argumennya; portabel lintas OS. */
function nodeCommand(script: string): { command: string; args: string[] } {
  // `node` dari PATH (bukan path absolut): tool memang menolak command absolut.
  return { command: 'node', args: ['-e', script] };
}

describe('run_shell', () => {
  it('mendaftarkan satu tool shell dengan permission shell dan timeout eksplisit', () => {
    expect(tools.map((tool) => tool.name)).toEqual(['run_shell']);
    expect(byName('run_shell').permission).toBe('shell');
    expect(byName('run_shell').timeoutMs).toBeGreaterThan(0);
    expect(byName('run_shell').inputSchema).toMatchObject({ required: ['command'] });
  });

  it('menjalankan executable + args tanpa shell dan melaporkan exit code', async () => {
    const { command, args } = nodeCommand('process.stdout.write("halo-" + process.argv[1])');
    const result = await run({ command, args: [...args, 'dunia'] });

    expect(result.ok).toBe(true);
    expect(result.output).toContain('halo-dunia');
    expect(result.output).toContain('exit: 0');
    expect(result.output).toContain('mode: exec');
  });

  it('menjalankan string lewat shell hanya bila shell:true eksplisit', async () => {
    const command = isWindows ? 'echo shell-mode' : 'echo shell-mode';
    const result = await run({ command, shell: true });

    expect(result.ok).toBe(true);
    expect(result.output).toContain('shell-mode');
    expect(result.output).toContain('mode: shell');
  });

  it('menolak args bersama mode shell', async () => {
    await expectError({ command: 'echo x', shell: true, args: ['y'] }, /args tidak diizinkan/i);
  });

  it('menolak command absolut dan karakter kontrol', async () => {
    await expectError(
      { command: isWindows ? 'C:\\Windows\\System32\\cmd.exe' : '/bin/sh' },
      /absolut tidak diizinkan/i,
    );
    await expectError({ command: 'echo\nrm -rf /' }, /karakter kontrol/i);
    await expectError({ command: 'echo\u0000x' }, /karakter kontrol/i);
  });

  it('menolak cwd di luar workspace dan cwd yang bukan direktori', async () => {
    await expectError({ command: 'node', args: ['-v'], cwd: '..' }, /traversal|ditolak/i);
    await writeFile(path.join(root, 'file.txt'), 'x', 'utf8');
    await expectError({ command: 'node', args: ['-v'], cwd: 'file.txt' }, /bukan direktori/i);
  });

  it('menjalankan command dengan cwd di subdirektori workspace', async () => {
    const { mkdir } = await import('node:fs/promises');
    await mkdir(path.join(root, 'sub'));
    const { command, args } = nodeCommand('process.stdout.write(process.cwd())');
    const result = await run({ command, args, cwd: 'sub' });

    expect(result.ok).toBe(true);
    expect(result.output.replaceAll('\\', '/')).toContain('/sub');
  });

  it('tidak meneruskan secret environment ke command', async () => {
    const secretTools = await createShellTools({
      workspaceRoot: root,
      env: { ...process.env, VELANAWA_TEST_SECRET: 'RAHASIA-SEKALI', PATH: process.env.PATH },
    });
    const tool = secretTools.find((entry) => entry.name === 'run_shell');
    const { command, args } = nodeCommand(
      'process.stdout.write(String(process.env.VELANAWA_TEST_SECRET))',
    );

    const outcome = await tool?.execute(
      { command, args },
      { workspace: root, signal: SIGNAL, budget: DEFAULT_AGENT_BUDGET },
    );

    expect(outcome?.isError).not.toBe(true);
    expect(outcome?.output).not.toContain('RAHASIA-SEKALI');
    expect(outcome?.output).toContain('undefined');
  });

  it('melaporkan exit code non-nol tanpa melempar', async () => {
    const { command, args } = nodeCommand('process.exit(3)');
    const result = await run({ command, args });

    expect(result.ok).toBe(true);
    expect(result.output).toContain('exit: 3');
  });

  it('menghentikan command yang melebihi timeout dan melaporkannya', async () => {
    const { command, args } = nodeCommand('setTimeout(() => {}, 60_000)');
    await expectError({ command, args, timeoutMs: 300 }, /batas waktu|dihentikan/i);
  });

  it('menghentikan command saat signal dibatalkan', async () => {
    const controller = new AbortController();
    const { command, args } = nodeCommand('setTimeout(() => {}, 60_000)');
    const pending = run({ command, args }, controller.signal);

    setTimeout(() => controller.abort(), 100);
    await expectError({ command, args }, /dibatalkan/i, controller.signal);
    await pending;
  });

  it('memotong output pada batas dan menandainya', async () => {
    const limited = await makeTools({ limits: { maxOutputBytes: 256 } });
    const tool = limited.find((entry) => entry.name === 'run_shell');
    const { command, args } = nodeCommand('process.stdout.write("x".repeat(10_000))');

    const outcome = await tool?.execute(
      { command, args },
      { workspace: root, signal: SIGNAL, budget: DEFAULT_AGENT_BUDGET },
    );

    expect(outcome?.isError).not.toBe(true);
    expect(outcome?.output).toContain('terpotong');
    expect(Buffer.byteLength(outcome?.output ?? '', 'utf8')).toBeLessThan(1_500);
  });

  it('melaporkan executable yang tidak ditemukan dengan jelas', async () => {
    const result = await expectError({ command: 'velanawa-tidak-ada-xyz-123' }, /tidak ditemukan/i);
    expect(result.output).toContain('ENOENT');
  });

  it('menolak path command yang mengarah keluar workspace', async () => {
    await expectError({ command: '../luar.sh' }, /keluar workspace/i);
    await expectError({ command: '../../bin/sh' }, /keluar workspace/i);
  });

  it('tidak membocorkan path absolut workspace pada error', async () => {
    await writeFile(path.join(root, 'file.txt'), 'x', 'utf8');
    const result = await expectError({ command: 'node', cwd: 'file.txt' }, /bukan direktori/i);
    expect(result.output).not.toContain(root);
  });
});

describe('run_shell lewat coordinator (policy + approval)', () => {
  async function executeViaCoordinator(
    approve?: (request: { readonly toolName: string }) => boolean | Promise<boolean>,
  ): Promise<{ readonly ok: boolean; readonly code?: string; readonly output: string }> {
    const registry = new ToolRegistry();
    registry.registerAll(await createShellTools({ workspaceRoot: root }));

    const coordinator = new ToolCoordinator({
      tools: registry,
      policy: new PolicyEngine(),
      budget: parseAgentBudget({}),
      workspace: root,
      ...(approve === undefined ? {} : { approve }),
    });

    const { command, args } = nodeCommand('process.stdout.write("dijalankan")');
    const result = await coordinator.execute(
      { id: 'call-1', name: 'run_shell', arguments: JSON.stringify({ command, args }) },
      SIGNAL,
    );

    return {
      ok: result.ok,
      ...(result.error === undefined ? {} : { code: result.error.code }),
      output: result.output,
    };
  }

  it('tidak menjalankan command tanpa approval handler (fail closed)', async () => {
    const result = await executeViaCoordinator();

    expect(result.ok).toBe(false);
    expect(result.code).toBe('policy_denied');
    expect(result.output).toBe('');
  });

  it('tidak menjalankan command bila approval ditolak', async () => {
    const result = await executeViaCoordinator(() => false);

    expect(result.ok).toBe(false);
    expect(result.code).toBe('approval_denied');
  });

  it('menjalankan command setelah approval diberikan', async () => {
    const requests: string[] = [];
    const result = await executeViaCoordinator((request) => {
      requests.push(request.toolName);
      return true;
    });

    expect(requests).toEqual(['run_shell']);
    expect(result.ok).toBe(true);
    expect(result.output).toContain('dijalankan');
  });
});
