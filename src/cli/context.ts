// © 2026 Velanawa · Dibuat oleh Xavier · All Rights Reserved · VLNW-XVR-20261214

import { homedir } from 'node:os';

import { resolveAppPaths, type AppPaths } from '../config/paths.js';
import { createTheme, detectColorSupport, type Theme } from './ui/theme.js';

/** Context satu eksekusi CLI: sumber I/O, lingkungan, dan turunannya. */
export interface CliContext {
  readonly env: Readonly<Record<string, string | undefined>>;
  readonly cwd: string;
  readonly platform: NodeJS.Platform;
  readonly stdout: NodeJS.WritableStream;
  readonly stderr: NodeJS.WritableStream;
  readonly stdinIsTTY: boolean;
  readonly stdoutIsTTY: boolean;
  /** Lebar terminal; 80 bila tidak tersedia (misalnya output dipipe). */
  readonly columns: number;
  readonly color: boolean;
  readonly theme: Theme;
  readonly paths: AppPaths;
}

/** Override opsional; dipakai pengujian untuk menyuntik lingkungan palsu. */
export interface CliContextOverrides {
  readonly env?: Readonly<Record<string, string | undefined>>;
  readonly cwd?: string;
  readonly platform?: NodeJS.Platform;
  readonly stdout?: NodeJS.WritableStream;
  readonly stderr?: NodeJS.WritableStream;
  readonly stdinIsTTY?: boolean;
  readonly stdoutIsTTY?: boolean;
  readonly columns?: number;
  readonly homeDir?: string;
}

/**
 * Membuat context dari proses saat ini.
 *
 * `paths` dihitung dari environment nyata sehingga override
 * `VELANAWA_*_DIR` dan direktori standar OS berlaku sama seperti CLI.
 */
export function createCliContext(overrides: CliContextOverrides = {}): CliContext {
  const env = overrides.env ?? process.env;
  const platform = overrides.platform ?? process.platform;
  const stdoutIsTTY = overrides.stdoutIsTTY ?? process.stdout.isTTY === true;
  const stdinIsTTY = overrides.stdinIsTTY ?? process.stdin.isTTY === true;
  const columns = overrides.columns ?? process.stdout.columns ?? 80;
  const color = detectColorSupport({ isTTY: stdoutIsTTY, env });

  return {
    env,
    cwd: overrides.cwd ?? process.cwd(),
    platform,
    stdout: overrides.stdout ?? process.stdout,
    stderr: overrides.stderr ?? process.stderr,
    stdinIsTTY,
    stdoutIsTTY,
    columns,
    color,
    theme: createTheme({ color }),
    paths: resolveAppPaths({
      platform,
      env,
      homeDir: overrides.homeDir ?? homedir(),
    }),
  };
}
