// © 2026 Velanawa · Dibuat oleh Xavier · MIT License · VLNW-XVR-20261214

import path from 'node:path';

import type { ToolRegistry } from '../agent/tools.js';
import type { ToolDefinition } from '../agent/types.js';
import { truncate } from '../provider/redact.js';
import { runProcess } from './process-runner.js';

/**
 * Integrasi editor: membuka file di jendela VS Code yang sedang dipakai.
 *
 * Hanya dijalankan bila sesi benar-benar berada di terminal VS Code
 * (`TERM_PROGRAM=vscode` atau `VSCODE_*`). Tool ini permission `shell`, jadi
 * default policy `ask`: pengguna menyetujui setiap pembukaan file. Tidak ada
 * akses ke extension API, hanya CLI `code` yang memang resmi.
 *
 * ponytail: tanpa extension host/websocket. Tambahkan bila perlu mengirim diff
 * langsung ke panel VS Code.
 */

const MAX_PATH_LENGTH = 4_096;
const MAX_LINE = 10_000_000;

export function detectVsCode(env: Readonly<Record<string, string | undefined>>): boolean {
  if (env['TERM_PROGRAM']?.toLowerCase() === 'vscode') {
    return true;
  }

  return Object.keys(env).some((key) => key.startsWith('VSCODE_') && key !== 'VSCODE_CLI');
}

export interface EditorToolOptions {
  readonly workspaceRoot: string;
  readonly env?: Readonly<Record<string, string | undefined>> | undefined;
  readonly timeoutMs?: number | undefined;
}

export function registerEditorTools(registry: ToolRegistry, options: EditorToolOptions): void {
  const root = path.resolve(options.workspaceRoot);
  const env = options.env ?? process.env;
  const timeoutMs = options.timeoutMs ?? 15_000;
  const executable = process.platform === 'win32' ? 'code.cmd' : 'code';

  const openTool: ToolDefinition = {
    name: 'open_in_vscode',
    description:
      'Membuka file di jendela VS Code yang sedang aktif (CLI `code`). ' +
      'Hanya tersedia saat Velanawa dijalankan dari terminal VS Code dan selalu ' +
      'memerlukan persetujuan pengguna (permission shell).',
    permission: 'shell',
    timeoutMs,
    inputSchema: {
      type: 'object',
      properties: {
        path: { type: 'string', description: 'Path relatif terhadap workspace.' },
        line: { type: 'integer', minimum: 1, description: 'Baris yang difokuskan.' },
      },
      required: ['path'],
      additionalProperties: false,
    },
    async execute(input, context) {
      if (!detectVsCode(env)) {
        return {
          output:
            'Sesi ini tidak berjalan di terminal VS Code, jadi integrasi editor tidak dipakai. ' +
            'Buka file secara manual atau jalankan Velanawa dari terminal VS Code.',
          isError: true,
        };
      }

      const rawPath = input['path'];
      if (typeof rawPath !== 'string' || rawPath.trim().length === 0) {
        return { output: 'Field "path" wajib diisi.', isError: true };
      }

      if (rawPath.length > MAX_PATH_LENGTH) {
        return { output: 'Path terlalu panjang.', isError: true };
      }

      const relative = path.posix.normalize(rawPath.replace(/\\/g, '/')).replace(/^\.\//, '');
      // `path.posix.isAbsolute` tidak mengenali `C:/x`; bentuk drive ikut ditolak
      // supaya aturannya sama di Windows maupun Linux.
      const driveAbsolute = path.win32.isAbsolute(relative);
      if (relative.startsWith('../') || path.posix.isAbsolute(relative) || driveAbsolute) {
        return { output: 'Path harus berada di dalam workspace.', isError: true };
      }

      const rawLine = input['line'];
      const line =
        typeof rawLine === 'number' && Number.isInteger(rawLine)
          ? Math.min(MAX_LINE, Math.max(1, rawLine))
          : undefined;

      const target = path.resolve(root, relative);
      if (target !== root && !target.startsWith(root + path.sep)) {
        return { output: 'Path harus berada di dalam workspace.', isError: true };
      }

      const argument = line === undefined ? target : `${target}:${String(line)}`;

      const result = await runProcess({
        executable,
        args: ['--reuse-window', '--goto', argument],
        cwd: options.workspaceRoot,
        env: {},
        timeoutMs,
        maxOutputBytes: 8 * 1024,
        signal: context.signal,
      });

      if (result.code !== 0) {
        const detail = truncate((result.stderr || result.stdout).trim(), 300);
        return {
          output: `Gagal membuka ${relative} di VS Code${detail.length > 0 ? `: ${detail}` : '.'}`,
          isError: true,
        };
      }

      return {
        output: `Dibuka di VS Code: ${relative}${line === undefined ? '' : `:${String(line)}`}`,
      };
    },
  };

  registry.register(openTool);
}
