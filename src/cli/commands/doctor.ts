// © 2026 Velanawa · Dibuat oleh Xavier · All Rights Reserved · VLNW-XVR-20261214

import { accessSync, constants, readFileSync, statSync } from 'node:fs';

import { ConfigStore } from '../../config/store.js';
import { validateAppConfig } from '../../provider/schema.js';
import { isNodeVersionSupported, MIN_NODE_MAJOR } from '../../shared/runtime.js';
import { sanitizeTerminal } from '../../shared/terminal.js';
import type { CliContext } from '../context.js';
import { printJson, writeLine } from '../ui/output.js';

export interface DoctorOptions {
  readonly json?: boolean;
}

export type CheckStatus = 'ok' | 'warn' | 'fail';

export interface DoctorCheck {
  readonly name: string;
  readonly status: CheckStatus;
  readonly detail: string;
}

function checkNode(): DoctorCheck {
  const version = process.versions.node;
  return {
    name: 'Node.js',
    status: isNodeVersionSupported(version) ? 'ok' : 'fail',
    detail: isNodeVersionSupported(version)
      ? `v${version} (minimum v${MIN_NODE_MAJOR})`
      : `v${version} terlalu lama, butuh v${MIN_NODE_MAJOR} atau lebih baru`,
  };
}

function checkWorkspace(context: CliContext): DoctorCheck {
  try {
    const stat = statSync(context.cwd);
    if (!stat.isDirectory()) {
      return {
        name: 'Workspace',
        status: 'fail',
        detail: `${context.cwd} bukan direktori`,
      };
    }

    accessSync(context.cwd, constants.R_OK);
    return { name: 'Workspace', status: 'ok', detail: `${context.cwd} (dapat dibaca)` };
  } catch {
    return { name: 'Workspace', status: 'fail', detail: `${context.cwd} tidak dapat dibaca` };
  }
}

function checkDirectory(name: string, path: string): DoctorCheck {
  try {
    if (!statSync(path).isDirectory()) {
      return { name, status: 'fail', detail: `${path} bukan direktori` };
    }

    accessSync(path, constants.W_OK);
    return { name, status: 'ok', detail: `${path} (dapat ditulis)` };
  } catch (error) {
    const missing =
      typeof error === 'object' && error !== null && 'code' in error && error.code === 'ENOENT';
    return {
      name,
      status: missing ? 'warn' : 'fail',
      detail: missing
        ? `${path} belum dibuat (dibuat saat dibutuhkan)`
        : `${path} tidak dapat ditulis`,
    };
  }
}

function checkTerminal(context: CliContext): DoctorCheck {
  const mode = context.stdoutIsTTY ? 'TTY' : 'non-TTY (output dipipe)';
  const color = context.color ? 'warna aktif' : 'warna mati';
  return {
    name: 'Terminal',
    status: 'ok',
    detail: `${mode}, ${color}, ${context.columns} kolom`,
  };
}

function checkPlatform(context: CliContext): DoctorCheck {
  return { name: 'Platform', status: 'ok', detail: `${context.platform} (${process.arch})` };
}

/** Memvalidasi `config.json` bila sudah ada; tidak membuat file apa pun. */
function checkConfigFile(context: CliContext): DoctorCheck {
  const store = new ConfigStore({ configDir: context.paths.configDir });

  let raw: string;
  try {
    raw = readFileSync(store.filePath, 'utf8');
  } catch {
    return { name: 'Config file', status: 'ok', detail: `${store.filePath} belum dibuat` };
  }

  let parsed: unknown;
  try {
    parsed = JSON.parse(raw) as unknown;
  } catch {
    return { name: 'Config file', status: 'fail', detail: `${store.filePath} bukan JSON valid` };
  }

  const issues = validateAppConfig(parsed);
  if (issues.length > 0) {
    return {
      name: 'Config file',
      status: 'fail',
      detail: `${store.filePath} tidak valid: ${issues.join('; ')}`,
    };
  }

  return { name: 'Config file', status: 'ok', detail: `${store.filePath} valid` };
}

/** Menjalankan pemeriksaan lingkungan nyata. */
export function collectChecks(context: CliContext): readonly DoctorCheck[] {
  return [
    checkNode(),
    checkPlatform(context),
    checkWorkspace(context),
    checkDirectory('Config dir', context.paths.configDir),
    checkDirectory('Data dir', context.paths.dataDir),
    checkConfigFile(context),
    checkTerminal(context),
  ];
}

/** `velanawa doctor`: exit code 1 bila ada pemeriksaan berstatus `fail`. */
export function runDoctor(context: CliContext, options: DoctorOptions = {}): number {
  const checks = collectChecks(context);
  const failures = checks.filter((check) => check.status === 'fail').length;
  const warnings = checks.filter((check) => check.status === 'warn').length;

  if (options.json === true) {
    printJson(context, {
      checks,
      summary: { ok: checks.length - failures - warnings, warnings, failures },
    });
    return failures > 0 ? 1 : 0;
  }

  writeLine(context, context.theme.bold('Velanawa doctor'));
  for (const check of checks) {
    const badge =
      check.status === 'ok'
        ? context.theme.paint('success', 'OK  ')
        : check.status === 'warn'
          ? context.theme.paint('warning', 'WARN')
          : context.theme.paint('error', 'FAIL');
    writeLine(
      context,
      `  ${badge} ${sanitizeTerminal(check.name).padEnd(12)} ${sanitizeTerminal(check.detail)}`,
    );
  }

  writeLine(context);
  if (failures > 0) {
    writeLine(
      context,
      context.theme.paint('error', `${failures} pemeriksaan gagal, ${warnings} peringatan.`),
    );
    return 1;
  }

  writeLine(
    context,
    context.theme.paint(
      'success',
      warnings > 0
        ? `Semua pemeriksaan wajib lulus, ${warnings} peringatan.`
        : 'Semua pemeriksaan lulus.',
    ),
  );
  return 0;
}
