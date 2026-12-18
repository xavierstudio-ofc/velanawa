// © 2026 Velanawa · Dibuat oleh Xavier · All Rights Reserved · VLNW-XVR-20261214

import { accessSync, constants, statSync } from 'node:fs';
import { resolve } from 'node:path';

import { VelanawaError } from '../shared/errors.js';

/**
 * Mengubah argumen workspace menjadi path absolut yang benar-benar ada.
 *
 * Velanawa tidak pernah membuat atau mengubah workspace pada tahap ini; fungsi
 * ini hanya memvalidasi agar pesan error jelas sebelum agent dijalankan.
 */
export function resolveWorkspace(cwd: string, argument?: string): string {
  const raw = argument === undefined || argument.trim().length === 0 ? '.' : argument;
  const workspace = resolve(cwd, raw);

  let stat;
  try {
    stat = statSync(workspace);
  } catch {
    throw new VelanawaError(`Workspace tidak ditemukan: ${workspace}`, {
      code: 'ERR_WORKSPACE_NOT_FOUND',
      details: { workspace },
    });
  }

  if (!stat.isDirectory()) {
    throw new VelanawaError(`Workspace bukan direktori: ${workspace}`, {
      code: 'ERR_WORKSPACE_NOT_A_DIRECTORY',
      details: { workspace },
    });
  }

  try {
    accessSync(workspace, constants.R_OK);
  } catch {
    throw new VelanawaError(`Workspace tidak dapat dibaca: ${workspace}`, {
      code: 'ERR_WORKSPACE_NOT_READABLE',
      details: { workspace },
    });
  }

  return workspace;
}
