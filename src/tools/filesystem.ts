// © 2026 Velanawa · Dibuat oleh Xavier · All Rights Reserved · VLNW-XVR-20261214

import { randomUUID } from 'node:crypto';
import { constants, type Dirent } from 'node:fs';
import { chmod, lstat, mkdir, open, readdir, readlink, rename, rm, unlink } from 'node:fs/promises';
import path from 'node:path';

import type { AgentToolSchema, ToolDefinition } from '../agent/types.js';
import type { ToolRegistry } from '../agent/tools.js';
import { truncate } from '../provider/redact.js';
import { truncateUtf8Bytes } from '../shared/bytes.js';
import { BackupError, BackupStore } from './backup.js';
import { createUnifiedDiff } from './diff.js';
import { PathSafetyError, Workspace, isSensitivePath, normalizeRelativePath } from './workspace.js';

/**
 * Tool filesystem Velanawa.
 *
 * Semua path relatif terhadap workspace dan divalidasi {@link Workspace}.
 * Operasi tulis memakai file sementara + rename agar tidak meninggalkan file
 * setengah jadi, menyimpan backup sebelum mengubah/menghapus, dan menolak
 * konteks edit yang tidak cocok. Output selalu dibatasi dan diperlakukan sebagai
 * data tidak tepercaya oleh agent loop.
 */

const NOFOLLOW = process.platform === 'win32' ? 0 : constants.O_NOFOLLOW;

const IGNORED_DIRECTORIES = new Set([
  '.git',
  '.velanawa',
  'node_modules',
  'dist',
  'build',
  'out',
  'coverage',
  '.cache',
  '.next',
]);

export interface FilesystemLimits {
  /** Maksimum byte yang ditampilkan read_file (sisanya ditandai terpotong). */
  readonly maxReadBytes: number;
  /** Maksimum ukuran file untuk create/edit/delete. */
  readonly maxWriteBytes: number;
  /** Maksimum ukuran file yang dipindai search_text. */
  readonly maxSearchFileBytes: number;
  readonly maxSearchResults: number;
  readonly maxListEntries: number;
  readonly maxListDepth: number;
  readonly maxPatchFiles: number;
}

export const DEFAULT_FILESYSTEM_LIMITS: FilesystemLimits = Object.freeze({
  maxReadBytes: 256 * 1024,
  maxWriteBytes: 1024 * 1024,
  maxSearchFileBytes: 512 * 1024,
  maxSearchResults: 100,
  maxListEntries: 500,
  maxListDepth: 8,
  maxPatchFiles: 20,
});

export interface FilesystemToolOptions {
  readonly workspaceRoot: string;
  readonly limits?: Partial<FilesystemLimits> | undefined;
  /** Default `true`; `false` hanya untuk test yang tidak ingin menulis backup. */
  readonly backups?: boolean | undefined;
}

class FilesystemToolError extends Error {
  readonly code: string;

  constructor(message: string, code: string) {
    super(message);
    this.name = 'FilesystemToolError';
    this.code = code;
  }
}

function fail(message: string, code: string): never {
  throw new FilesystemToolError(message, code);
}

function errnoCode(error: unknown): string | undefined {
  if (typeof error === 'object' && error !== null && 'code' in error) {
    const code = (error as { readonly code?: unknown }).code;
    return typeof code === 'string' ? code : undefined;
  }

  return undefined;
}

function short(value: string): string {
  return value.length <= 160 ? value : `${value.slice(0, 157)}...`;
}

function sleep(ms: number): Promise<void> {
  return new Promise((resolve) => {
    setTimeout(resolve, ms);
  });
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

function optionalInteger(
  input: Readonly<Record<string, unknown>>,
  name: string,
  minimum: number,
  maximum: number,
): number | undefined {
  const value = input[name];
  if (value === undefined) {
    return undefined;
  }

  if (typeof value !== 'number' || !Number.isInteger(value)) {
    fail(`Field "${name}" harus berupa integer.`, 'ERR_TOOL_INPUT_INVALID');
  }

  return Math.min(maximum, Math.max(minimum, value));
}

function decodeText(bytes: Buffer, relative: string): string {
  if (bytes.includes(0)) {
    fail(
      `File "${short(relative)}" tampak biner (mengandung NUL); tidak dibaca.`,
      'ERR_FILE_BINARY',
    );
  }

  try {
    return new TextDecoder('utf-8', { fatal: true }).decode(bytes);
  } catch {
    fail(`File "${short(relative)}" bukan teks UTF-8 valid; tidak dibaca.`, 'ERR_FILE_BINARY');
  }
}

interface PrefixRead {
  readonly bytes: Buffer;
  readonly size: number;
  readonly truncated: boolean;
}

async function readPrefix(absolute: string, maxBytes: number): Promise<PrefixRead> {
  const handle = await open(absolute, constants.O_RDONLY | NOFOLLOW);

  try {
    const info = await handle.stat();

    if (!info.isFile()) {
      fail('Path bukan file reguler.', 'ERR_NOT_A_FILE');
    }

    const wanted = Math.min(info.size, maxBytes);
    const buffer = Buffer.alloc(wanted);
    let offset = 0;

    while (offset < wanted) {
      const result = await handle.read(buffer, offset, wanted - offset, offset);
      if (result.bytesRead === 0) {
        break;
      }

      offset += result.bytesRead;
    }

    return {
      bytes: offset === wanted ? buffer : buffer.subarray(0, offset),
      size: info.size,
      truncated: info.size > maxBytes,
    };
  } finally {
    await handle.close();
  }
}

interface EditableFile {
  readonly relative: string;
  readonly absolute: string;
  readonly originalText: string;
  text: string;
  readonly mode: number;
  readonly mtimeMs: number;
  readonly size: number;
  /** Stat setelah commit; -1 berarti belum di-commit. */
  committedMtimeMs: number;
  committedSize: number;
}

async function readForEdit(
  workspace: Workspace,
  relativeInput: string,
  maxWriteBytes: number,
): Promise<EditableFile> {
  const target = await workspace.resolve('edit', relativeInput);

  if (target.kind !== 'file') {
    fail(`Path "${short(target.relative)}" bukan file reguler.`, 'ERR_NOT_A_FILE');
  }

  const handle = await open(target.absolute, constants.O_RDONLY | NOFOLLOW);

  try {
    const before = await handle.stat();

    if (!before.isFile()) {
      fail(`Path "${short(target.relative)}" bukan file reguler.`, 'ERR_NOT_A_FILE');
    }

    if (before.size > maxWriteBytes) {
      fail(
        `File "${short(target.relative)}" berukuran ${before.size} byte, melebihi batas edit ${maxWriteBytes} byte.`,
        'ERR_FILE_TOO_LARGE',
      );
    }

    const buffer = await handle.readFile();
    const after = await handle.stat();

    if (
      after.size !== before.size ||
      after.mtimeMs !== before.mtimeMs ||
      buffer.byteLength !== before.size
    ) {
      fail(
        `File "${short(target.relative)}" berubah saat dibaca; edit dibatalkan.`,
        'ERR_FILE_CHANGED',
      );
    }

    const text = decodeText(buffer, target.relative);

    return {
      relative: target.relative,
      absolute: target.absolute,
      originalText: text,
      text,
      mode: (after.mode & 0o777) === 0 ? 0o644 : after.mode & 0o777,
      mtimeMs: after.mtimeMs,
      size: after.size,
      committedMtimeMs: -1,
      committedSize: -1,
    };
  } finally {
    await handle.close();
  }
}

function countOccurrences(text: string, needle: string): number {
  let count = 0;
  let index = 0;

  for (;;) {
    const found = text.indexOf(needle, index);
    if (found === -1) {
      return count;
    }

    count += 1;
    index = found + needle.length;
  }
}

function applyReplacement(
  text: string,
  relative: string,
  oldText: string,
  newText: string,
  replaceAll: boolean,
): string {
  if (oldText.length === 0) {
    fail('oldText tidak boleh kosong.', 'ERR_TOOL_INPUT_INVALID');
  }

  const occurrences = countOccurrences(text, oldText);

  if (occurrences === 0) {
    fail(
      `Konteks tidak ditemukan di "${short(relative)}"; tidak ada perubahan.`,
      'ERR_EDIT_CONTEXT_NOT_FOUND',
    );
  }

  if (occurrences > 1 && !replaceAll) {
    fail(
      `Konteks muncul ${occurrences} kali di "${short(relative)}"; berikan konteks lebih spesifik atau replaceAll=true.`,
      'ERR_EDIT_CONTEXT_AMBIGUOUS',
    );
  }

  if (oldText === newText) {
    fail('oldText dan newText identik; tidak ada perubahan.', 'ERR_EDIT_NO_CHANGE');
  }

  return text.split(oldText).join(newText);
}

async function atomicWrite(absolute: string, content: Buffer, mode: number): Promise<void> {
  const directory = path.dirname(absolute);
  const temporary = path.join(directory, `.velanawa-tmp-${process.pid}-${randomUUID()}`);

  try {
    const handle = await open(temporary, 'wx', mode);

    try {
      await handle.writeFile(content);
      await handle.sync();
    } finally {
      await handle.close();
    }

    // Windows dapat gagal EPERM sesaat (antivirus/locker); coba ulang terbatas.
    for (let attempt = 1; ; attempt += 1) {
      try {
        await rename(temporary, absolute);
        break;
      } catch (error) {
        const code = errnoCode(error);

        if ((code === 'EPERM' || code === 'EACCES') && attempt < 3) {
          await sleep(25 * attempt);
          continue;
        }

        throw error;
      }
    }

    if (process.platform !== 'win32') {
      await chmod(absolute, mode).catch(() => undefined);
    }
  } catch (error) {
    await rm(temporary, { force: true }).catch(() => undefined);
    throw error;
  }
}

async function ensureParentExists(absolute: string, relative: string): Promise<void> {
  const parent = path.dirname(absolute);

  try {
    const info = await lstat(parent);
    if (!info.isDirectory()) {
      fail(`Parent dari "${short(relative)}" bukan direktori.`, 'ERR_PATH_PARENT_NOT_DIRECTORY');
    }
  } catch (error) {
    if (errnoCode(error) === 'ENOENT') {
      fail(
        `Parent dari "${short(relative)}" tidak ada; set createParents=true untuk membuatnya.`,
        'ERR_PATH_PARENT_NOT_FOUND',
      );
    }

    throw error;
  }
}

interface CommitOptions {
  readonly backupStore: BackupStore | undefined;
  readonly signal: AbortSignal;
}

async function commitEditableFile(
  file: EditableFile,
  options: CommitOptions,
): Promise<string | undefined> {
  if (options.signal.aborted) {
    fail('Operasi dibatalkan sebelum menulis.', 'ERR_CANCELLED');
  }

  let fresh;
  try {
    fresh = await lstat(file.absolute);
  } catch {
    fail(`File "${short(file.relative)}" hilang sebelum ditulis.`, 'ERR_FILE_CHANGED');
  }

  if (fresh.isSymbolicLink()) {
    fail(`File "${short(file.relative)}" berubah menjadi symlink; ditolak.`, 'ERR_PATH_SYMLINK');
  }

  if (fresh.size !== file.size || !fresh.isFile() || Math.abs(fresh.mtimeMs - file.mtimeMs) > 1) {
    fail(
      `File "${short(file.relative)}" berubah setelah dibaca; edit dibatalkan.`,
      'ERR_FILE_CHANGED',
    );
  }

  const backup =
    options.backupStore === undefined
      ? undefined
      : await options.backupStore.save(file.absolute, file.relative);

  await atomicWrite(file.absolute, Buffer.from(file.text, 'utf8'), file.mode);

  const written = await lstat(file.absolute);
  file.committedMtimeMs = written.mtimeMs;
  file.committedSize = written.size;

  return backup;
}

interface CommittedFile {
  readonly absolute: string;
  readonly relative: string;
  readonly originalText: string;
  readonly mode: number;
  readonly committedMtimeMs: number;
  readonly committedSize: number;
}

/**
 * Mengembalikan isi asli untuk file yang sudah ditulis patch.
 *
 * Jujur terhadap perubahan eksternal: bila file berubah setelah commit
 * (ukuran/mtime tidak cocok atau menjadi symlink), file TIDAK ditimpa dan
 * dilaporkan sebagai kegagalan rollback. Diekspor untuk test; bukan jalur
 * eksekusi tool.
 */
export async function restoreOriginalFiles(
  files: readonly CommittedFile[],
): Promise<readonly string[]> {
  const failures: string[] = [];

  for (const file of [...files].reverse()) {
    let current;

    try {
      current = await lstat(file.absolute);
    } catch {
      failures.push(`${file.relative} (hilang; tidak bisa dikembalikan)`);
      continue;
    }

    if (
      current.isSymbolicLink() ||
      file.committedMtimeMs < 0 ||
      current.size !== file.committedSize ||
      Math.abs(current.mtimeMs - file.committedMtimeMs) > 1
    ) {
      failures.push(`${file.relative} (berubah setelah patch; tidak ditimpa)`);
      continue;
    }

    try {
      await atomicWrite(file.absolute, Buffer.from(file.originalText, 'utf8'), file.mode);
    } catch {
      failures.push(`${file.relative} (gagal ditulis ulang)`);
    }
  }

  return failures;
}

function compileGlob(glob: string): RegExp {
  let source = '^';

  for (const character of glob) {
    if (character === '*') {
      source += '.*';
    } else if (character === '?') {
      source += '.';
    } else {
      source += character.replace(/[.*+?^${}()|[\]\\]/g, '\\$&');
    }
  }

  return new RegExp(`${source}$`, 'i');
}

function matchesGlob(glob: string, relative: string): boolean {
  const matcher = compileGlob(glob);
  const candidate = glob.includes('/') ? relative : path.posix.basename(relative);
  return matcher.test(candidate);
}

async function* walkFiles(
  directory: string,
  relative: string,
  signal: AbortSignal,
): AsyncGenerator<{ readonly absolute: string; readonly relative: string }, void, unknown> {
  if (signal.aborted) {
    fail('Operasi dibatalkan.', 'ERR_CANCELLED');
  }

  let entries: Dirent[];
  try {
    entries = await readdir(directory, { withFileTypes: true });
  } catch {
    return;
  }

  entries.sort((left, right) => left.name.localeCompare(right.name));

  for (const entry of entries) {
    if (entry.name.startsWith('.') || entry.isSymbolicLink()) {
      continue;
    }

    const absolute = path.join(directory, entry.name);
    const childRelative = relative === '.' ? entry.name : `${relative}/${entry.name}`;

    if (entry.isDirectory()) {
      if (IGNORED_DIRECTORIES.has(entry.name)) {
        continue;
      }

      yield* walkFiles(absolute, childRelative, signal);
      continue;
    }

    if (entry.isFile()) {
      yield { absolute, relative: childRelative };
    }
  }
}

function schema(
  properties: Readonly<Record<string, unknown>>,
  required?: readonly string[],
): AgentToolSchema['inputSchema'] {
  return {
    type: 'object',
    properties,
    ...(required === undefined ? {} : { required }),
    additionalProperties: false,
  };
}

function defineTool(options: {
  readonly name: string;
  readonly description: string;
  readonly inputSchema: Readonly<Record<string, unknown>>;
  readonly permission: ToolDefinition['permission'];
  readonly workspaceRoot: string;
  readonly run: (
    input: Readonly<Record<string, unknown>>,
    context: {
      readonly signal: AbortSignal;
      readonly workspace: string;
    },
  ) => Promise<string>;
}): ToolDefinition {
  return {
    name: options.name,
    description: options.description,
    inputSchema: options.inputSchema,
    permission: options.permission,
    async execute(input, context) {
      try {
        return { output: await options.run(input, context) };
      } catch (error) {
        if (
          error instanceof PathSafetyError ||
          error instanceof FilesystemToolError ||
          error instanceof BackupError
        ) {
          return { output: error.message, isError: true };
        }

        // Error tak terduga bisa memuat path absolut; jangan bocorkan ke model.
        const raw = error instanceof Error ? error.message : String(error);
        const sanitized = raw
          .split(options.workspaceRoot)
          .join('<workspace>')
          .split(options.workspaceRoot.split(path.sep).join('/'))
          .join('<workspace>');
        const code = errnoCode(error) ?? 'unknown';
        const message =
          sanitized.trim().length > 0
            ? truncate(`Operasi filesystem gagal: ${sanitized}`, 300)
            : `Operasi filesystem gagal (${code}).`;

        return { output: message, isError: true };
      }
    },
  };
}

/**
 * Membuat ketujuh tool filesystem.
 *
 * Factory bersifat async karena root workspace di-canonicalize (realpath) satu
 * kali. Tool yang dikembalikan harus didaftarkan ke {@link ToolRegistry}; tidak
 * ada jalan eksekusi lain.
 */
export async function createFilesystemTools(
  options: FilesystemToolOptions,
): Promise<readonly ToolDefinition[]> {
  const workspace = await Workspace.open(options.workspaceRoot);
  const limits: FilesystemLimits = {
    ...DEFAULT_FILESYSTEM_LIMITS,
    ...options.limits,
  };
  const backupStore = options.backups === false ? undefined : new BackupStore(workspace.root);

  return [
    defineTool({
      name: 'list_files',
      description:
        'Mendaftar file/direktori di dalam workspace. Path relatif; direktori umum seperti node_modules dan .git diabaikan.',
      permission: 'read',
      workspaceRoot: workspace.root,
      inputSchema: schema(
        {
          path: { type: 'string', maxLength: 4096 },
          includeHidden: { type: 'boolean' },
          maxDepth: { type: 'integer', minimum: 1, maximum: 16 },
        },
        [],
      ),
      async run(input, context) {
        const start = optionalString(input, 'path') ?? '.';
        const includeHidden = optionalBoolean(input, 'includeHidden') ?? false;
        const requestedDepth = optionalInteger(input, 'maxDepth', 1, 16) ?? 4;
        const maxDepth = Math.min(requestedDepth, limits.maxListDepth);
        const target = await workspace.resolve('list', start);

        if (target.kind !== 'directory') {
          fail(`Path "${short(target.relative)}" bukan direktori.`, 'ERR_NOT_A_DIRECTORY');
        }

        const lines: string[] = [];
        let truncated = false;

        const walk = async (absolute: string, relative: string, depth: number): Promise<void> => {
          if (context.signal.aborted) {
            fail('Operasi dibatalkan.', 'ERR_CANCELLED');
          }

          let entries: Dirent[];
          try {
            entries = await readdir(absolute, { withFileTypes: true });
          } catch {
            return;
          }

          entries.sort((left, right) => left.name.localeCompare(right.name));

          for (const entry of entries) {
            if (lines.length >= limits.maxListEntries) {
              truncated = true;
              return;
            }

            if (!includeHidden && entry.name.startsWith('.')) {
              continue;
            }

            const childRelative = relative === '.' ? entry.name : `${relative}/${entry.name}`;

            if (entry.isSymbolicLink()) {
              let linkTarget = '';
              try {
                linkTarget = await readlink(path.join(absolute, entry.name));
              } catch {
                // Target link tidak terbaca: tampilkan tanpa target.
              }

              lines.push(`l ${childRelative}${linkTarget ? ` -> ${linkTarget}` : ''}`);
              continue;
            }

            if (entry.isDirectory()) {
              if (IGNORED_DIRECTORIES.has(entry.name)) {
                continue;
              }

              lines.push(`d ${childRelative}`);

              if (depth < maxDepth) {
                await walk(path.join(absolute, entry.name), childRelative, depth + 1);
              }

              continue;
            }

            if (entry.isFile()) {
              let size = 0;
              try {
                size = (await lstat(path.join(absolute, entry.name))).size;
              } catch {
                // Ukuran gagal dibaca bukan alasan menggagalkan listing.
              }

              lines.push(`f ${size} ${childRelative}`);
              continue;
            }

            lines.push(`o ${childRelative}`);
          }
        };

        await walk(target.absolute, target.relative, 0);

        return [
          `# list_files ${target.relative} (kedalaman ${maxDepth}, maks ${limits.maxListEntries} entri)`,
          ...lines,
          truncated ? '# terpotong: ya' : '# terpotong: tidak',
        ].join('\n');
      },
    }),

    defineTool({
      name: 'read_file',
      description:
        'Membaca file teks UTF-8 di dalam workspace. File sensitif (.env, private key) dan file biner selalu ditolak.',
      permission: 'read',
      workspaceRoot: workspace.root,
      inputSchema: schema({ path: { type: 'string', minLength: 1, maxLength: 4096 } }, ['path']),
      async run(input) {
        const relative = stringField(input, 'path');
        const target = await workspace.resolve('read', relative);

        if (target.kind !== 'file') {
          fail(`Path "${short(target.relative)}" bukan file reguler.`, 'ERR_NOT_A_FILE');
        }

        const read = await readPrefix(target.absolute, limits.maxReadBytes);
        const limited = truncateUtf8Bytes(read.bytes, limits.maxReadBytes);
        const text = decodeText(limited.bytes, target.relative);
        const note = read.truncated
          ? `, ditampilkan ${limited.bytes.byteLength} dari ${read.size} byte pertama`
          : '';

        return `# read_file: ${target.relative} (${read.size} byte${note})\n${text}`;
      },
    }),

    defineTool({
      name: 'search_text',
      description:
        'Mencari teks literal di file workspace. Direktori build/node_modules/.git dan file sensitif/biner dilewati. Mendukung glob nama file sederhana.',
      permission: 'read',
      workspaceRoot: workspace.root,
      inputSchema: schema(
        {
          query: { type: 'string', minLength: 1, maxLength: 200 },
          path: { type: 'string', maxLength: 4096 },
          include: { type: 'string', maxLength: 200 },
          caseSensitive: { type: 'boolean' },
          maxResults: { type: 'integer', minimum: 1, maximum: 500 },
        },
        ['query'],
      ),
      async run(input, context) {
        const query = stringField(input, 'query');
        if (query.trim().length === 0) {
          fail('Query pencarian tidak boleh kosong.', 'ERR_TOOL_INPUT_INVALID');
        }

        const caseSensitive = optionalBoolean(input, 'caseSensitive') ?? false;
        const include = optionalString(input, 'include');
        const requested = optionalInteger(input, 'maxResults', 1, 500) ?? limits.maxSearchResults;
        const maxResults = Math.min(requested, limits.maxSearchResults);
        const start = optionalString(input, 'path') ?? '.';
        const target = await workspace.resolve('list', start);
        const needle = caseSensitive ? query : query.toLowerCase();

        const results: string[] = [];
        let skippedLarge = 0;
        let skippedBinary = 0;
        let truncated = false;

        const searchFile = async (file: {
          readonly absolute: string;
          readonly relative: string;
        }): Promise<void> => {
          if (results.length >= maxResults) {
            truncated = true;
            return;
          }

          if (
            isSensitivePath(file.relative) ||
            (include !== undefined && !matchesGlob(include, file.relative))
          ) {
            return;
          }

          let info;
          try {
            info = await lstat(file.absolute);
          } catch {
            return;
          }

          if (!info.isFile()) {
            return;
          }

          if (info.size > limits.maxSearchFileBytes) {
            skippedLarge += 1;
            return;
          }

          const read = await readPrefix(file.absolute, limits.maxSearchFileBytes);
          if (read.truncated) {
            skippedLarge += 1;
            return;
          }

          let text: string;
          try {
            text = decodeText(read.bytes, file.relative);
          } catch {
            skippedBinary += 1;
            return;
          }

          const lines = text.split('\n');

          for (const [index, line] of lines.entries()) {
            if (results.length >= maxResults) {
              truncated = true;
              return;
            }

            if (context.signal.aborted) {
              fail('Operasi dibatalkan.', 'ERR_CANCELLED');
            }

            const haystack = caseSensitive ? line : line.toLowerCase();
            if (!haystack.includes(needle)) {
              continue;
            }

            const cleaned = line.endsWith('\r') ? line.slice(0, -1) : line;
            results.push(`${file.relative}:${index + 1}: ${truncate(cleaned.trim(), 300)}`);
          }
        };

        if (target.kind === 'file') {
          await searchFile({ absolute: target.absolute, relative: target.relative });
        } else if (target.kind === 'directory') {
          for await (const file of walkFiles(target.absolute, target.relative, context.signal)) {
            if (results.length >= maxResults) {
              truncated = true;
              break;
            }

            await searchFile(file);
          }
        } else {
          fail(`Path "${short(target.relative)}" tidak dapat dicari.`, 'ERR_NOT_A_FILE');
        }

        const header = `# search_text "${short(query)}" di ${target.relative} (${results.length} hasil${
          truncated ? ', dibatasi' : ''
        })`;
        const footer: string[] = [];

        if (skippedLarge > 0) {
          footer.push(
            `# dilewati ${skippedLarge} file besar (> ${limits.maxSearchFileBytes} byte)`,
          );
        }

        if (skippedBinary > 0) {
          footer.push(`# dilewati ${skippedBinary} file biner/non-UTF-8`);
        }

        if (results.length === 0) {
          return [header, 'Tidak ada hasil.', ...footer].join('\n');
        }

        return [header, ...results, ...footer].join('\n');
      },
    }),

    defineTool({
      name: 'create_file',
      description:
        'Membuat file teks baru di dalam workspace (gagal bila sudah ada). Menghasilkan diff file baru.',
      permission: 'create',
      workspaceRoot: workspace.root,
      inputSchema: schema(
        {
          path: { type: 'string', minLength: 1, maxLength: 4096 },
          content: { type: 'string' },
          createParents: { type: 'boolean' },
        },
        ['path', 'content'],
      ),
      async run(input, context) {
        const relative = stringField(input, 'path');
        const content = stringField(input, 'content');
        const createParents = optionalBoolean(input, 'createParents') ?? true;

        if (content.includes('\0')) {
          fail('Konten berisi NUL; tool ini hanya untuk file teks.', 'ERR_CONTENT_BINARY');
        }

        const bytes = Buffer.from(content, 'utf8');
        if (bytes.byteLength > limits.maxWriteBytes) {
          fail(
            `Konten ${bytes.byteLength} byte melebihi batas tulis ${limits.maxWriteBytes} byte.`,
            'ERR_FILE_TOO_LARGE',
          );
        }

        const target = await workspace.resolve('create', relative);

        if (createParents) {
          await mkdir(path.dirname(target.absolute), { recursive: true, mode: 0o755 });
        } else {
          await ensureParentExists(target.absolute, target.relative);
        }

        if (context.signal.aborted) {
          fail('Operasi dibatalkan.', 'ERR_CANCELLED');
        }

        let handle;
        try {
          handle = await open(target.absolute, 'wx', 0o644);
        } catch (error) {
          if (errnoCode(error) === 'EEXIST') {
            // File dibuat pihak lain setelah validasi; JANGAN menghapusnya.
            fail(
              `Path "${short(target.relative)}" sudah ada; gunakan edit_file.`,
              'ERR_PATH_EXISTS',
            );
          }

          throw error;
        }

        try {
          await handle.writeFile(bytes);
          await handle.sync();
        } catch (error) {
          await handle.close().catch(() => undefined);
          handle = undefined;
          // Hapus hanya file parsial buatan kita sendiri.
          await rm(target.absolute, { force: true }).catch(() => undefined);
          throw error;
        } finally {
          await handle?.close().catch(() => undefined);
        }

        const diff = createUnifiedDiff('', content, target.relative, { newFile: true });
        const lineCount = content.length === 0 ? 0 : content.split('\n').length;

        return `Dibuat: ${target.relative} (${bytes.byteLength} byte, ${lineCount} baris)\n\n${diff.text}`;
      },
    }),

    defineTool({
      name: 'edit_file',
      description:
        'Mengganti teks persis di satu file. Konteks harus cocok; bila muncul lebih dari sekali, gunakan replaceAll=true. Menghasilkan diff dan backup.',
      permission: 'edit',
      workspaceRoot: workspace.root,
      inputSchema: schema(
        {
          path: { type: 'string', minLength: 1, maxLength: 4096 },
          oldText: { type: 'string', minLength: 1 },
          newText: { type: 'string' },
          replaceAll: { type: 'boolean' },
        },
        ['path', 'oldText', 'newText'],
      ),
      async run(input, context) {
        const relative = stringField(input, 'path');
        const oldText = stringField(input, 'oldText');
        const newText = stringField(input, 'newText');
        const replaceAll = optionalBoolean(input, 'replaceAll') ?? false;

        const file = await readForEdit(workspace, relative, limits.maxWriteBytes);
        file.text = applyReplacement(file.text, file.relative, oldText, newText, replaceAll);

        const updatedBytes = Buffer.from(file.text, 'utf8');
        if (updatedBytes.byteLength > limits.maxWriteBytes) {
          fail(
            `Hasil edit ${updatedBytes.byteLength} byte melebihi batas tulis ${limits.maxWriteBytes} byte.`,
            'ERR_FILE_TOO_LARGE',
          );
        }

        const diff = createUnifiedDiff(file.originalText, file.text, file.relative);
        const backup = await commitEditableFile(file, {
          backupStore,
          signal: context.signal,
        });

        return [
          `Diubah: ${file.relative} (+${diff.added} -${diff.removed})`,
          ...(backup === undefined ? [] : [`Backup: ${backup}`]),
          '',
          diff.text,
        ].join('\n');
      },
    }),

    defineTool({
      name: 'apply_patch',
      description:
        'Menerapkan beberapa penggantian teks sekaligus (multi-file). Semua konteks divalidasi lebih dulu; bila satu gagal, tidak ada file yang ditulis. Menghasilkan diff dan backup.',
      permission: 'edit',
      workspaceRoot: workspace.root,
      inputSchema: schema(
        {
          patches: {
            type: 'array',
            minItems: 1,
            maxItems: 20,
            items: {
              type: 'object',
              properties: {
                path: { type: 'string', minLength: 1, maxLength: 4096 },
                oldText: { type: 'string', minLength: 1 },
                newText: { type: 'string' },
                replaceAll: { type: 'boolean' },
              },
              required: ['path', 'oldText', 'newText'],
              additionalProperties: false,
            },
          },
          dryRun: { type: 'boolean' },
        },
        ['patches'],
      ),
      async run(input, context) {
        const rawPatches = input.patches;

        if (!Array.isArray(rawPatches) || rawPatches.length === 0) {
          fail('patches harus berupa array tidak kosong.', 'ERR_TOOL_INPUT_INVALID');
        }

        if (rawPatches.length > limits.maxPatchFiles) {
          fail(
            `Jumlah patch ${rawPatches.length} melebihi batas ${limits.maxPatchFiles}.`,
            'ERR_TOOL_INPUT_INVALID',
          );
        }

        const dryRun = optionalBoolean(input, 'dryRun') ?? false;
        const files = new Map<string, EditableFile>();

        for (const rawPatch of rawPatches) {
          if (typeof rawPatch !== 'object' || rawPatch === null || Array.isArray(rawPatch)) {
            fail('Setiap patch harus berupa objek.', 'ERR_TOOL_INPUT_INVALID');
          }

          const patch = rawPatch as Record<string, unknown>;
          const pathValue = stringField(patch, 'path');
          const oldText = stringField(patch, 'oldText');
          const newText = stringField(patch, 'newText');
          const replaceAll = optionalBoolean(patch, 'replaceAll') ?? false;
          const normalized = normalizeRelativePath(pathValue);
          const key = process.platform === 'win32' ? normalized.toLowerCase() : normalized;

          let file = files.get(key);

          if (file === undefined) {
            file = await readForEdit(workspace, normalized, limits.maxWriteBytes);
            files.set(key, file);
          }

          file.text = applyReplacement(file.text, file.relative, oldText, newText, replaceAll);
        }

        const changed = [...files.values()].filter((file) => file.text !== file.originalText);

        for (const file of changed) {
          if (Buffer.byteLength(file.text, 'utf8') > limits.maxWriteBytes) {
            fail(
              `Hasil patch "${short(file.relative)}" melebihi batas tulis ${limits.maxWriteBytes} byte.`,
              'ERR_FILE_TOO_LARGE',
            );
          }
        }

        const diffs = changed.map((file) => ({
          file,
          diff: createUnifiedDiff(file.originalText, file.text, file.relative),
        }));

        if (diffs.length === 0) {
          fail('Patch tidak menghasilkan perubahan.', 'ERR_EDIT_NO_CHANGE');
        }

        if (dryRun) {
          return [
            `Dry run: ${diffs.length} file akan diubah; tidak ada yang ditulis.`,
            '',
            ...diffs.map((entry) => entry.diff.text),
          ].join('\n');
        }

        const applied: EditableFile[] = [];
        const backups = new Map<string, string>();

        try {
          for (const { file } of diffs) {
            const backup = await commitEditableFile(file, {
              backupStore,
              signal: context.signal,
            });

            applied.push(file);
            if (backup !== undefined) {
              backups.set(file.relative, backup);
            }
          }
        } catch (error) {
          const rollbackFailures = await restoreOriginalFiles(applied);

          const reason = error instanceof Error ? error.message : 'kegagalan yang tidak dikenali';
          const rollbackNote =
            rollbackFailures.length === 0
              ? 'File yang sempat ditulis sudah dikembalikan.'
              : `Rollback tidak lengkap: ${rollbackFailures.join(', ')}. Backup tetap tersedia.`;

          fail(`Patch gagal: ${reason}. ${rollbackNote}`, 'ERR_PATCH_FAILED');
        }

        const summary = diffs.map(({ file, diff }) => {
          const backup = backups.get(file.relative);
          return `- ${file.relative} (+${diff.added} -${diff.removed})${
            backup === undefined ? '' : ` backup: ${backup}`
          }`;
        });

        return [
          `Patch diterapkan: ${diffs.length} file`,
          ...summary,
          '',
          ...diffs.map((entry) => entry.diff.text),
        ].join('\n');
      },
    }),

    defineTool({
      name: 'delete_file',
      description:
        'Menghapus satu file di dalam workspace. Operasi ini memerlukan approval (policy ask) dan membuat backup lebih dulu.',
      permission: 'delete',
      workspaceRoot: workspace.root,
      inputSchema: schema({ path: { type: 'string', minLength: 1, maxLength: 4096 } }, ['path']),
      async run(input) {
        const relative = stringField(input, 'path');
        const target = await workspace.resolve('delete', relative);

        if (target.kind !== 'file') {
          fail(
            `Path "${short(target.relative)}" bukan file; hanya file yang bisa dihapus.`,
            'ERR_NOT_A_FILE',
          );
        }

        const info = await lstat(target.absolute);

        if (!info.isFile()) {
          fail(`Path "${short(target.relative)}" bukan file reguler.`, 'ERR_NOT_A_FILE');
        }

        if (info.isSymbolicLink()) {
          fail(
            `Path "${short(target.relative)}" adalah symlink; penghapusan ditolak.`,
            'ERR_PATH_SYMLINK',
          );
        }

        if (info.size > limits.maxWriteBytes) {
          fail(
            `File "${short(target.relative)}" berukuran ${info.size} byte, melebihi batas hapus ${limits.maxWriteBytes} byte.`,
            'ERR_FILE_TOO_LARGE',
          );
        }

        const backup =
          backupStore === undefined
            ? undefined
            : await backupStore.save(target.absolute, target.relative);

        // Verifikasi ulang sesaat sebelum unlink untuk mengecilkan jendela TOCTOU.
        let before;
        try {
          before = await lstat(target.absolute);
        } catch {
          fail(`File "${short(target.relative)}" berubah sebelum dihapus.`, 'ERR_FILE_CHANGED');
        }

        if (
          before.isSymbolicLink() ||
          !before.isFile() ||
          before.size !== info.size ||
          Math.abs(before.mtimeMs - info.mtimeMs) > 1
        ) {
          fail(`File "${short(target.relative)}" berubah sebelum dihapus.`, 'ERR_FILE_CHANGED');
        }

        await unlink(target.absolute);

        try {
          await lstat(target.absolute);
          fail(`Path "${short(target.relative)}" masih ada setelah dihapus.`, 'ERR_DELETE_FAILED');
        } catch (error) {
          if (errnoCode(error) !== 'ENOENT') {
            throw error;
          }
        }

        return `Dihapus: ${target.relative} (${info.size} byte${
          backup === undefined ? '' : `, backup: ${backup}`
        })`;
      },
    }),
  ];
}

/**
 * Mendaftarkan seluruh tool filesystem ke registry.
 *
 * Async karena root workspace di-canonicalize. Duplikat nama akan ditolak oleh
 * registry.
 */
export async function registerFilesystemTools(
  registry: ToolRegistry,
  options: FilesystemToolOptions,
): Promise<void> {
  const tools = await createFilesystemTools(options);
  registry.registerAll(tools);
}
