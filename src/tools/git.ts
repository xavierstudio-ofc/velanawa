// © 2026 Velanawa · Dibuat oleh Xavier · All Rights Reserved · VLNW-XVR-20261214

import type { ToolRegistry } from '../agent/tools.js';
import type { ToolDefinition, ToolExecutionContext } from '../agent/types.js';
import { truncate } from '../provider/redact.js';
import { runProcess, type ProcessRunnerResult } from './process-runner.js';
import { isSensitivePath, normalizeRelativePath, PathSafetyError, Workspace } from './workspace.js';

/**
 * Git tools Rilis stabil
 *
 * Lingkup: `git_status`, `git_diff`, `git_log`, `git_show`. Tidak ada stage,
 * commit, branch, push, atau operasi yang mengubah repository; semuanya
 * permission `git-read` (allow pada kebijakan default).
 *
 * Keamanan:
 * - executable `git` dijalankan tanpa shell, di dalam root workspace;
 * - revisi/branch ditolak bila dimulai `-` agar tidak bisa menyelundupkan
 *   option git (mis. `--output=...`, `--exec=...`);
 * - path dinormalkan dan path sensitif (`.env`, key, metadata `.git`) ditolak;
 * - environment dibatasi allowlist dan `GIT_TERMINAL_PROMPT=0`;
 * - timeout, output limit, dan cancellation memakai runner proses bersama.
 */

export interface GitLimits {
  /** Maksimum byte output gabungan sebelum dipotong. */
  readonly maxOutputBytes: number;
  /** Timeout default satu operasi git. */
  readonly defaultTimeoutMs: number;
  /** Timeout maksimum yang boleh diminta model. */
  readonly maxTimeoutMs: number;
  /** Jumlah entri log maksimum. */
  readonly maxLogEntries: number;
  /** Panjang maksimum path relatif. */
  readonly maxPathLength: number;
  /** Panjang maksimum satu revisi/branch. */
  readonly maxRevisionLength: number;
}

export const DEFAULT_GIT_LIMITS: GitLimits = Object.freeze({
  maxOutputBytes: 256 * 1024,
  defaultTimeoutMs: 30_000,
  maxTimeoutMs: 120_000,
  maxLogEntries: 100,
  maxPathLength: 4_096,
  maxRevisionLength: 512,
});

export interface GitToolOptions {
  readonly workspaceRoot: string;
  readonly limits?: Partial<GitLimits> | undefined;
  /** Environment sumber; default `process.env`. */
  readonly env?: Readonly<Record<string, string | undefined>> | undefined;
}

class GitToolError extends Error {
  readonly code: string;

  constructor(message: string, code: string) {
    super(message);
    this.name = 'GitToolError';
    this.code = code;
  }
}

function fail(message: string, code: string): never {
  throw new GitToolError(message, code);
}

function stringField(input: Readonly<Record<string, unknown>>, name: string): string {
  const value = input[name];
  if (typeof value !== 'string') {
    fail(`Field "${name}" harus berupa string.`, 'ERR_TOOL_INPUT_INVALID');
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

function integerField(
  input: Readonly<Record<string, unknown>>,
  name: string,
  minimum: number,
  maximum: number,
  defaultValue: number,
): number {
  const value = input[name];
  if (value === undefined) {
    return defaultValue;
  }

  if (typeof value !== 'number' || !Number.isInteger(value)) {
    fail(`Field "${name}" harus berupa integer.`, 'ERR_TOOL_INPUT_INVALID');
  }

  return Math.min(maximum, Math.max(minimum, value));
}

/** Revisi/branch tidak boleh terlihat seperti option git. */
function revisionField(
  input: Readonly<Record<string, unknown>>,
  name: string,
  required: true,
  limits: GitLimits,
): string;
function revisionField(
  input: Readonly<Record<string, unknown>>,
  name: string,
  required: false,
  limits: GitLimits,
): string | undefined;
function revisionField(
  input: Readonly<Record<string, unknown>>,
  name: string,
  required: boolean,
  limits: GitLimits,
): string | undefined {
  const value = required ? stringField(input, name) : optionalString(input, name);
  if (value === undefined) {
    return undefined;
  }

  if (value.startsWith('-')) {
    fail(`Field "${name}" tidak boleh dimulai dengan "-".`, 'ERR_GIT_OPTION_INJECTION');
  }

  if (value.length > limits.maxRevisionLength) {
    fail(
      `Field "${name}" melebihi ${limits.maxRevisionLength} karakter.`,
      'ERR_TOOL_INPUT_INVALID',
    );
  }

  // eslint-disable-next-line no-control-regex -- sengaja menolak karakter kontrol.
  if (/[\u0000-\u001f\u007f]/.test(value)) {
    fail(`Field "${name}" mengandung karakter kontrol.`, 'ERR_TOOL_INPUT_INVALID');
  }

  return value;
}

/** Path opsional dinormalkan; path sensitif tidak boleh dibaca lewat git. */
function optionalGitPath(
  input: Readonly<Record<string, unknown>>,
  limits: GitLimits,
): string | undefined {
  const value = optionalString(input, 'path');
  if (value === undefined) {
    return undefined;
  }

  if (value.length > limits.maxPathLength) {
    fail(`Path melebihi ${limits.maxPathLength} karakter.`, 'ERR_PATH_TOO_LONG');
  }

  const normalized = normalizeRelativePath(value);
  if (normalized === '.') {
    fail(
      'Path "." tidak perlu; hilangkan field path untuk seluruh repository.',
      'ERR_PATH_INVALID',
    );
  }

  if (isSensitivePath(normalized)) {
    fail(`Path "${normalized}" adalah file sensitif dan ditolak.`, 'ERR_PATH_SENSITIVE');
  }

  return normalized;
}

function buildEnvironment(
  source: Readonly<Record<string, string | undefined>>,
): Record<string, string> {
  const env: Record<string, string> = {};
  for (const name of [
    'PATH',
    'PATHEXT',
    'HOME',
    'USERPROFILE',
    'SystemRoot',
    'SYSTEMROOT',
    'SYSTEMDRIVE',
    'WINDIR',
    'COMSPEC',
    'TEMP',
    'TMP',
    'TMPDIR',
    'LANG',
    'LC_ALL',
    'LC_CTYPE',
    'TZ',
    'SSH_AUTH_SOCK',
  ]) {
    const value = source[name];
    if (value !== undefined) {
      env[name] = value;
    }
  }

  // Read-only tidak boleh menggantung menunggu prompt credential.
  env.GIT_TERMINAL_PROMPT = '0';
  env.GIT_PAGER = 'cat';
  return env;
}

function errnoCode(error: unknown): string | undefined {
  if (typeof error === 'object' && error !== null && 'code' in error) {
    const code = (error as { code?: unknown }).code;
    return typeof code === 'string' ? code : undefined;
  }

  return undefined;
}

function present(result: ProcessRunnerResult, summary: string): string {
  const lines = [
    `# ${summary} · exit: ${result.code ?? `signal ${result.signal ?? 'unknown'}`} · ${result.durationMs} ms`,
  ];

  if (result.truncated) {
    lines.push('# output terpotong pada batas tool');
  }

  if (result.stdout.length > 0) {
    lines.push('--- stdout ---', result.stdout.replace(/\r\n/g, '\n').replace(/\n$/, ''));
  }

  if (result.stderr.length > 0) {
    lines.push('--- stderr ---', result.stderr.replace(/\r\n/g, '\n').replace(/\n$/, ''));
  }

  if (result.stdout.length === 0 && result.stderr.length === 0) {
    lines.push('(tidak ada output)');
  }

  return lines.join('\n');
}

function failureOutput(error: unknown, label: string): { output: string; isError: true } {
  if (error instanceof GitToolError || error instanceof PathSafetyError) {
    return { output: error.message, isError: true };
  }

  const code = errnoCode(error);
  if (code === 'ENOENT') {
    return {
      output: 'Executable git tidak tersedia di PATH; operasi git tidak dijalankan.',
      isError: true,
    };
  }

  const message = error instanceof Error ? error.message : String(error);
  return { output: truncate(`${label} gagal: ${message}`, 400), isError: true };
}

/**
 * Membuat tool git read-only.
 *
 * Workspace root di-canonicalize sekali; semua operasi berjalan di root itu.
 */
export async function createGitTools(options: GitToolOptions): Promise<readonly ToolDefinition[]> {
  const workspace = await Workspace.open(options.workspaceRoot);
  const limits: GitLimits = { ...DEFAULT_GIT_LIMITS, ...options.limits };
  const environment = buildEnvironment(options.env ?? process.env);

  const exec = async (
    context: ToolExecutionContext,
    args: readonly string[],
    timeoutMs: number,
  ): Promise<ProcessRunnerResult> => {
    if (context.signal.aborted) {
      fail('Operasi dibatalkan.', 'ERR_CANCELLED');
    }

    let result: ProcessRunnerResult;
    try {
      result = await runProcess({
        executable: 'git',
        args,
        cwd: workspace.root,
        env: environment,
        timeoutMs,
        maxOutputBytes: limits.maxOutputBytes,
        signal: context.signal,
      });
    } catch (error) {
      if (errnoCode(error) === 'ENOENT') {
        fail('Executable git tidak tersedia di PATH.', 'ERR_GIT_MISSING');
      }

      throw error;
    }

    if (result.timedOut) {
      fail(`Operasi git melebihi batas waktu ${timeoutMs} ms dan dihentikan.`, 'ERR_GIT_TIMEOUT');
    }

    if (result.cancelled || context.signal.aborted) {
      fail('Operasi git dibatalkan.', 'ERR_CANCELLED');
    }

    return result;
  };

  const schema = (
    properties: Readonly<Record<string, unknown>>,
    required: readonly string[],
  ): Readonly<Record<string, unknown>> => ({
    type: 'object',
    properties: {
      ...properties,
      timeoutMs: { type: 'integer', minimum: 100, maximum: limits.maxTimeoutMs },
    },
    required,
    additionalProperties: false,
  });

  const statusTool: ToolDefinition = {
    name: 'git_status',
    description:
      'Menampilkan status working tree git (file berubah/staged/untracked). Read-only, permission git-read.',
    permission: 'git-read',
    timeoutMs: limits.defaultTimeoutMs,
    inputSchema: schema({ untracked: { type: 'boolean' } }, []),
    async execute(input, context) {
      try {
        const untracked = optionalBoolean(input, 'untracked') ?? true;
        const timeoutMs = integerField(
          input,
          'timeoutMs',
          100,
          limits.maxTimeoutMs,
          limits.defaultTimeoutMs,
        );
        const args = ['status', '--short', '--branch'];
        if (!untracked) {
          args.push('--untracked-files=no');
        }

        const result = await exec(context, args, timeoutMs);
        return { output: present(result, 'git status'), isError: result.code !== 0 };
      } catch (error) {
        return failureOutput(error, 'git status');
      }
    },
  };

  const diffTool: ToolDefinition = {
    name: 'git_diff',
    description:
      'Menampilkan diff working tree, staged (staged:true), atau antar revisi (base/target). Read-only.',
    permission: 'git-read',
    timeoutMs: limits.defaultTimeoutMs,
    inputSchema: schema(
      {
        path: { type: 'string', minLength: 1, maxLength: limits.maxPathLength },
        staged: { type: 'boolean' },
        base: { type: 'string', minLength: 1, maxLength: limits.maxRevisionLength },
        target: { type: 'string', minLength: 1, maxLength: limits.maxRevisionLength },
      },
      [],
    ),
    async execute(input, context) {
      try {
        const staged = optionalBoolean(input, 'staged') ?? false;
        const base = revisionField(input, 'base', false, limits);
        const target = revisionField(input, 'target', false, limits);
        const pathInput = optionalGitPath(input, limits);
        const timeoutMs = integerField(
          input,
          'timeoutMs',
          100,
          limits.maxTimeoutMs,
          limits.defaultTimeoutMs,
        );

        if (target !== undefined && base === undefined) {
          fail('Field "target" memerlukan "base".', 'ERR_TOOL_INPUT_INVALID');
        }

        if (staged && (base !== undefined || target !== undefined)) {
          fail(
            'Field "staged" tidak dapat digabung dengan "base"/"target"; pilih salah satu.',
            'ERR_TOOL_INPUT_INVALID',
          );
        }

        const args = ['diff', '--no-color'];
        if (base !== undefined) {
          args.push(base);
          if (target !== undefined) {
            args.push(target);
          }
        } else if (staged) {
          args.push('--cached');
        }

        if (pathInput !== undefined) {
          args.push('--', pathInput);
        }

        const result = await exec(context, args, timeoutMs);
        const summary = `git diff${base === undefined ? '' : ` ${base}${target === undefined ? '' : `..${target}`}`}`;
        return { output: present(result, summary), isError: result.code !== 0 };
      } catch (error) {
        return failureOutput(error, 'git diff');
      }
    },
  };

  const logTool: ToolDefinition = {
    name: 'git_log',
    description: 'Menampilkan riwayat komit ringkas (oneline). Read-only.',
    permission: 'git-read',
    timeoutMs: limits.defaultTimeoutMs,
    inputSchema: schema(
      {
        n: { type: 'integer', minimum: 1, maximum: limits.maxLogEntries },
        branch: { type: 'string', minLength: 1, maxLength: limits.maxRevisionLength },
        path: { type: 'string', minLength: 1, maxLength: limits.maxPathLength },
      },
      [],
    ),
    async execute(input, context) {
      try {
        const n = integerField(input, 'n', 1, limits.maxLogEntries, 10);
        const branch = revisionField(input, 'branch', false, limits);
        const pathInput = optionalGitPath(input, limits);
        const timeoutMs = integerField(
          input,
          'timeoutMs',
          100,
          limits.maxTimeoutMs,
          limits.defaultTimeoutMs,
        );

        const args = ['log', '--oneline', '--no-color', '--max-count', String(n)];
        if (branch !== undefined) {
          args.push(branch);
        }

        if (pathInput !== undefined) {
          args.push('--', pathInput);
        }

        const result = await exec(context, args, timeoutMs);
        return { output: present(result, `git log -${n}`), isError: result.code !== 0 };
      } catch (error) {
        return failureOutput(error, 'git log');
      }
    },
  };

  const showTool: ToolDefinition = {
    name: 'git_show',
    description:
      'Menampilkan detail satu komit/objek git beserta statistik perubahannya. Read-only.',
    permission: 'git-read',
    timeoutMs: limits.defaultTimeoutMs,
    inputSchema: schema(
      {
        revision: { type: 'string', minLength: 1, maxLength: limits.maxRevisionLength },
        path: { type: 'string', minLength: 1, maxLength: limits.maxPathLength },
      },
      ['revision'],
    ),
    async execute(input, context) {
      try {
        const revision = revisionField(input, 'revision', true, limits);
        const pathInput = optionalGitPath(input, limits);
        const timeoutMs = integerField(
          input,
          'timeoutMs',
          100,
          limits.maxTimeoutMs,
          limits.defaultTimeoutMs,
        );

        const args = ['show', '--no-color', '--stat', revision];
        if (pathInput !== undefined) {
          args.push('--', pathInput);
        }

        const result = await exec(context, args, timeoutMs);
        return { output: present(result, `git show ${revision}`), isError: result.code !== 0 };
      } catch (error) {
        return failureOutput(error, 'git show');
      }
    },
  };

  return [statusTool, diffTool, logTool, showTool];
}

/** Mendaftarkan seluruh tool git ke registry; duplikat ditolak registry. */
export async function registerGitTools(
  registry: ToolRegistry,
  options: GitToolOptions,
): Promise<void> {
  const tools = await createGitTools(options);
  registry.registerAll(tools);
}
