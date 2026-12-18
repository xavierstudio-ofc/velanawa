// © 2026 Velanawa · Dibuat oleh Xavier · MIT License · VLNW-XVR-20261214

import path from 'node:path';

import type { ToolRegistry } from '../agent/tools.js';
import type { ToolDefinition } from '../agent/types.js';
import { truncate } from '../provider/redact.js';
import { runProcess } from './process-runner.js';
import { assertInside, PathSafetyError, Workspace } from './workspace.js';

/**
 * Tool shell Velanawa.
 *
 * Prinsip:
 * - executable dan arguments terpisah secara default (tanpa shell);
 * - mode shell string harus diminta eksplisit (`shell: true`);
 * - `cwd` selalu berada di dalam workspace;
 * - environment dibatasi allowlist agar secret proses (API key, token) tidak
 *   bocor ke command;
 * - timeout dan pembatalan mematikan seluruh process tree;
 * - output dibatasi sebelum masuk ke model.
 *
 * Command tetap berjalan dengan hak pengguna; approval policy (`ask`) adalah
 * kontrol utamanya, bukan sandbox.
 */

const ENV_ALLOWLIST = [
  'PATH',
  'PATHEXT',
  'SystemRoot',
  'SYSTEMROOT',
  'SYSTEMDRIVE',
  'WINDIR',
  'COMSPEC',
  'TEMP',
  'TMP',
  'TMPDIR',
  'HOME',
  'USERPROFILE',
  'LANG',
  'LC_ALL',
  'LC_CTYPE',
  'TZ',
  'TERM',
  'SHELL',
  'PWD',
  'NUMBER_OF_PROCESSORS',
  'PROCESSOR_ARCHITECTURE',
  'OS',
] as const;

export interface ShellLimits {
  /** Maksimum byte output yang disimpan (stdout + stderr). */
  readonly maxOutputBytes: number;
  /** Timeout default bila input tidak menyebutkan timeoutMs. */
  readonly defaultTimeoutMs: number;
  /** Timeout maksimum yang boleh diminta model. */
  readonly maxTimeoutMs: number;
  readonly maxCommandLength: number;
  readonly maxArgs: number;
  readonly maxArgLength: number;
}

export const DEFAULT_SHELL_LIMITS: ShellLimits = Object.freeze({
  maxOutputBytes: 256 * 1024,
  defaultTimeoutMs: 30_000,
  maxTimeoutMs: 600_000,
  maxCommandLength: 4_096,
  maxArgs: 64,
  maxArgLength: 8_192,
});

export interface ShellToolOptions {
  readonly workspaceRoot: string;
  readonly limits?: Partial<ShellLimits> | undefined;
  /** Environment sumber; default `process.env`. */
  readonly env?: Readonly<Record<string, string | undefined>> | undefined;
  /**
   * Output langsung selama command berjalan (paritas terminal).
   *
   * Teks mentah; penerima wajib menyanitasi sebelum menampilkannya. Tidak
   * dipanggil untuk output yang sudah melewati budget.
   */
  readonly onStream?:
    ((chunk: { readonly stream: 'stdout' | 'stderr'; readonly text: string }) => void) | undefined;
}

class ShellToolError extends Error {
  readonly code: string;

  constructor(message: string, code: string) {
    super(message);
    this.name = 'ShellToolError';
    this.code = code;
  }
}

function fail(message: string, code: string): never {
  throw new ShellToolError(message, code);
}

function errnoCode(error: unknown): string | undefined {
  if (typeof error === 'object' && error !== null && 'code' in error) {
    const code = (error as { readonly code?: unknown }).code;
    return typeof code === 'string' ? code : undefined;
  }

  return undefined;
}

function short(value: string): string {
  return value.length <= 160 ? value : `${value.slice(0, 157)}...`;
}

function stringField(input: Readonly<Record<string, unknown>>, name: string): string {
  const value = input[name];
  if (typeof value !== 'string') {
    fail(`Field "${name}" harus berupa string.`, 'ERR_TOOL_INPUT_INVALID');
  }

  return value;
}

function optionalBoolean(
  input: Readonly<Record<string, unknown>>,
  name: string,
): boolean | undefined {
  const value = input[name];
  if (value === undefined) {
    return undefined;
  }

  if (typeof value !== 'boolean') {
    fail(`Field "${name}" harus berupa boolean.`, 'ERR_TOOL_INPUT_INVALID');
  }

  return value;
}

function optionalString(
  input: Readonly<Record<string, unknown>>,
  name: string,
): string | undefined {
  const value = input[name];
  if (value === undefined) {
    return undefined;
  }

  if (typeof value !== 'string') {
    fail(`Field "${name}" harus berupa string.`, 'ERR_TOOL_INPUT_INVALID');
  }

  return value;
}

function optionalInteger(
  input: Readonly<Record<string, unknown>>,
  name: string,
  minimum: number,
  maximum: number,
): number | undefined {
  const value = input[name];
  if (value === undefined) {
    return undefined;
  }

  if (typeof value !== 'number' || !Number.isInteger(value)) {
    fail(`Field "${name}" harus berupa integer.`, 'ERR_TOOL_INPUT_INVALID');
  }

  return Math.min(maximum, Math.max(minimum, value));
}

function stringArray(input: Readonly<Record<string, unknown>>, name: string): string[] {
  const value = input[name];
  if (value === undefined) {
    return [];
  }

  if (!Array.isArray(value) || value.some((entry) => typeof entry !== 'string')) {
    fail(`Field "${name}" harus berupa array string.`, 'ERR_TOOL_INPUT_INVALID');
  }

  return value as string[];
}

function buildEnvironment(
  source: Readonly<Record<string, string | undefined>>,
): Record<string, string> {
  const env: Record<string, string> = {};

  for (const name of ENV_ALLOWLIST) {
    const value = source[name];
    if (value !== undefined) {
      env[name] = value;
    }
  }

  return env;
}

function formatCommand(command: string, args: readonly string[]): string {
  const rendered = args.map((arg) => (/\s/.test(arg) ? JSON.stringify(arg) : arg));
  return [command, ...rendered].join(' ');
}

function section(title: string, text: string, truncated = false): string[] {
  if (text.length === 0) {
    return [`--- ${title} (kosong) ---`];
  }

  const cleaned = text.replace(/\r\n/g, '\n');
  const lines = [`--- ${title} ---`, ...cleaned.split('\n')];

  if (cleaned.endsWith('\n')) {
    lines.pop();
  }

  if (truncated) {
    lines.push(`# ${title} terpotong pada batas output tool`);
  }

  return lines;
}

/**
 * Membuat tool `run_shell`.
 *
 * Factory async karena workspace root di-canonicalize satu kali; `cwd` setiap
 * command divalidasi terhadap root itu.
 */
export async function createShellTools(
  options: ShellToolOptions,
): Promise<readonly ToolDefinition[]> {
  const workspace = await Workspace.open(options.workspaceRoot);
  const limits: ShellLimits = { ...DEFAULT_SHELL_LIMITS, ...options.limits };
  const environment = buildEnvironment(options.env ?? process.env);

  const runShell: ToolDefinition = {
    name: 'run_shell',
    description:
      'Menjalankan command di dalam workspace. Default: executable + args terpisah tanpa shell. shell:true menjalankan string lewat shell (lebih berisiko). Memerlukan approval sesuai policy.',
    permission: 'shell',
    timeoutMs: limits.maxTimeoutMs,
    inputSchema: {
      type: 'object',
      properties: {
        command: { type: 'string', minLength: 1, maxLength: limits.maxCommandLength },
        args: {
          type: 'array',
          maxItems: limits.maxArgs,
          items: { type: 'string', maxLength: limits.maxArgLength },
        },
        shell: { type: 'boolean' },
        cwd: { type: 'string', maxLength: 4_096 },
        timeoutMs: { type: 'integer', minimum: 100, maximum: limits.maxTimeoutMs },
      },
      required: ['command'],
      additionalProperties: false,
    },
    async execute(input, context) {
      try {
        const command = stringField(input, 'command');
        const args = stringArray(input, 'args');
        const shell = optionalBoolean(input, 'shell') ?? false;
        const cwdInput = optionalString(input, 'cwd') ?? '.';
        const timeoutMs =
          optionalInteger(input, 'timeoutMs', 100, limits.maxTimeoutMs) ??
          Math.min(limits.defaultTimeoutMs, limits.maxTimeoutMs);

        if (command.trim().length === 0) {
          fail('Command tidak boleh kosong.', 'ERR_TOOL_INPUT_INVALID');
        }

        if (command.length > limits.maxCommandLength) {
          fail(`Command melebihi ${limits.maxCommandLength} karakter.`, 'ERR_TOOL_INPUT_INVALID');
        }

        if (args.length > limits.maxArgs) {
          fail(`Jumlah args melebihi ${limits.maxArgs}.`, 'ERR_TOOL_INPUT_INVALID');
        }

        // eslint-disable-next-line no-control-regex -- sengaja menolak karakter kontrol.
        if (/[\u0000\r\n]/.test(command)) {
          fail('Command mengandung karakter kontrol.', 'ERR_TOOL_INPUT_INVALID');
        }

        for (const arg of args) {
          if (arg.includes('\0')) {
            fail('Argumen mengandung NUL.', 'ERR_TOOL_INPUT_INVALID');
          }

          if (arg.length > limits.maxArgLength) {
            fail(`Argumen melebihi ${limits.maxArgLength} karakter.`, 'ERR_TOOL_INPUT_INVALID');
          }
        }

        if (shell && args.length > 0) {
          fail(
            'Mode shell memakai command sebagai string utuh; args tidak diizinkan.',
            'ERR_TOOL_INPUT_INVALID',
          );
        }

        const cwdTarget = await workspace.resolve('list', cwdInput);
        if (cwdTarget.kind !== 'directory') {
          fail(`cwd "${short(cwdTarget.relative)}" bukan direktori.`, 'ERR_CWD_NOT_DIRECTORY');
        }

        if (context.signal.aborted) {
          fail('Operasi dibatalkan.', 'ERR_CANCELLED');
        }

        let executable = command;
        let spawnArgs = [...args];

        if (shell) {
          if (process.platform === 'win32') {
            executable = environment.COMSPEC ?? 'cmd.exe';
            spawnArgs = ['/d', '/s', '/c', command];
          } else {
            executable = '/bin/sh';
            spawnArgs = ['-c', command];
          }
        } else {
          if (path.isAbsolute(command)) {
            fail(
              'Command absolut tidak diizinkan; gunakan nama executable dari PATH.',
              'ERR_COMMAND_ABSOLUTE',
            );
          }

          if (command.includes('/') || command.includes('\\')) {
            const resolved = path.resolve(cwdTarget.absolute, command);
            try {
              assertInside(workspace.root, resolved);
            } catch {
              fail('Command mengarah keluar workspace.', 'ERR_COMMAND_OUTSIDE');
            }
          }
        }

        const result = await runProcess({
          executable,
          args: spawnArgs,
          cwd: cwdTarget.absolute,
          env: environment,
          timeoutMs,
          maxOutputBytes: limits.maxOutputBytes,
          signal: context.signal,
          ...(options.onStream === undefined ? {} : { onStream: options.onStream }),
        });

        const header = [
          `# run_shell ${formatCommand(command, args)}`,
          `# cwd: ${cwdTarget.relative} · mode: ${shell ? 'shell' : 'exec'} · exit: ${
            result.code === null ? `signal ${result.signal ?? 'unknown'}` : result.code
          } · ${result.durationMs} ms`,
        ];

        const stdoutSection = section('stdout', result.stdout, result.stdoutTruncated);
        const stderrSection = section('stderr', result.stderr, result.stderrTruncated);

        if (result.timedOut) {
          fail(
            `Command melebihi batas waktu ${timeoutMs} ms dan dihentikan.\n${[...header, ...stdoutSection, ...stderrSection].join('\n')}`,
            'ERR_COMMAND_TIMEOUT',
          );
        }

        if (result.cancelled || context.signal.aborted) {
          fail(
            `Command dibatalkan dan dihentikan.\n${[...header, ...stdoutSection, ...stderrSection].join('\n')}`,
            'ERR_COMMAND_CANCELLED',
          );
        }

        return {
          output: [...header, ...stdoutSection, ...stderrSection].join('\n'),
        };
      } catch (error) {
        if (error instanceof PathSafetyError || error instanceof ShellToolError) {
          return { output: error.message, isError: true };
        }

        const code = errnoCode(error);
        const raw = error instanceof Error ? error.message : String(error);

        if (code === 'ENOENT') {
          return {
            output:
              'Executable tidak ditemukan (ENOENT). Di Windows, command .cmd/.bat (misalnya npm) memerlukan shell: true.',
            isError: true,
          };
        }

        const sanitized = raw.split(workspace.root).join('<workspace>');
        return {
          output: truncate(`Command gagal dijalankan: ${sanitized}`, 300),
          isError: true,
        };
      }
    },
  };

  return [runShell];
}

/** Mendaftarkan tool shell ke registry; duplikat ditolak registry. */
export async function registerShellTools(
  registry: ToolRegistry,
  options: ShellToolOptions,
): Promise<void> {
  const tools = await createShellTools(options);
  registry.registerAll(tools);
}
