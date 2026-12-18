// © 2026 Velanawa · Dibuat oleh Xavier · All Rights Reserved · VLNW-XVR-20261214

import { describe, expect, it } from 'vitest';

import { parseAgentBudget } from '../../src/agent/schema.js';
import {
  createSubagentTool,
  DEFAULT_SUBAGENT_LIMITS,
  restrictToolsForProfile,
  runSubagent,
  subagentProfile,
  SUBAGENT_PROFILES,
  SUBAGENT_TOOL_NAME,
} from '../../src/agent/subagent.js';
import { ToolRegistry } from '../../src/agent/tools.js';
import type { ToolDefinition, ToolExecutionContext } from '../../src/agent/types.js';
import type { AdapterContext, ProviderConfig } from '../../src/provider/types.js';
import { ScriptedAdapter } from '../support/scripted-adapter.js';

const config: ProviderConfig = {
  id: 'mock',
  name: 'Mock',
  protocol: 'openai-chat',
  baseUrl: 'https://example.test/v1',
  apiKeyRef: 'env:TEST_KEY',
  headers: {},
  timeoutMs: 30_000,
  models: [{ id: 'model-a' }],
  enabled: true,
  allowInsecureHttp: false,
  allowPrivateNetwork: false,
};

const adapterContext: AdapterContext = { config, apiKey: 'test-key' };

function toolContext(): ToolExecutionContext {
  return {
    workspace: process.cwd(),
    signal: new AbortController().signal,
    budget: parseAgentBudget({}),
  };
}

describe('subagent profile', () => {
  it('menyediakan allowlist per profil', () => {
    for (const profile of SUBAGENT_PROFILES) {
      const allowlist = subagentProfile(profile);
      expect(allowlist.length).toBeGreaterThan(0);
      expect(allowlist).not.toContain(SUBAGENT_TOOL_NAME);
    }
  });

  it('explorer hanya read-only, editor boleh menulis', () => {
    expect(subagentProfile('explorer')).not.toContain('create_file');
    expect(subagentProfile('editor')).toContain('create_file');
  });
});

describe('runSubagent', () => {
  it('mengembalikan envelope JSON sesuai schema output', async () => {
    const adapter = new ScriptedAdapter([
      {
        events: [
          { type: 'message_start', model: 'model-a' },
          { type: 'text_delta', text: 'isi ringkasan' },
          { type: 'message_end', stopReason: 'stop' },
        ],
      },
    ]);

    const outcome = await runSubagent(
      { profile: 'explorer', objective: 'cari fungsi login' },
      toolContext(),
      { adapter, adapterContext, model: 'model-a' },
    );

    const parsed = JSON.parse(outcome.output) as Record<string, unknown>;
    expect(parsed.goal).toBe('cari fungsi login');
    expect(parsed.summary).toBe('isi ringkasan');
    expect(Array.isArray(parsed.files)).toBe(true);
    expect(typeof parsed.tests).toBe('string');
  });

  it('menolak objective kosong', async () => {
    const adapter = new ScriptedAdapter([]);
    const outcome = await runSubagent({ profile: 'explorer', objective: '' }, toolContext(), {
      adapter,
      adapterContext,
      model: 'model-a',
    });

    expect(outcome.isError).toBe(true);
    expect(adapter.calls).toBe(0);
  });

  it('memakai batas iterasi subagent yang lebih kecil', async () => {
    const adapter = new ScriptedAdapter([
      {
        events: [
          {
            type: 'tool_call_end',
            id: 'call_1',
            name: 'list_files',
            arguments: '{}',
            parsedArguments: {},
          },
          { type: 'message_end', stopReason: 'tool_calls' },
        ],
      },
    ]);

    // Tanpa tool nyata di registry, subagent tetap berhenti sendiri; yang
    // penting adalah budget tidak melebihi DEFAULT_SUBAGENT_LIMITS.
    const outcome = await runSubagent(
      { profile: 'explorer', objective: 'lihat file' },
      toolContext(),
      { adapter, adapterContext, model: 'model-a' },
    );

    expect(typeof outcome.output).toBe('string');
    expect(DEFAULT_SUBAGENT_LIMITS.maxIterations).toBeLessThan(8);
  });
});

describe('restrictToolsForProfile', () => {
  function fakeTool(name: string): ToolDefinition {
    return {
      name,
      description: `tool ${name}`,
      inputSchema: { type: 'object' },
      permission: 'read',
      execute: () => Promise.resolve({ output: 'ok' }),
    };
  }

  it('hanya meneruskan tool yang ada di allowlist profil', () => {
    const parent = new ToolRegistry();
    parent.register(fakeTool('read_file'));
    parent.register(fakeTool('create_file'));
    parent.register(fakeTool('run_shell'));
    parent.register(fakeTool(SUBAGENT_TOOL_NAME));

    const explorer = restrictToolsForProfile(parent, 'explorer');
    expect(explorer.list().map((tool) => tool.name)).toEqual(['read_file']);
    expect(explorer.get('run_shell')).toBeUndefined();

    const editor = restrictToolsForProfile(parent, 'editor');
    expect(
      editor
        .list()
        .map((tool) => tool.name)
        .sort(),
    ).toEqual(['create_file', 'read_file']);
    // Subagent tidak pernah bisa memanggil subagent (tidak rekursif).
    expect(editor.get(SUBAGENT_TOOL_NAME)).toBeUndefined();
  });

  it('menghasilkan registry kosong tanpa parent', () => {
    expect(restrictToolsForProfile(undefined, 'editor').size).toBe(0);
  });
});

describe('createSubagentTool', () => {
  it('mendaftarkan tool dengan permission read dan schema valid', () => {
    const adapter = new ScriptedAdapter([]);
    const tool = createSubagentTool({ adapter, adapterContext, model: 'model-a' });

    expect(tool.name).toBe(SUBAGENT_TOOL_NAME);
    expect(tool.permission).toBe('read');
    expect(tool.inputSchema).toMatchObject({ type: 'object' });
  });

  it('menolak profile yang tidak dikenal lewat execute', async () => {
    const adapter = new ScriptedAdapter([]);
    const tool = createSubagentTool({ adapter, adapterContext, model: 'model-a' });

    const outcome = await tool.execute({ profile: 'hacker', objective: 'x' }, toolContext());

    expect(outcome.isError).toBe(true);
    expect(adapter.calls).toBe(0);
  });
});
