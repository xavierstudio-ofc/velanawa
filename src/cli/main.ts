// © 2026 Velanawa · Dibuat oleh Xavier · All Rights Reserved · VLNW-XVR-20261214

import { toError } from '../shared/errors.js';
import { sanitizeTerminal } from '../shared/terminal.js';
import { createCliContext, type CliContext } from './context.js';
import { buildProgram } from './program.js';
import { writeErrorLine } from './ui/output.js';

function fail(message: string): never {
  process.stderr.write(`Error: ${sanitizeTerminal(message)}\n`);
  process.exit(1);
}

/** Context dibuat lebih dulu karena validasi path dapat gagal sebelum command apa pun. */
function start(): CliContext {
  try {
    return createCliContext();
  } catch (error) {
    fail(toError(error).message);
  }
}

const context = start();

try {
  await buildProgram(context).parseAsync(process.argv);
} catch (error) {
  writeErrorLine(
    context,
    `${context.theme.paint('error', 'Error')}: ${sanitizeTerminal(toError(error).message)}`,
  );
  process.exitCode = 1;
}
