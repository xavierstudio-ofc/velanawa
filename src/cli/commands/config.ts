// © 2026 Velanawa · Dibuat oleh Xavier · All Rights Reserved · VLNW-XVR-20261214

import { existsSync } from 'node:fs';

import { PATH_OVERRIDES } from '../../config/paths.js';
import { ConfigStore } from '../../config/store.js';
import { sanitizeTerminal } from '../../shared/terminal.js';
import type { CliContext } from '../context.js';
import { printJson, writeLine } from '../ui/output.js';

export interface ConfigOptions {
  readonly json?: boolean;
}

interface DirectoryRow {
  readonly key: 'configDir' | 'dataDir' | 'cacheDir' | 'logDir';
  readonly label: string;
  readonly path: string;
  readonly exists: boolean;
}

function collectRows(context: CliContext): readonly DirectoryRow[] {
  const entries: readonly Omit<DirectoryRow, 'exists'>[] = [
    { key: 'configDir', label: 'config', path: context.paths.configDir },
    { key: 'dataDir', label: 'data', path: context.paths.dataDir },
    { key: 'cacheDir', label: 'cache', path: context.paths.cacheDir },
    { key: 'logDir', label: 'log', path: context.paths.logDir },
  ];

  return entries.map((row) => ({ ...row, exists: existsSync(row.path) }));
}

/**
 * `velanawa config`: menampilkan lokasi direktori yang dipakai Velanawa.
 *
 * Command ini hanya memeriksa lokasi dan keberadaan file; ia tidak memuat,
 * memigrasi, atau menulis konfigurasi sehingga tidak memiliki efek samping.
 */
export function runConfig(context: CliContext, options: ConfigOptions = {}): number {
  const rows = collectRows(context);
  const store = new ConfigStore({ configDir: context.paths.configDir });
  const configFileExists = existsSync(store.filePath);

  if (options.json === true) {
    printJson(context, {
      directories: Object.fromEntries(
        rows.map((row) => [row.key, { path: row.path, exists: row.exists }]),
      ),
      configFile: { path: store.filePath, exists: configFileExists },
      overrides: PATH_OVERRIDES,
    });
    return 0;
  }

  writeLine(context, context.theme.bold('Direktori Velanawa'));
  for (const row of rows) {
    const status = row.exists
      ? context.theme.paint('success', 'ada')
      : context.theme.paint('muted', 'belum dibuat');
    writeLine(context, `  ${row.label.padEnd(7)} ${sanitizeTerminal(row.path)}  ${status}`);
  }

  const fileStatus = configFileExists
    ? context.theme.paint('success', 'ada')
    : context.theme.paint('muted', 'belum dibuat');
  writeLine(context, `  ${'file'.padEnd(7)} ${sanitizeTerminal(store.filePath)}  ${fileStatus}`);

  writeLine(context);
  writeLine(
    context,
    context.theme.dim(`Override: ${Object.values(PATH_OVERRIDES).join(', ')} (harus path absolut)`),
  );
  return 0;
}
