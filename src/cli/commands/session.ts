// © 2026 Velanawa · Dibuat oleh Xavier · All Rights Reserved · VLNW-XVR-20261214

import { SessionStore } from '../../agent/session-store.js';
import type { SessionMeta } from '../../agent/session.js';
import { sanitizeTerminal } from '../../shared/terminal.js';
import type { CliContext } from '../context.js';
import { printJson, writeErrorLine, writeLine } from '../ui/output.js';

export interface SessionOptions {
  readonly json?: boolean;
}

function store(context: CliContext): SessionStore {
  return new SessionStore({ dataDir: context.paths.dataDir });
}

function oneLine(text: string, max = 100): string {
  const single = text.replace(/\s+/g, ' ').trim();
  return single.length <= max ? single : `${single.slice(0, max - 1)}…`;
}

function describe(meta: SessionMeta): string {
  const label = meta.provider !== '' && meta.model !== '' ? `${meta.provider}/${meta.model}` : '-';
  return `${label} · ${meta.workspace === '' ? '-' : meta.workspace}`;
}

/** `velanawa session list`. */
export async function runSessionList(
  context: CliContext,
  options: SessionOptions = {},
): Promise<number> {
  const entries = await store(context).list();

  if (options.json === true) {
    printJson(context, { sessions: entries });
    return 0;
  }

  if (entries.length === 0) {
    writeLine(context, context.theme.dim('Belum ada session tersimpan.'));
    return 0;
  }

  writeLine(context, context.theme.bold('Session tersimpan'));
  for (const entry of entries) {
    writeLine(
      context,
      `  ${sanitizeTerminal(entry.id)}  ${context.theme.dim(`${entry.eventCount} event · ${entry.createdAt}`)}`,
    );
    writeLine(context, `    ${context.theme.dim(sanitizeTerminal(describe(entry.meta)))}`);
    if (entry.meta.summary !== undefined) {
      writeLine(context, `    ringkasan: ${sanitizeTerminal(oneLine(entry.meta.summary))}`);
    }
  }

  return 0;
}

/** `velanawa session show <id>`. */
export async function runSessionShow(
  context: CliContext,
  id: string,
  options: SessionOptions = {},
): Promise<number> {
  const record = await store(context).get(id);

  if (record === null) {
    writeErrorLine(context, `Session tidak ditemukan: ${sanitizeTerminal(id)}`);
    return 1;
  }

  if (options.json === true) {
    printJson(context, record);
    return 0;
  }

  writeLine(context, context.theme.bold(`Session ${sanitizeTerminal(record.id)}`));
  writeLine(context, `${context.theme.dim('Dibuat ')} ${record.createdAt}`);
  if (record.meta !== undefined) {
    writeLine(
      context,
      `${context.theme.dim('Model  ')} ${sanitizeTerminal(describe(record.meta))}`,
    );
    if (record.meta.summary !== undefined) {
      writeLine(
        context,
        `${context.theme.dim('Ringkasan')} ${sanitizeTerminal(oneLine(record.meta.summary, 160))}`,
      );
    }
  }

  if ((record.corrupted ?? 0) > 0) {
    writeLine(context, context.theme.paint('warning', `${record.corrupted} baris rusak dilewati`));
  }

  writeLine(context);
  for (const event of record.events) {
    writeLine(context, `  ${String(event.seq).padStart(4)} ${sanitizeTerminal(event.type)}`);
  }

  return 0;
}

/** `velanawa session delete <id>`. */
export async function runSessionDelete(
  context: CliContext,
  id: string,
  options: SessionOptions = {},
): Promise<number> {
  const removed = await store(context).delete(id);

  if (!removed) {
    writeErrorLine(context, `Session tidak dapat dihapus: ${sanitizeTerminal(id)}`);
    return 1;
  }

  if (options.json === true) {
    printJson(context, { deleted: id });
  } else {
    writeLine(context, `Session dihapus: ${sanitizeTerminal(id)}`);
  }

  return 0;
}

/** `velanawa session clear`. */
export async function runSessionClear(
  context: CliContext,
  options: SessionOptions = {},
): Promise<number> {
  const count = await store(context).clear();

  if (options.json === true) {
    printJson(context, { cleared: count });
  } else {
    writeLine(context, `${count} session dihapus.`);
  }

  return 0;
}
