// © 2026 Velanawa · Dibuat oleh Xavier · All Rights Reserved · VLNW-XVR-20261214

import {
  COPYRIGHT_NOTICE,
  EXECUTABLE_NAME,
  LICENSE_ID,
  OWNER_NAME,
  OWNER_NOTICE,
  PRODUCT_NAME,
} from '../../shared/identity.js';
import { VERSION } from '../../shared/version.js';
import type { CliContext } from '../context.js';
import { renderBanner } from '../ui/banner.js';
import { printJson, writeLine } from '../ui/output.js';

export interface VersionOptions {
  readonly json?: boolean;
}

/** Data versi yang stabil untuk automasi. */
export function versionPayload(): Record<string, string> {
  return {
    product: PRODUCT_NAME,
    version: VERSION,
    executable: EXECUTABLE_NAME,
    owner: OWNER_NAME,
    licenseId: LICENSE_ID,
    notice: OWNER_NOTICE,
    copyright: COPYRIGHT_NOTICE,
  };
}

/** Mencetak banner (berwarna bila didukung) ke stdout. */
export function printBanner(context: CliContext): void {
  for (const line of renderBanner({ columns: context.columns })) {
    writeLine(context, context.theme.paint('primary', line));
  }
}

/** `velanawa --version`: banner, versi, dan notice kepemilikan. */
export function runVersion(context: CliContext, options: VersionOptions = {}): number {
  if (options.json === true) {
    printJson(context, versionPayload());
    return 0;
  }

  printBanner(context);
  writeLine(context);
  writeLine(context, context.theme.bold(`${PRODUCT_NAME} ${VERSION}`));
  writeLine(context, `${OWNER_NOTICE} · All Rights Reserved · ${LICENSE_ID}`);
  return 0;
}
