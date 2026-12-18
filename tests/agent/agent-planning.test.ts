// © 2026 Velanawa · Dibuat oleh Xavier · All Rights Reserved · VLNW-XVR-20261214

import { execFileSync } from 'node:child_process';
import { cp, mkdtemp, readFile, rm } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

import { afterEach, beforeEach, describe, expect, it } from 'vitest';

import { runAgent } from '../../src/agent/loop.js';
import { SessionLog } from '../../src/agent/session.js';
import { ToolRegistry } from '../../src/agent/tools.js';
import type { AgentEvent } from '../../src/agent/types.js';
import { createFilesystemTools } from '../../src/tools/filesystem.js';
import { createGitTools } from '../../src/tools/git.js';
import { createPlannerTools, Planner } from '../../src/tools/planner.js';
import { createShellTools } from '../../src/tools/shell.js';
import { makeContext, makeProvider } from '../provider/fixtures.js';
import { ScriptedAdapter, type ScriptedResponse } from '../support/scripted-adapter.js';

const fixtureRoot = fileURLToPath(new URL('../fixtures/sample-project/', import.meta.url));

let project = '';

beforeEach(async () => {
  const root = await mkdtemp(path.join(tmpdir(), 'velanawa-agent-planning-'));
  project = path.join(root, 'project');
  await cp(fixtureRoot, project, { recursive: true });
  execFileSync('git', ['init', '-b', 'main'], { cwd: project, stdio: 'ignore' });
  execFileSync('git', ['config', 'user.email', 'test@velanawa.local'], {
    cwd: project,
    stdio: 'ignore',
  });
  execFileSync('git', ['config', 'user.name', 'Velanawa Test'], { cwd: project, stdio: 'ignore' });
  execFileSync('git', ['config', 'commit.gpgsign', 'false'], { cwd: project, stdio: 'ignore' });
  execFileSync('git', ['add', '.'], { cwd: project, stdio: 'ignore' });
  execFileSync('git', ['commit', '-m', 'fixture awal'], { cwd: project, stdio: 'ignore' });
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

function toolResults(
  events: readonly AgentEvent[],
): Extract<AgentEvent, { type: 'tool_result' }>[] {
  return events.filter(
    (event): event is Extract<AgentEvent, { type: 'tool_result' }> => event.type === 'tool_result',
  );
}

describe('runAgent — alur planning, perubahan, verifikasi, laporan akhir', () => {
  it('agent membuat rencana, mengubah project, menjalankan verifikasi, dan melaporkan hasil aktual', async () => {
    const registry = new ToolRegistry();
    registry.registerAll(await createFilesystemTools({ workspaceRoot: project, backups: false }));
    registry.registerAll(await createShellTools({ workspaceRoot: project }));
    registry.registerAll(await createGitTools({ workspaceRoot: project }));
    const planner = new Planner();
    registry.registerAll(createPlannerTools({ planner }));

    const adapter = new ScriptedAdapter([
      toolCall('c1', 'plan_create', {
        goal: 'perbaiki add() di calculator.ts',
        tasks: [
          { id: 'fix', title: 'perbaiki operator add()' },
          { id: 'verify', title: 'verifikasi hasil' },
        ],
      }),
      toolCall('c2', 'git_status', {}),
      toolCall('c3', 'plan_update', { id: 'fix', status: 'in_progress' }),
      toolCall('c4', 'edit_file', {
        path: 'src/calculator.ts',
        oldText: 'return left - right; // BUG: seharusnya menambah',
        newText: 'return left + right;',
      }),
      toolCall('c5', 'run_shell', {
        command: 'node',
        args: [
          '-e',
          "const fs=require('fs');const s=fs.readFileSync('src/calculator.ts','utf8');if(!s.includes('left + right'))process.exit(1);console.log('calculator ok')",
        ],
      }),
      toolCall('c6', 'verify_record', {
        taskId: 'fix',
        command: 'node -e "cek src/calculator.ts"',
        exitCode: 0,
        ok: true,
        summary: 'calculator ok',
      }),
      toolCall('c7', 'plan_update', {
        id: 'fix',
        status: 'completed',
        evidence: 'src/calculator.ts diubah; verifikasi exit 0',
      }),
      toolCall('c8', 'plan_update', {
        id: 'verify',
        status: 'completed',
        evidence: 'verify_record v1: run_shell exit 0, output "calculator ok"',
      }),
      toolCall('c9', 'final_report', { summary: 'bug add() diperbaiki dan diverifikasi' }),
      textTurn('Perbaikan selesai dan terverifikasi.'),
    ]);

    const events = await collect(
      runAgent('perbaiki bug kalkulator', {
        adapter,
        adapterContext: makeContext(makeProvider({})),
        model: 'mock-model',
        tools: registry,
        workspace: project,
        session: new SessionLog(),
        retryDelay: () => Promise.resolve(),
        approve: () => true,
        budget: { maxIterations: 20 },
      }),
    );

    const results = toolResults(events);
    expect(results.map((entry) => entry.result.name)).toEqual([
      'plan_create',
      'git_status',
      'plan_update',
      'edit_file',
      'run_shell',
      'verify_record',
      'plan_update',
      'plan_update',
      'final_report',
    ]);
    expect(results.every((entry) => entry.result.ok)).toBe(true);

    // File project benar-benar berubah.
    expect(await readFile(path.join(project, 'src', 'calculator.ts'), 'utf8')).toContain(
      'return left + right;',
    );

    // git_status melihat perubahan setelah edit.
    expect(results[1]?.result.output).toContain('## main');
    expect(results[4]?.result.output).toContain('calculator ok');

    // Laporan akhir memuat hasil nyata (bukan klaim kosong).
    const report = results[8]?.result.output ?? '';
    expect(report).toContain('# Laporan akhir');
    expect(report).toContain('bug add() diperbaiki dan diverifikasi');
    expect(report).toContain('src/calculator.ts diubah; verifikasi exit 0');
    expect(report).toContain('`node -e "cek src/calculator.ts"` → exit 0 (ok)');
    expect(report).not.toContain('Peringatan');

    // Pesan terakhir ke model membawa laporan tersebut.
    const final = adapter.requests.at(-1);
    const lastMessage = final?.messages.at(-1);
    expect(lastMessage?.content).toContain('Laporan akhir');
    expect(lastMessage?.content).toContain('bug add() diperbaiki dan diverifikasi');
    expect(lastMessage?.content).toContain('src/calculator.ts diubah; verifikasi exit 0');

    // Rencana planner konsisten dengan yang dijalankan.
    expect(planner.plan?.tasks.every((task) => task.status === 'completed')).toBe(true);
    expect(planner.plan?.verifications).toHaveLength(1);

    const completed = events.at(-1);
    expect(completed?.type).toBe('completed');
    if (completed?.type === 'completed') {
      expect(completed.stopReason).toBe('completed');
      expect(completed.text).toContain('Perbaikan selesai');
    }
  });

  it('agent tidak bisa menandai task selesai tanpa bukti lewat tool', async () => {
    const registry = new ToolRegistry();
    registry.registerAll(createPlannerTools({ planner: new Planner() }));

    const adapter = new ScriptedAdapter([
      toolCall('c1', 'plan_create', { goal: 'x', tasks: ['satu'] }),
      toolCall('c2', 'plan_update', { id: 't1', status: 'completed' }),
      textTurn('selesai'),
    ]);

    const events = await collect(
      runAgent('kerjakan', {
        adapter,
        adapterContext: makeContext(makeProvider({})),
        model: 'mock-model',
        tools: registry,
        workspace: project,
        projectInstructions: false,
        retryDelay: () => Promise.resolve(),
      }),
    );

    const results = toolResults(events);
    expect(results[1]?.result.ok).toBe(false);
    expect(results[1]?.result.output).toMatch(/evidence|bukti/i);
  });
});
