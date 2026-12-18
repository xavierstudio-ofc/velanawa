// © 2026 Velanawa · Dibuat oleh Xavier · All Rights Reserved · VLNW-XVR-20261214

import { describe, expect, it } from 'vitest';

import { ToolCoordinator, truncateUtf8 } from '../../src/agent/coordinator.js';
import { PolicyEngine } from '../../src/agent/policy.js';
import { parseAgentBudget } from '../../src/agent/schema.js';
import { ToolRegistry } from '../../src/agent/tools.js';
import type { AgentBudget, ToolDefinition } from '../../src/agent/types.js';

const budget: AgentBudget = parseAgentBudget({
  toolOutputBytes: 1024,
  toolTimeoutMs: 100,
});

interface Counter {
  executed: number;
  inputs: Readonly<Record<string, unknown>>[];
}

function counter(): Counter {
  return { executed: 0, inputs: [] };
}

function makeTool(state: Counter, overrides: Partial<ToolDefinition> = {}): ToolDefinition {
  return {
    name: 'echo',
    description: 'Mengembalikan teks.',
    inputSchema: {
      type: 'object',
      properties: { text: { type: 'string' } },
      required: ['text'],
      additionalProperties: false,
    },
    permission: 'read',
    execute: (input) => {
      state.executed += 1;
      state.inputs.push(input);
      return Promise.resolve({ output: String(input.text) });
    },
    ...overrides,
  };
}

function coordinator(
  tool: ToolDefinition,
  options: {
    approve?: (request: { readonly toolName: string }) => boolean | Promise<boolean>;
    policy?: PolicyEngine;
  } = {},
): ToolCoordinator {
  const tools = new ToolRegistry();
  tools.register(tool);

  return new ToolCoordinator({
    tools,
    policy: options.policy ?? new PolicyEngine(),
    budget,
    workspace: process.cwd(),
    ...(options.approve === undefined ? {} : { approve: options.approve }),
  });
}

function call(
  argumentsText: string,
  name = 'echo',
): {
  readonly id: string;
  readonly name: string;
  readonly arguments: string;
} {
  return { id: 'call-1', name, arguments: argumentsText };
}

const SIGNAL = new AbortController().signal;

describe('ToolCoordinator — validasi sebelum eksekusi', () => {
  it('menjalankan tool valid setelah parse dan validasi', async () => {
    const state = counter();
    const result = await coordinator(makeTool(state)).execute(call('{"text":"halo"}'), SIGNAL);

    expect(result.ok).toBe(true);
    expect(result.output).toBe('halo');
    expect(state.executed).toBe(1);
    expect(state.inputs[0]).toEqual({ text: 'halo' });
  });

  it('tidak mengeksekusi argumen JSON rusak', async () => {
    const state = counter();
    const result = await coordinator(makeTool(state)).execute(call('{"text":'), SIGNAL);

    expect(result.ok).toBe(false);
    expect(result.error?.code).toBe('malformed_arguments');
    expect(state.executed).toBe(0);
  });

  it('tidak mengeksekusi argumen yang melanggar schema', async () => {
    const state = counter();
    const result = await coordinator(makeTool(state)).execute(
      call('{"text":"ok","rahasia":true}'),
      SIGNAL,
    );

    expect(result.error?.code).toBe('invalid_arguments');
    expect(result.error?.message).toContain('tidak dikenal');
    expect(state.executed).toBe(0);
  });

  it('tidak mengeksekusi tool yang tidak terdaftar', async () => {
    const state = counter();
    const result = await coordinator(makeTool(state)).execute(call('{}', 'shell'), SIGNAL);

    expect(result.error?.code).toBe('unknown_tool');
    expect(state.executed).toBe(0);
  });
});

describe('ToolCoordinator — policy dan approval', () => {
  it('menolak tool dengan permission deny tanpa memanggil execute', async () => {
    const state = counter();
    const result = await coordinator(makeTool(state, { permission: 'secret' })).execute(
      call('{"text":"x"}'),
      SIGNAL,
    );

    expect(result.error?.code).toBe('policy_denied');
    expect(state.executed).toBe(0);
  });

  it('memperlakukan ask tanpa approval handler sebagai penolakan (fail closed)', async () => {
    const state = counter();
    const result = await coordinator(makeTool(state, { permission: 'shell' })).execute(
      call('{"text":"x"}'),
      SIGNAL,
    );

    expect(result.error?.code).toBe('policy_denied');
    expect(result.error?.message).toContain('approval handler');
    expect(state.executed).toBe(0);
  });

  it('menjalankan tool ask hanya setelah approval spesifik', async () => {
    const state = counter();
    const seen: string[] = [];
    const result = await coordinator(makeTool(state, { permission: 'shell' }), {
      approve: (request) => {
        seen.push(request.toolName);
        return Promise.resolve(true);
      },
    }).execute(call('{"text":"x"}'), SIGNAL);

    expect(seen).toEqual(['echo']);
    expect(result.ok).toBe(true);
    expect(state.executed).toBe(1);
  });

  it('tidak mengeksekusi tool ask yang ditolak pengguna', async () => {
    const state = counter();
    const result = await coordinator(makeTool(state, { permission: 'delete' }), {
      approve: () => Promise.resolve(false),
    }).execute(call('{"text":"x"}'), SIGNAL);

    expect(result.error?.code).toBe('approval_denied');
    expect(state.executed).toBe(0);
  });

  it('error approval handler diperlakukan sebagai penolakan', async () => {
    const state = counter();
    const result = await coordinator(makeTool(state, { permission: 'shell' }), {
      approve: () => Promise.reject(new Error('UI rusak')),
    }).execute(call('{"text":"x"}'), SIGNAL);

    expect(result.error?.code).toBe('approval_denied');
    expect(state.executed).toBe(0);
  });

  it('melaporkan cancelled bila run dibatalkan saat menunggu approval', async () => {
    const state = counter();
    const controller = new AbortController();
    const pending = new Promise<boolean>(() => undefined);

    const running = coordinator(makeTool(state, { permission: 'shell' }), {
      approve: () => pending,
    }).execute(call('{"text":"x"}'), controller.signal);

    setTimeout(() => controller.abort(), 5);
    const result = await running;

    expect(result.error?.code).toBe('cancelled');
    expect(state.executed).toBe(0);
  });
});

describe('ToolCoordinator — timeout, cancel, output', () => {
  it('menghentikan tool yang melebihi batas waktu', async () => {
    const state = counter();
    const tool = makeTool(state, {
      execute: () =>
        new Promise((resolve) => {
          setTimeout(() => resolve({ output: 'terlambat' }), 500);
        }),
    });

    const result = await coordinator(tool).execute(call('{"text":"x"}'), SIGNAL);
    expect(result.error?.code).toBe('timeout');
  });

  it('membatalkan tool saat run dibatalkan', async () => {
    const state = counter();
    const controller = new AbortController();
    controller.abort();

    const result = await coordinator(makeTool(state)).execute(
      call('{"text":"x"}'),
      controller.signal,
    );

    expect(result.error?.code).toBe('cancelled');
    expect(state.executed).toBe(0);
  });

  it('memotong output sesuai batas byte dan menandainya', async () => {
    const state = counter();
    const tool = makeTool(state, {
      execute: () => Promise.resolve({ output: 'x'.repeat(2_000) }),
    });

    const result = await coordinator(tool).execute(call('{"text":"x"}'), SIGNAL);
    expect(result.ok).toBe(true);
    expect(result.truncated).toBe(true);
    expect(Buffer.byteLength(result.output, 'utf8')).toBeLessThanOrEqual(1024);
  });

  it('mengubah error tool menjadi hasil terstruktur', async () => {
    const state = counter();
    const tool = makeTool(state, {
      execute: () => Promise.reject(new Error('disk penuh')),
    });

    const result = await coordinator(tool).execute(call('{"text":"x"}'), SIGNAL);
    expect(result.ok).toBe(false);
    expect(result.error?.code).toBe('tool_failed');
    expect(result.error?.message).toContain('disk penuh');
  });
});

describe('truncateUtf8', () => {
  it('tidak memecah karakter multibyte', () => {
    const text = 'a'.repeat(1021) + '😀';
    const limited = truncateUtf8(text, 1024);

    expect(limited.truncated).toBe(true);
    expect(limited.text.endsWith('\uFFFD')).toBe(false);
    expect(Buffer.byteLength(limited.text, 'utf8')).toBeLessThanOrEqual(1024);
  });
});
