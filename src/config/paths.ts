// © 2026 Velanawa · Dibuat oleh Xavier · All Rights Reserved · VLNW-XVR-20261214

import { posix, win32 } from 'node:path';

import { VelanawaError } from '../shared/errors.js';

/** Nama folder aplikasi pada platform yang case-insensitive (Windows, macOS). */
export const APP_DIR_NAME = 'Velanawa';

/** Nama folder aplikasi pada platform XDG (huruf kecil sesuai kebiasaan Linux). */
export const POSIX_APP_DIR_NAME = 'velanawa';

/** Variabel lingkungan untuk meng-override lokasi direktori. */
export const PATH_OVERRIDES = {
  configDir: 'VELANAWA_CONFIG_DIR',
  dataDir: 'VELANAWA_DATA_DIR',
  cacheDir: 'VELANAWA_CACHE_DIR',
  logDir: 'VELANAWA_LOG_DIR',
} as const;

export type PathOverrideKey = keyof typeof PATH_OVERRIDES;

/** Input yang dibutuhkan agar resolusi path dapat diuji lintas platform. */
export interface PathEnvironment {
  readonly platform: NodeJS.Platform;
  readonly env: Readonly<Record<string, string | undefined>>;
  readonly homeDir: string;
}

/** Direktori milik Velanawa pada mesin pengguna. */
export interface AppPaths {
  readonly configDir: string;
  readonly dataDir: string;
  readonly cacheDir: string;
  readonly logDir: string;
}

const PATH_KEYS = ['configDir', 'dataDir', 'cacheDir', 'logDir'] as const;

/** Subset API `node:path` yang dipakai, agar resolusi bisa diuji lintas platform. */
interface PathApi {
  join(...parts: string[]): string;
  isAbsolute(path: string): boolean;
  normalize(path: string): string;
}

function readEnv(
  env: Readonly<Record<string, string | undefined>>,
  name: string,
): string | undefined {
  const value = env[name];
  if (value === undefined) {
    return undefined;
  }

  const trimmed = value.trim();
  return trimmed.length > 0 ? trimmed : undefined;
}

function basePaths(input: PathEnvironment, api: PathApi): AppPaths {
  if (input.platform === 'win32') {
    const roaming = readEnv(input.env, 'APPDATA') ?? api.join(input.homeDir, 'AppData', 'Roaming');
    const local = readEnv(input.env, 'LOCALAPPDATA') ?? api.join(input.homeDir, 'AppData', 'Local');

    return {
      configDir: api.join(roaming, APP_DIR_NAME),
      dataDir: api.join(local, APP_DIR_NAME),
      cacheDir: api.join(local, APP_DIR_NAME, 'Cache'),
      logDir: api.join(local, APP_DIR_NAME, 'Logs'),
    };
  }

  if (input.platform === 'darwin') {
    const library = api.join(input.homeDir, 'Library');

    return {
      configDir: api.join(library, 'Application Support', APP_DIR_NAME),
      dataDir: api.join(library, 'Application Support', APP_DIR_NAME),
      cacheDir: api.join(library, 'Caches', APP_DIR_NAME),
      logDir: api.join(library, 'Logs', APP_DIR_NAME),
    };
  }

  const xdgDir = (variable: string, fallback: readonly string[]): string =>
    readEnv(input.env, variable) ?? api.join(input.homeDir, ...fallback);

  return {
    configDir: api.join(xdgDir('XDG_CONFIG_HOME', ['.config']), POSIX_APP_DIR_NAME),
    dataDir: api.join(xdgDir('XDG_DATA_HOME', ['.local', 'share']), POSIX_APP_DIR_NAME),
    cacheDir: api.join(xdgDir('XDG_CACHE_HOME', ['.cache']), POSIX_APP_DIR_NAME),
    logDir: api.join(xdgDir('XDG_STATE_HOME', ['.local', 'state']), POSIX_APP_DIR_NAME),
  };
}

/**
 * Menghapus separator di akhir path, kecuali root (`/`, `C:\`).
 */
function trimTrailingSeparator(api: PathApi, value: string): string {
  if (value.length <= 1 || /^[A-Za-z]:[\\/]$/.test(value)) {
    return value;
  }

  return value.replace(/[\\/]+$/, '') || api.normalize(value);
}

/**
 * Menentukan direktori konfigurasi, data, cache, dan log sesuai standar OS.
 *
 * Override lewat environment hanya diterima bila berupa path absolut, agar
 * penulisan konfigurasi tidak pernah jatuh ke path relatif yang tidak jelas.
 */
export function resolveAppPaths(input: PathEnvironment): AppPaths {
  const api = input.platform === 'win32' ? win32 : posix;
  const base = basePaths(input, api);

  const resolved: Record<PathOverrideKey, string> = { ...base };

  for (const key of PATH_KEYS) {
    const variable = PATH_OVERRIDES[key];
    const override = readEnv(input.env, variable);

    if (override === undefined) {
      continue;
    }

    if (!api.isAbsolute(override)) {
      throw new VelanawaError(`${variable} harus berupa path absolut.`, {
        code: 'ERR_CONFIG_PATH_NOT_ABSOLUTE',
        details: { variable, value: override },
      });
    }

    resolved[key] = trimTrailingSeparator(api, api.normalize(override));
  }

  return Object.freeze({
    configDir: resolved.configDir,
    dataDir: resolved.dataDir,
    cacheDir: resolved.cacheDir,
    logDir: resolved.logDir,
  });
}
