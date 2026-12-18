// © 2026 Velanawa · Dibuat oleh Xavier · All Rights Reserved · VLNW-XVR-20261214

import { cp, mkdtemp, rm } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

import { afterEach, beforeEach, describe, expect, it } from 'vitest';

import { runAgent } from '../../src/agent/loop.js';
import { SessionLog, type SessionEvent } from '../../src/agent/session.js';
import { ToolRegistry } from '../../src/agent/tools.js';
import type { AgentEvent } from '../../src/agent/types.js';
import { createFilesystemTools } from '../../src/tools/filesystem.js';
import { createShellTools } from '../../src/tools/shell.js';
import { makeContext, makeProvider } from '../provider/fixtures.js';
import { ScriptedAdapter, type ScriptedResponse } from '../support/scripted-adapter.js';

const fixtureRoot = fileURLToPath(new URL('../fixtures/sample-project/', import.meta.url));

let project = '';

beforeEach(async () => {
  const root = await mkdtemp(path.join(tmpdir(), 'velanawa-agent-shell-'));
  project = path.join(root, 'project');
  await cp(fixtureRoot, project, { recursive: true });
});

afterEach(async () => {
  await rm(path.dirname(project), { recursive: true, force: true });
});

function toolCall(
  id: string,
  name: string,
  args: Readonly<Record<string, unknown>>,
): ScriptedResponse {
  return {
    events: [
      { type: 'message_start', model: 'mock-model' },
      { type: 'tool_call_start', id, name },
      {
        type: 'tool_call_end',
        id,
        name,
        arguments: JSON.stringify(args),
        parsedArguments: null,
      },
      { type: 'message_end', stopReason: 'tool_calls' },
    ],
  };
}

function textTurn(text: string): ScriptedResponse {
  return {
    events: [
      { type: 'message_start', model: 'mock-model' },
      { type: 'text_delta', text },
      { type: 'message_end', stopReason: 'stop' },
    ],
  };
}

async function collect(events: AsyncGenerator<AgentEvent>): Promise<AgentEvent[]> {
  const collected: AgentEvent[] = [];
  for await (const event of events) {
    collected.push(event);
  }

  return collected;
}

async function runProjectAgent(
  adapter: ScriptedAdapter,
  options: {
    readonly approve?: (request: { readonly toolName: string }) => boolean;
  } = {},
): Promise<{ readonly events: AgentEvent[]; readonly session: SessionLog }> {
  const registry = new ToolRegistry();
  registry.registerAll(await createFilesystemTools({ workspaceRoot: project }));
  registry.registerAll(await createShellTools({ workspaceRoot: project }));
  const session = new SessionLog();

  const events = await collect(
    runAgent('kerjakan tugas', {
      adapter,
      adapterContext: makeContext(makeProvider({})),
      model: 'mock-model',
      tools: registry,
      workspace: project,
      session,
      retryDelay: () => Promise.resolve(),
      ...(options.approve === undefined ? {} : { approve: options.approve }),
    }),
  );

  return { events, session };
}

function toolResults(
  events: readonly AgentEvent[],
): Extract<AgentEvent, { type: 'tool_result' }>[] {
  return events.filter(
    (event): event is Extract<AgentEvent, { type: 'tool_result' }> => event.type === 'tool_result',
  );
}

describe('runAgent + run_shell lewat loop', () => {
  it('run_shell tanpa approval handler ditolak (policy deny / fail closed)', async () => {
    const adapter = new ScriptedAdapter([
      toolCall('call-1', 'run_shell', { command: 'node', args: ['-v'] }),
      textTurn('selesai'),
    ]);

    const { events } = await runProjectAgent(adapter);
    const results = toolResults(events);

    expect(results).toHaveLength(1);
    expect(results[0]?.result.ok).toBe(false);
    expect(results[0]?.result.error?.code).toBe('policy_denied');
  });

  it('run_shell setelah approval berhasil dan output tercatat di session', async () => {
    const adapter = new ScriptedAdapter([
      toolCall('call-1', 'run_shell', { command: 'node', args: ['-v'] }),
      textTurn('node version dilihat'),
    ]);

    const { events, session } = await runProjectAgent(adapter, {
      approve: () => true,
    });
    const results = toolResults(events);

    expect(results).toHaveLength(1);
    expect(results[0]?.result.ok).toBe(true);
    expect(results[0]?.result.output).toContain('node');

    // Verifikasi audit event: tool_result tercatat di session.
    const sessionResults = session
      .events()
      .filter(
        (event): event is Extract<SessionEvent, { type: 'tool_result' }> =>
          event.type === 'tool_result',
      );
    expect(sessionResults).toHaveLength(1);
    expect(sessionResults[0]?.ok).toBe(true);
  });
});
