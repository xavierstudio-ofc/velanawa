// © 2026 Velanawa · Dibuat oleh Xavier · All Rights Reserved · VLNW-XVR-20261214

import { mkdir, mkdtemp, readFile, rm, stat, symlink, writeFile } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import path from 'node:path';

import { afterEach, beforeEach, describe, expect, it } from 'vitest';

import { ToolCoordinator } from '../../src/agent/coordinator.js';
import { PolicyEngine } from '../../src/agent/policy.js';
import { parseAgentBudget } from '../../src/agent/schema.js';
import { ToolRegistry } from '../../src/agent/tools.js';
import { DEFAULT_AGENT_BUDGET, type ToolDefinition } from '../../src/agent/types.js';
import {
  createFilesystemTools,
  restoreOriginalFiles,
  type FilesystemToolOptions,
} from '../../src/tools/filesystem.js';

let root = '';
let tools: readonly ToolDefinition[];

interface RunResult {
  readonly ok: boolean;
  readonly output: string;
}

beforeEach(async () => {
  root = await mkdtemp(path.join(tmpdir(), 'velanawa-fs-'));
  tools = await createFilesystemTools({ workspaceRoot: root });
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

function makeTools(
  options: Omit<FilesystemToolOptions, 'workspaceRoot'> = {},
): Promise<readonly ToolDefinition[]> {
  return createFilesystemTools({ workspaceRoot: root, ...options });
}

const SIGNAL = new AbortController().signal;

async function run(toolName: string, input: Readonly<Record<string, unknown>>): Promise<RunResult> {
  const outcome = await byName(toolName).execute(input, {
    workspace: root,
    signal: SIGNAL,
    budget: DEFAULT_AGENT_BUDGET,
  });

  const result: RunResult = { ok: outcome.isError !== true, output: outcome.output };
  return result;
}

async function create(relative: string, content: string): Promise<void> {
  const full = path.join(root, ...relative.split('/'));
  await mkdir(path.dirname(full), { recursive: true });
  await writeFile(full, content, 'utf8');
}

async function read(relative: string): Promise<string> {
  return readFile(path.join(root, ...relative.split('/')), 'utf8');
}

async function expectError(
  name: string,
  input: Readonly<Record<string, unknown>>,
  pattern: RegExp,
): Promise<RunResult> {
  const result = await run(name, input);
  expect(result.ok).toBe(false);
  expect(result.output).toMatch(pattern);
  return result;
}

/** Koordinator khusus untuk menguji enforce policy + approval. */
async function executeViaCoordinator(
  call: { readonly name: string; readonly arguments: string },
  approve?: (request: { readonly toolName: string }) => boolean | Promise<boolean>,
): Promise<{ readonly ok: boolean; readonly code?: string; readonly output: string }> {
  const registry = new ToolRegistry();
  registry.registerAll(await createFilesystemTools({ workspaceRoot: root }));

  const coordinator = new ToolCoordinator({
    tools: registry,
    policy: new PolicyEngine(),
    budget: parseAgentBudget({}),
    workspace: root,
    ...(approve === undefined ? {} : { approve }),
  });

  const result = await coordinator.execute(
    { id: 'call-1', name: call.name, arguments: call.arguments },
    SIGNAL,
  );

  return {
    ok: result.ok,
    output: result.output,
    ...(result.error === undefined ? {} : { code: result.error.code }),
  };
}

describe('tool registry filesystem', () => {
  it('mendaftarkan ketujuh tool dengan permission benar', () => {
    const names = tools.map((tool) => tool.name);
    expect(names).toEqual(
      expect.arrayContaining([
        'list_files',
        'read_file',
        'search_text',
        'create_file',
        'edit_file',
        'apply_patch',
        'delete_file',
      ]),
    );

    expect(byName('list_files').permission).toBe('read');
    expect(byName('read_file').permission).toBe('read');
    expect(byName('search_text').permission).toBe('read');
    expect(byName('create_file').permission).toBe('create');
    expect(byName('edit_file').permission).toBe('edit');
    expect(byName('apply_patch').permission).toBe('edit');
    expect(byName('delete_file').permission).toBe('delete');
  });
});

describe('list_files', () => {
  it('mendaftar file dan mengabaikan direktori build/node_modules/menyembunyikan dotfile', async () => {
    await create('src/a.ts', 'a');
    await create('src/b.ts', 'bb');
    await create('docs/readme.md', 'd');
    await create('node_modules/x/y.js', 'x');
    await create('dist/out.js', 'dist');
    await create('.hidden', 'h');

    const result = await run('list_files', {});

    expect(result.ok).toBe(true);
    expect(result.output).toContain('src/a.ts');
    expect(result.output).toContain('src/b.ts');
    expect(result.output).toContain('docs/readme.md');
    expect(result.output).not.toContain('node_modules');
    expect(result.output).not.toContain('dist/out.js');
    expect(result.output).not.toContain('.hidden');
    expect(result.output).not.toContain('.velanawa');
  });

  it('menampilkan file tersembunyi bila diminta', async () => {
    await create('.hidden', 'h');
    const result = await run('list_files', { includeHidden: true });
    expect(result.output).toContain('.hidden');
  });

  it('memotong listing sesuai batas dan memberitahunya', async () => {
    const limited = await makeTools({ limits: { maxListEntries: 2 } });
    for (let index = 0; index < 5; index += 1) {
      await create(`f${index}.txt`, 'x');
    }

    const outcome = await limited
      .find((tool) => tool.name === 'list_files')
      ?.execute({}, { workspace: root, signal: SIGNAL, budget: DEFAULT_AGENT_BUDGET });

    expect(outcome?.output).toContain('# terpotong: ya');
  });

  it('menolak path absolut dan traversal', async () => {
    await expectError('list_files', { path: '/etc' }, /absolut|traversal/i);
    await expectError('list_files', { path: '../luar' }, /traversal|keluar/i);
  });
});

describe('read_file', () => {
  it('membaca isi file teks dengan header', async () => {
    await create('src/a.ts', 'halo dunia\ndua');
    const result = await run('read_file', { path: 'src/a.ts' });

    expect(result.ok).toBe(true);
    expect(result.output).toContain('# read_file: src/a.ts');
    expect(result.output).toContain('halo dunia');
    expect(result.output).toContain('dua');
  });

  it('menolak file sensitif dan tidak membocorkan isinya', async () => {
    await create('.env', 'SUPER_SECRET_VALUE=1');
    await create('id_rsa', 'PRIVATE-KEY-MATERIAL');

    const result = await run('read_file', { path: '.env' });
    expect(result.ok).toBe(false);
    expect(result.output).toMatch(/sensitif/i);
    expect(result.output).not.toContain('SUPER_SECRET_VALUE');

    await expectError('read_file', { path: 'id_rsa' }, /sensitif/i);
  });

  it('mengizinkan template env non-secret', async () => {
    await create('.env.example', 'KEY=example');
    const result = await run('read_file', { path: '.env.example' });
    expect(result.ok).toBe(true);
    expect(result.output).toContain('example');
  });

  it('menolak file biner', async () => {
    await writeFile(path.join(root, 'bin.dat'), Buffer.from([0, 1, 2, 0, 3]));
    await expectError('read_file', { path: 'bin.dat' }, /biner/i);
  });

  it('memotong file besar dan menandainya', async () => {
    const limited = await makeTools({ limits: { maxReadBytes: 24 } });
    await create('besar.txt', 'x'.repeat(200));

    const result = await limited
      .find((tool) => tool.name === 'read_file')
      ?.execute(
        { path: 'besar.txt' },
        { workspace: root, signal: SIGNAL, budget: DEFAULT_AGENT_BUDGET },
      );

    expect(result?.output).toContain('ditampilkan');
    expect(result?.output).toContain('200 byte');
  });

  it('menolak symlink yang keluar workspace', async (context) => {
    const outside = await mkdtemp(path.join(tmpdir(), 'velanawa-outside-'));
    await writeFile(path.join(outside, 'secret.txt'), 'RAHASIA');

    try {
      await symlink(
        outside,
        path.join(root, 'escape'),
        process.platform === 'win32' ? 'junction' : 'dir',
      );
    } catch {
      await rm(outside, { recursive: true, force: true });
      context.skip();
      return;
    }

    const result = await run('read_file', { path: 'escape/secret.txt' });
    await rm(outside, { recursive: true, force: true });

    expect(result.ok).toBe(false);
    expect(result.output).not.toContain('RAHASIA');
  });
});

describe('search_text', () => {
  it('mencari teks literal dan melewatkan direktori binaan serta file sensitif', async () => {
    await create('src/a.ts', 'const x = 1;\nconst needle = 2;\n');
    await create('src/b.js', 'needle di sini\n');
    await create('node_modules/x.js', 'needle palsu\n');
    await create('credentials.json', '{"token":"needle rahasia"}');

    const result = await run('search_text', { query: 'needle' });

    expect(result.output).toContain('src/a.ts:2');
    expect(result.output).toContain('src/b.js:1');
    expect(result.output).not.toContain('node_modules');
    expect(result.output).not.toContain('credentials.json');
    expect(result.output).not.toContain('needle rahasia');
  });

  it('menghormati case sensitive dan glob include', async () => {
    await create('src/a.ts', 'NEEDLE besar\n');
    await create('src/b.js', 'needle kecil\n');

    const insensitive = await run('search_text', { query: 'NEEDLE' });
    expect(insensitive.output).toContain('src/a.ts');
    expect(insensitive.output).toContain('src/b.js');

    const sensitive = await run('search_text', { query: 'NEEDLE', caseSensitive: true });
    expect(sensitive.output).toContain('src/a.ts:');
    expect(sensitive.output).not.toContain('src/b.js');

    const filtered = await run('search_text', { query: 'needle', include: '*.ts' });
    expect(filtered.output).toContain('src/a.ts');
    expect(filtered.output).not.toContain('src/b.js');
  });

  it('membatasi hasil dan melaporkan file besar yang dilewati', async () => {
    for (let index = 0; index < 8; index += 1) {
      await create(`f${index}.ts`, `needle hasil ${index}\n`);
    }

    const limited = await makeTools({ limits: { maxSearchResults: 3 } });
    const outcome = await limited
      .find((tool) => tool.name === 'search_text')
      ?.execute(
        { query: 'needle' },
        { workspace: root, signal: SIGNAL, budget: DEFAULT_AGENT_BUDGET },
      );

    expect(outcome?.output).toContain('3 hasil');
    expect(outcome?.output).toContain('dibatasi');
  });

  it('menolak traversal pada path awal', async () => {
    await expectError('search_text', { query: 'x', path: '../luar' }, /traversal|keluar/i);
  });
});

describe('create_file', () => {
  it('membuat file dengan parent dan menghasilkan diff', async () => {
    const result = await run('create_file', {
      path: 'src/new/notes.txt',
      content: 'halo\nbaris kedua\n',
    });

    expect(result.ok).toBe(true);
    expect(result.output).toContain('Dibuat: src/new/notes.txt');
    expect(result.output).toContain('--- /dev/null');
    expect(result.output).toContain('+halo');
    expect(await read('src/new/notes.txt')).toBe('halo\nbaris kedua\n');
  });

  it('menolak membuat file yang sudah ada', async () => {
    await create('a.txt', 'ada');
    await expectError('create_file', { path: 'a.txt', content: 'baru' }, /sudah ada/i);
  });

  it('menolak file sensitif walaupun isinya dibuat model', async () => {
    await expectError('create_file', { path: '.env', content: 'SECRET=1' }, /sensitif/i);
  });

  it('menolak konten melebihi batas ukuran', async () => {
    const limited = await makeTools({ limits: { maxWriteBytes: 10 } });
    const outcome = await limited
      .find((tool) => tool.name === 'create_file')
      ?.execute(
        { path: 'a.txt', content: 'x'.repeat(100) },
        { workspace: root, signal: SIGNAL, budget: DEFAULT_AGENT_BUDGET },
      );

    expect(outcome?.isError).toBe(true);
    expect(outcome?.output).toMatch(/melebihi batas/i);
  });

  it('menolak createParents=false bila parent tidak ada', async () => {
    await expectError(
      'create_file',
      { path: 'src/x/a.txt', content: 'x', createParents: false },
      /parent/i,
    );
  });

  it('mendukung nama file dengan Unicode dan spasi', async () => {
    const name = 'catatan ünïcode — 你好.txt';
    const result = await run('create_file', { path: name, content: 'konten unik' });
    expect(result.ok).toBe(true);
    expect(await read(name)).toBe('konten unik');
  });

  it('menormalkan pemisah backslash ala Windows', async () => {
    const result = await run('create_file', {
      path: 'src\\win.ts',
      content: 'export const x = 1;',
    });
    expect(result.ok).toBe(true);
    expect(await read('src/win.ts')).toBe('export const x = 1;');
  });
});

describe('edit_file', () => {
  it('mengganti konteks, menghasilkan diff, dan menyimpan backup', async () => {
    await create('src/calc.ts', 'function add(a, b) {\n  return a - b; // BUG\n}\n');

    const result = await run('edit_file', {
      path: 'src/calc.ts',
      oldText: 'return a - b;',
      newText: 'return a + b;',
    });

    expect(result.ok).toBe(true);
    expect(result.output).toContain('Diubah: src/calc.ts');
    expect(result.output).toMatch(/^-.*return a - b;/m);
    expect(result.output).toMatch(/^\+.*return a \+ b;/m);
    expect(await read('src/calc.ts')).toContain('return a + b;');

    const backupMatch = result.output.match(/Backup: ([^\s)]+)/);
    expect(backupMatch?.[1]).toBeDefined();
    const backupContent = await readFile(path.join(root, ...backupMatch![1]!.split('/')), 'utf8');
    expect(backupContent).toContain('return a - b;');
  });

  it('menolak konteks ambigu tanpa replaceAll dan tidak mengubah file', async () => {
    await create('a.txt', 'x x');

    await expectError('edit_file', { path: 'a.txt', oldText: 'x', newText: 'y' }, /muncul 2 kali/i);
    expect(await read('a.txt')).toBe('x x');
  });

  it('replaceAll mengganti semua kemunculan', async () => {
    await create('a.txt', 'x x x');
    const result = await run('edit_file', {
      path: 'a.txt',
      oldText: 'x',
      newText: 'y',
      replaceAll: true,
    });

    expect(result.ok).toBe(true);
    expect(await read('a.txt')).toBe('y y y');
  });

  it('menolak konteks yang tidak cocok tanpa perubahan', async () => {
    await create('a.txt', 'asli');
    await expectError(
      'edit_file',
      { path: 'a.txt', oldText: 'tidak ada', newText: 'ganti' },
      /tidak ditemukan/i,
    );
    expect(await read('a.txt')).toBe('asli');
  });

  it('menolak mengedit file sensitif', async () => {
    await create('.env', 'A=1');
    await expectError('edit_file', { path: '.env', oldText: 'A=1', newText: 'A=2' }, /sensitif/i);
  });

  it('menolak edit melalui symlink', async (context) => {
    await create('asli.txt', 'asli');

    try {
      await symlink(path.join(root, 'asli.txt'), path.join(root, 'alias.txt'), 'file');
    } catch {
      context.skip();
      return;
    }

    await expectError(
      'edit_file',
      { path: 'alias.txt', oldText: 'asli', newText: 'ganti' },
      /symlink/i,
    );
    expect(await read('asli.txt')).toBe('asli');
  });
});

describe('apply_patch', () => {
  it('menerapkan beberapa patch multi-file sekaligus', async () => {
    await create('a.txt', 'satu\ndua\n');
    await create('b.txt', 'tiga\n');

    const result = await run('apply_patch', {
      patches: [
        { path: 'a.txt', oldText: 'dua', newText: 'DUA' },
        { path: 'b.txt', oldText: 'tiga', newText: 'TIGA' },
      ],
    });

    expect(result.ok).toBe(true);
    expect(result.output).toContain('Patch diterapkan: 2 file');
    expect(result.output).toContain('--- a/a.txt');
    expect(result.output).toContain('--- a/b.txt');
    expect(await read('a.txt')).toBe('satu\nDUA\n');
    expect(await read('b.txt')).toBe('TIGA\n');

    expect(result.output.match(/backup: \.velanawa\//g)).toHaveLength(2);
  });

  it('tidak menulis apa pun bila satu konteks gagal', async () => {
    await create('a.txt', 'asli-a');
    await create('b.txt', 'asli-b');

    const result = await run('apply_patch', {
      patches: [
        { path: 'a.txt', oldText: 'asli-a', newText: 'baru-a' },
        { path: 'b.txt', oldText: 'tidak-ada', newText: 'baru-b' },
      ],
    });

    expect(result.ok).toBe(false);
    expect(result.output).toMatch(/tidak ditemukan/i);
    expect(await read('a.txt')).toBe('asli-a');
    expect(await read('b.txt')).toBe('asli-b');
  });

  it('dryRun tidak menulis dan melaporkan rencana', async () => {
    await create('a.txt', 'asli');
    const result = await run('apply_patch', {
      patches: [{ path: 'a.txt', oldText: 'asli', newText: 'baru' }],
      dryRun: true,
    });

    expect(result.ok).toBe(true);
    expect(result.output).toContain('Dry run');
    expect(await read('a.txt')).toBe('asli');
  });

  it('menggabungkan patch berurutan pada file yang sama', async () => {
    await create('a.txt', 'nilai awal');
    const result = await run('apply_patch', {
      patches: [
        { path: 'a.txt', oldText: 'awal', newText: 'tengah' },
        { path: 'a.txt', oldText: 'tengah', newText: 'akhir' },
      ],
    });

    expect(result.ok).toBe(true);
    expect(await read('a.txt')).toBe('nilai akhir');
  });

  it('menolak jumlah patch berlebih', async () => {
    const limited = await makeTools({ limits: { maxPatchFiles: 2 } });
    const patches = [
      { path: '1.txt', oldText: 'a', newText: 'b' },
      { path: '2.txt', oldText: 'a', newText: 'b' },
      { path: '3.txt', oldText: 'a', newText: 'b' },
    ];

    const outcome = await limited
      .find((tool) => tool.name === 'apply_patch')
      ?.execute({ patches }, { workspace: root, signal: SIGNAL, budget: DEFAULT_AGENT_BUDGET });

    expect(outcome?.isError).toBe(true);
  });
});

describe('delete_file lewat koordinator', () => {
  it('tidak menghapus tanpa approval (approval ditolak)', async () => {
    await create('a.txt', 'penting');

    const result = await executeViaCoordinator({
      name: 'delete_file',
      arguments: JSON.stringify({ path: 'a.txt' }),
    });

    expect(result.ok).toBe(false);
    expect(result.code).toBe('policy_denied');
    expect(await read('a.txt')).toBe('penting');
  });

  it('menghapus setelah approval dan menyimpan backup', async () => {
    await create('a.txt', 'penting');

    const result = await executeViaCoordinator(
      { name: 'delete_file', arguments: JSON.stringify({ path: 'a.txt' }) },
      () => true,
    );

    expect(result.ok).toBe(true);
    expect(result.output).toContain('Dihapus: a.txt');
    expect(result.output).toContain('backup: .velanawa/');

    const backupMatch = result.output.match(/backup: ([^\s)]+)/);
    expect(backupMatch?.[1]).toBeDefined();
    const content = await readFile(path.join(root, ...backupMatch![1]!.split('/')), 'utf8');
    expect(content).toBe('penting');
  });

  it('menolak menghapus direktori', async () => {
    await create('dir/inner.txt', 'x');
    await expectError('delete_file', { path: 'dir' }, /bukan file/i);
  });
});

describe('batas output dan keamanan menyeluruh', () => {
  it('memotong output tool sesuai budget coordinator', async () => {
    await create('besar.txt', 'data '.repeat(500));

    const registry = new ToolRegistry();
    registry.registerAll(await createFilesystemTools({ workspaceRoot: root }));

    const coordinator = new ToolCoordinator({
      tools: registry,
      policy: new PolicyEngine(),
      budget: parseAgentBudget({ toolOutputBytes: 1_024 }),
      workspace: root,
    });

    const result = await coordinator.execute(
      {
        id: 'call-1',
        name: 'read_file',
        arguments: JSON.stringify({ path: 'besar.txt' }),
      },
      SIGNAL,
    );

    expect(result.ok).toBe(true);
    expect(result.truncated).toBe(true);
    expect(Buffer.byteLength(result.output, 'utf8')).toBeLessThanOrEqual(1_024);
  });

  it('tidak membocorkan secret ke output tool', async () => {
    await writeFile(path.join(root, 'credentials.json'), '{"token":"RAHASIA-TOKEN"}');

    const result = await run('read_file', { path: 'credentials.json' });
    expect(result.ok).toBe(false);
    expect(result.output).not.toContain('RAHASIA-TOKEN');

    const search = await run('search_text', { query: 'RAHASIA' });
    expect(search.output).not.toContain('credentials.json');
    expect(search.output).toContain('0 hasil');
  });

  it('menolak path traversal lewat berbagai tool', async () => {
    await expectError('create_file', { path: '../luar.txt', content: 'x' }, /traversal|keluar/i);
    await expectError(
      'edit_file',
      { path: '../a', oldText: 'x', newText: 'y' },
      /traversal|keluar/i,
    );
    await expectError('delete_file', { path: '..' }, /traversal|keluar/i);
  });
});

describe('regresi audit filesystem', () => {
  it('mengedit file yang sama dua kali dalam satu sesi tetap menyimpan dua backup', async () => {
    await create('a.txt', 'satu');

    const first = await run('edit_file', { path: 'a.txt', oldText: 'satu', newText: 'dua' });
    const second = await run('edit_file', { path: 'a.txt', oldText: 'dua', newText: 'tiga' });

    expect(first.ok).toBe(true);
    expect(second.ok).toBe(true);
    expect(await read('a.txt')).toBe('tiga');

    const firstBackup = first.output.match(/Backup: ([^\s)]+)/)?.[1];
    const secondBackup = second.output.match(/Backup: ([^\s)]+)/)?.[1];
    expect(firstBackup).toBeDefined();
    expect(secondBackup).toBeDefined();
    expect(firstBackup).not.toBe(secondBackup);

    const readBackup = async (relative: string): Promise<string> =>
      readFile(path.join(root, ...relative.split('/')), 'utf8');
    expect(await readBackup(firstBackup!)).toBe('satu');
    expect(await readBackup(secondBackup!)).toBe('dua');
  });

  it('create_file yang gagal tidak pernah menghapus file yang sudah ada', async () => {
    await create('milik-orang-lain.txt', 'jangan dihapus');

    const result = await run('create_file', {
      path: 'milik-orang-lain.txt',
      content: 'baru',
    });

    expect(result.ok).toBe(false);
    expect(await read('milik-orang-lain.txt')).toBe('jangan dihapus');
  });

  it('delete_file menolak symlink dan tidak menghapus targetnya', async (context) => {
    await create('asli.txt', 'isi asli');

    try {
      await symlink(path.join(root, 'asli.txt'), path.join(root, 'alias.txt'), 'file');
    } catch {
      context.skip();
      return;
    }

    const result = await run('delete_file', { path: 'alias.txt' });
    expect(result.ok).toBe(false);
    expect(result.output).toMatch(/symlink/i);
    expect(await read('asli.txt')).toBe('isi asli');
  });

  it('list_files menampilkan symlink beserta targetnya', async (context) => {
    await mkdir(path.join(root, 'real-dir'));
    await create('real-dir/inner.txt', 'x');

    try {
      await symlink(
        path.join(root, 'real-dir'),
        path.join(root, 'link-dir'),
        process.platform === 'win32' ? 'junction' : 'dir',
      );
    } catch {
      context.skip();
      return;
    }

    const result = await run('list_files', {});
    expect(result.ok).toBe(true);
    expect(result.output).toContain('l link-dir -> ');
  });

  it('restoreOriginalFiles tidak menimpa file yang berubah setelah commit', async () => {
    await create('a.txt', 'setelah-patch');
    const info = await stat(path.join(root, 'a.txt'));

    // Proses eksternal mengubah file setelah commit.
    await writeFile(path.join(root, 'a.txt'), 'diubah-eksternal', 'utf8');

    const failures = await restoreOriginalFiles([
      {
        absolute: path.join(root, 'a.txt'),
        relative: 'a.txt',
        originalText: 'isi-asli',
        mode: 0o644,
        committedMtimeMs: info.mtimeMs,
        committedSize: info.size,
      },
    ]);

    expect(failures).toHaveLength(1);
    expect(failures[0]).toMatch(/berubah/i);
    expect(await read('a.txt')).toBe('diubah-eksternal');
  });

  it('restoreOriginalFiles mengembalikan file yang tidak berubah', async () => {
    await create('a.txt', 'setelah-patch');
    const info = await stat(path.join(root, 'a.txt'));

    const failures = await restoreOriginalFiles([
      {
        absolute: path.join(root, 'a.txt'),
        relative: 'a.txt',
        originalText: 'isi-asli',
        mode: 0o644,
        committedMtimeMs: info.mtimeMs,
        committedSize: info.size,
      },
    ]);

    expect(failures).toHaveLength(0);
    expect(await read('a.txt')).toBe('isi-asli');
  });
});
