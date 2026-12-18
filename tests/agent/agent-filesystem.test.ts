// © 2026 Velanawa · Dibuat oleh Xavier · All Rights Reserved · VLNW-XVR-20261214

import { cp, mkdtemp, readFile, readdir, rm, writeFile } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

import { afterEach, beforeEach, describe, expect, it } from 'vitest';

import { runAgent } from '../../src/agent/loop.js';
import { SessionLog } from '../../src/agent/session.js';
import { ToolRegistry } from '../../src/agent/tools.js';
import type { AgentEvent } from '../../src/agent/types.js';
import { createFilesystemTools } from '../../src/tools/filesystem.js';
import { makeContext, makeProvider } from '../provider/fixtures.js';
import { ScriptedAdapter, type ScriptedResponse } from '../support/scripted-adapter.js';

const fixtureRoot = fileURLToPath(new URL('../fixtures/sample-project/', import.meta.url));

let project = '';

beforeEach(async () => {
  const root = await mkdtemp(path.join(tmpdir(), 'velanawa-agent-fs-'));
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
    readonly session?: SessionLog;
  } = {},
): Promise<{ readonly events: AgentEvent[]; readonly session: SessionLog }> {
  const registry = new ToolRegistry();
  registry.registerAll(await createFilesystemTools({ workspaceRoot: project }));
  const session = options.session ?? new SessionLog();

  const events = await collect(
    runAgent('kerjakan tugas pada project fixture', {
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

function results(events: readonly AgentEvent[]): Extract<AgentEvent, { type: 'tool_result' }>[] {
  return events.filter(
    (event): event is Extract<AgentEvent, { type: 'tool_result' }> => event.type === 'tool_result',
  );
}

describe('runAgent + tool filesystem nyata', () => {
  it('membaca, memperbaiki bug multi-file, dan membuat file lewat loop agent', async () => {
    const adapter = new ScriptedAdapter([
      {
        events: [
          { type: 'message_start', model: 'mock-model' },
          { type: 'tool_call_start', id: 'call-1', name: 'read_file' },
          {
            type: 'tool_call_end',
            id: 'call-1',
            name: 'read_file',
            arguments: JSON.stringify({ path: 'src/calculator.ts' }),
            parsedArguments: null,
          },
          { type: 'tool_call_start', id: 'call-2', name: 'edit_file' },
          {
            type: 'tool_call_end',
            id: 'call-2',
            name: 'edit_file',
            arguments: JSON.stringify({
              path: 'src/calculator.ts',
              oldText: 'return left - right;',
              newText: 'return left + right;',
            }),
            parsedArguments: null,
          },
          { type: 'tool_call_start', id: 'call-3', name: 'create_file' },
          {
            type: 'tool_call_end',
            id: 'call-3',
            name: 'create_file',
            arguments: JSON.stringify({
              path: 'src/notes.md',
              content: '# Catatan\nBug add() diperbaiki.\n',
            }),
            parsedArguments: null,
          },
          { type: 'message_end', stopReason: 'tool_calls' },
        ],
      },
      textTurn('Selesai: bug diperbaiki dan catatan dibuat.'),
    ]);

    const { events, session } = await runProjectAgent(adapter);
    const completed = events.at(-1);

    expect(completed?.type).toBe('completed');
    if (completed?.type === 'completed') {
      expect(completed.stopReason).toBe('completed');
      expect(completed.iterations).toBe(2);
    }

    const calculator = await readFile(path.join(project, 'src', 'calculator.ts'), 'utf8');
    expect(calculator).toContain('return left + right;');
    expect(await readFile(path.join(project, 'src', 'notes.md'), 'utf8')).toContain(
      'Bug add() diperbaiki.',
    );

    const toolResults = results(events);
    expect(toolResults).toHaveLength(3);
    expect(toolResults.every((entry) => entry.result.ok)).toBe(true);

    const output = toolResults.map((entry) => entry.result.output).join('\n');
    expect(output).toContain('--- a/src/calculator.ts');
    expect(output).toContain('Dibuat: src/notes.md');

    const backupRuns = await readdir(path.join(project, '.velanawa', 'backups'));
    expect(backupRuns.length).toBeGreaterThan(0);
    expect(session.events().filter((event) => event.type === 'tool_result')).toHaveLength(3);
  });

  it('tidak membocorkan file sensitif meski model memintanya', async () => {
    const secret = 'TOKEN-YANG-TIDAK-BOLEH-BOCOR';
    await writeFile(
      path.join(project, 'credentials.json'),
      JSON.stringify({ token: secret }),
      'utf8',
    );

    const adapter = new ScriptedAdapter([
      toolCall('call-1', 'read_file', { path: 'credentials.json' }),
      textTurn('File tersebut tidak bisa dibaca.'),
    ]);

    const { events } = await runProjectAgent(adapter);
    const toolResults = results(events);

    expect(toolResults).toHaveLength(1);
    expect(toolResults[0]?.result.ok).toBe(false);
    expect(toolResults[0]?.result.output).not.toContain(secret);
    expect(JSON.stringify(events)).not.toContain(secret);
    expect(events.at(-1)?.type).toBe('completed');
  });

  it('menghapus file hanya setelah approval dan menyimpan backup', async () => {
    await writeFile(path.join(project, 'hapus.txt'), 'isi penting', 'utf8');

    const adapter = new ScriptedAdapter([
      toolCall('call-1', 'delete_file', { path: 'hapus.txt' }),
      textTurn('File dihapus.'),
    ]);

    const { events } = await runProjectAgent(adapter, { approve: () => true });
    const toolResults = results(events);

    expect(toolResults[0]?.result.ok).toBe(true);
    expect(toolResults[0]?.result.output).toContain('backup:');
    await expect(readFile(path.join(project, 'hapus.txt'), 'utf8')).rejects.toThrow();
  });

  it('menelusuri project dengan list_files dan search_text sebelum menyimpulkan', async () => {
    const adapter = new ScriptedAdapter([
      {
        events: [
          { type: 'message_start', model: 'mock-model' },
          { type: 'tool_call_start', id: 'call-1', name: 'list_files' },
          {
            type: 'tool_call_end',
            id: 'call-1',
            name: 'list_files',
            arguments: JSON.stringify({ path: 'src' }),
            parsedArguments: null,
          },
          { type: 'tool_call_start', id: 'call-2', name: 'search_text' },
          {
            type: 'tool_call_end',
            id: 'call-2',
            name: 'search_text',
            arguments: JSON.stringify({ query: 'left - right', include: '*.ts' }),
            parsedArguments: null,
          },
          { type: 'message_end', stopReason: 'tool_calls' },
        ],
      },
      textTurn('Saya menemukan bug di src/calculator.ts.'),
    ]);

    const { events } = await runProjectAgent(adapter);
    const toolResults = results(events);

    expect(toolResults).toHaveLength(2);
    expect(toolResults.every((entry) => entry.result.ok)).toBe(true);
    expect(toolResults[0]?.result.output).toContain('f ');
    expect(toolResults[0]?.result.output).toContain('calculator.ts');
    expect(toolResults[1]?.result.output).toContain('src/calculator.ts:2');
    expect(toolResults[1]?.result.output).toContain('left - right');
  });
});
