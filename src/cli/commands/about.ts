// © 2026 Velanawa · Dibuat oleh Xavier · All Rights Reserved · VLNW-XVR-20261214

import { PATH_OVERRIDES } from '../../config/paths.js';
import {
  EXECUTABLE_NAME,
  LICENSE_ID,
  OWNER_NAME,
  OWNER_NOTICE,
  PRODUCT_NAME,
} from '../../shared/identity.js';
import { VERSION } from '../../shared/version.js';
import { sanitizeTerminal } from '../../shared/terminal.js';
import type { CliContext } from '../context.js';
import { printJson, writeLine } from '../ui/output.js';
import { printBanner, versionPayload } from './version.js';

export interface AboutOptions {
  readonly json?: boolean;
}

/** Ringkasan tahap pengembangan yang jujur (tidak mengklaim fitur yang belum ada). */
export const CURRENT_PHASE = 'Rilis stabil';

/** `velanawa about`: identitas, lisensi, dan lokasi data. */
export function runAbout(context: CliContext, options: AboutOptions = {}): number {
  if (options.json === true) {
    printJson(context, {
      ...versionPayload(),
      phase: CURRENT_PHASE,
      workspace: context.cwd,
      paths: context.paths,
      pathOverrides: PATH_OVERRIDES,
    });
    return 0;
  }

  const label = (text: string): string => context.theme.paint('muted', text);

  printBanner(context);
  writeLine(context);
  writeLine(context, context.theme.bold(`${PRODUCT_NAME} ${VERSION}`));
  writeLine(context, 'AI coding agent CLI — clean-room implementation');
  writeLine(context);
  writeLine(context, `${label('Pemilik  ')} ${OWNER_NAME}`);
  writeLine(context, `${label('Lisensi  ')} ${LICENSE_ID}`);
  writeLine(context, `${label('Executable')} ${EXECUTABLE_NAME}`);
  writeLine(context, `${label('Tahap    ')} ${CURRENT_PHASE}`);
  writeLine(context, `${label('Workspace')} ${sanitizeTerminal(context.cwd)}`);
  writeLine(context);
  writeLine(context, label('Direktori data'));
  writeLine(context, `  config ${sanitizeTerminal(context.paths.configDir)}`);
  writeLine(context, `  data   ${sanitizeTerminal(context.paths.dataDir)}`);
  writeLine(context, `  cache  ${sanitizeTerminal(context.paths.cacheDir)}`);
  writeLine(context, `  log    ${sanitizeTerminal(context.paths.logDir)}`);
  writeLine(context);
  writeLine(context, OWNER_NOTICE);
  return 0;
}
