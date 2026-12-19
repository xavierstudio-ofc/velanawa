// © 2026 Velanawa · Dibuat oleh Xavier · MIT License · VLNW-XVR-20261214

import { describe, expect, it } from 'vitest';

import { ToolRegistry } from '../../src/agent/tools.js';
import { detectVsCode, registerEditorTools } from '../../src/tools/editor.js';

const context = {
  workspace: process.cwd(),
  signal: new AbortController().signal,
  budget: {} as never,
};

describe('detectVsCode', () => {
  it('mengenali TERM_PROGRAM=vscode', () => {
    expect(detectVsCode({ TERM_PROGRAM: 'vscode' })).toBe(true);
    expect(detectVsCode({ TERM_PROGRAM: 'VSCODE' })).toBe(true);
  });

  it('mengenali variabel VSCODE_*', () => {
    expect(detectVsCode({ VSCODE_IPC_HOOK_CLI: '/tmp/sock' })).toBe(true);
  });

  it('menolak terminal lain', () => {
    expect(detectVsCode({ TERM_PROGRAM: 'WindowsTerminal' })).toBe(false);
    expect(detectVsCode({})).toBe(false);
  });
});

describe('open_in_vscode', () => {
  it('tidak dijalankan di luar terminal VS Code', async () => {
    const registry = new ToolRegistry();
    registerEditorTools(registry, { workspaceRoot: process.cwd(), env: {} });

    const tool = registry.get('open_in_vscode');
    expect(tool?.permission).toBe('shell');

    const result = await tool?.execute({ path: 'README.md' }, context);
    expect(result?.isError).toBe(true);
    expect(result?.output).toContain('tidak berjalan di terminal VS Code');
  });

  it('menolak path di luar workspace sebelum menyentuh proses', async () => {
    const registry = new ToolRegistry();
    registerEditorTools(registry, {
      workspaceRoot: process.cwd(),
      env: { TERM_PROGRAM: 'vscode' },
    });

    const tool = registry.get('open_in_vscode');
    const outside = await tool?.execute({ path: '../../luar.txt' }, context);
    expect(outside?.isError).toBe(true);
    expect(outside?.output).toContain('harus berada di dalam workspace');

    const absolute = await tool?.execute({ path: '/etc/passwd' }, context);
    expect(absolute?.isError).toBe(true);

    const drive = await tool?.execute({ path: 'C:\\Windows\\win.ini' }, context);
    expect(drive?.isError).toBe(true);
  });

  it('menolak path kosong', async () => {
    const registry = new ToolRegistry();
    registerEditorTools(registry, {
      workspaceRoot: process.cwd(),
      env: { TERM_PROGRAM: 'vscode' },
    });

    const result = await registry.get('open_in_vscode')?.execute({ path: '  ' }, context);
    expect(result?.isError).toBe(true);
  });
});
