// © 2026 Velanawa · Dibuat oleh Xavier · All Rights Reserved · VLNW-XVR-20261214

import type { Stats } from 'node:fs';
import { lstat, readdir, readFile } from 'node:fs/promises';
import { join } from 'node:path';

import { hasTerminalControl } from '../shared/terminal.js';

/**
 * Discovery dan parser Skills (Rilis stabil, `panduan skills dan MCP`).
 *
 * Skill hanyalah instruksi + referensi tambahan; tidak ada script yang
 * dijalankan otomatis. Format yang didukung:
 *
 * ```text
 * .velanawa/skills/<nama>/SKILL.md      (project, trust: untrusted)
 * <configDir>/skills/<nama>/SKILL.md    (user, trust: trusted)
 * ```
 *
 * `SKILL.md` wajib diawali frontmatter sederhana `---` ... `---` dengan
 * metadata `name`, `description`, `allowed-tools`, dan opsional `version`.
 * Source/trust TIDAK pernah dibaca dari file: selalu ditentukan dari lokasi
 * penemuan agar skill project tidak bisa mengaku tepercaya.
 *
 * Validasi mencakup nama folder/nama skill, ukuran file, karakter kontrol,
 * symlink (ditolak), jumlah skill, dan daftar `references/*.md` (hanya
 * di-stat, isinya tidak dimuat otomatis).
 */

export const PROJECT_SKILLS_DIRECTORY = '.velanawa/skills';
export const SKILL_FILE_NAME = 'SKILL.md';
export const SKILL_REFERENCES_DIRECTORY = 'references';
export const SKILL_NAME_PATTERN = /^[a-z0-9][a-z0-9-]{0,63}$/;
export const SKILL_VERSION_PATTERN = /^[0-9A-Za-z][0-9A-Za-z.+_-]{0,39}$/;
export const SKILL_TOOL_NAME_PATTERN = /^[a-z][a-z0-9_]{0,63}$/;

const FRONTMATTER_KEYS = new Set(['name', 'description', 'version', 'allowed-tools']);

export type SkillSource = 'project' | 'user';
export type SkillTrust = 'untrusted' | 'trusted';

export interface SkillLimits {
  /** Jumlah maksimum skill valid yang dimuat dari semua lokasi. */
  readonly maxSkills: number;
  /** Ukuran maksimum `SKILL.md` dalam byte. */
  readonly maxFileBytes: number;
  /** Panjang maksimum isi instruksi yang disimpan untuk konteks. */
  readonly maxBodyChars: number;
  /** Panjang maksimum deskripsi. */
  readonly maxDescriptionChars: number;
  /** Jumlah maksimum tool pada `allowed-tools`. */
  readonly maxAllowedTools: number;
  /** Jumlah maksimum file referensi per skill. */
  readonly maxReferences: number;
  /** Ukuran maksimum satu file referensi dalam byte (divalidasi via stat). */
  readonly maxReferenceBytes: number;
}

export const DEFAULT_SKILL_LIMITS: SkillLimits = Object.freeze({
  maxSkills: 64,
  maxFileBytes: 64 * 1024,
  maxBodyChars: 16_000,
  maxDescriptionChars: 500,
  maxAllowedTools: 32,
  maxReferences: 32,
  maxReferenceBytes: 64 * 1024,
});

export interface SkillReference {
  /** Nama file relatif di dalam `references/` (hanya `.md`). */
  readonly name: string;
  readonly bytes: number;
}

export interface Skill {
  readonly name: string;
  readonly description: string;
  readonly version?: string | undefined;
  readonly allowedTools: readonly string[];
  readonly source: SkillSource;
  readonly trust: SkillTrust;
  readonly body: string;
  readonly bodyTruncated: boolean;
  readonly references: readonly SkillReference[];
  /** Path tampilan: relatif untuk project, absolut untuk user. */
  readonly path: string;
}

export interface SkillDiagnostic {
  readonly source: SkillSource;
  readonly name: string;
  readonly path: string;
  readonly reason: string;
}

export interface SkillDiscovery {
  readonly skills: readonly Skill[];
  readonly invalid: readonly SkillDiagnostic[];
  readonly searchedDirectories: {
    readonly project: string;
    readonly user: string;
  };
}

export interface DiscoverSkillsOptions {
  readonly workspaceRoot: string;
  readonly configDir: string;
  readonly limits?: Partial<SkillLimits> | undefined;
}

export class SkillError extends Error {
  readonly code: string;

  constructor(message: string, code: string) {
    super(message);
    this.name = 'SkillError';
    this.code = code;
  }
}

/** Trust ditentukan dari lokasi, bukan dari klaim di dalam file. */
export function trustForSource(source: SkillSource): SkillTrust {
  return source === 'user' ? 'trusted' : 'untrusted';
}

function errnoCode(error: unknown): string | undefined {
  if (typeof error === 'object' && error !== null && 'code' in error) {
    const code = (error as { readonly code?: unknown }).code;
    return typeof code === 'string' ? code : undefined;
  }

  return undefined;
}

/** Menghapus kutip pembungkus sederhana pada nilai metadata. */
function unquote(value: string): string {
  if (value.length >= 2) {
    const first = value[0];
    const last = value.at(-1);
    if ((first === '"' && last === '"') || (first === "'" && last === "'")) {
      return value.slice(1, -1);
    }
  }

  return value;
}

export interface ParseSkillOptions {
  readonly folderName: string;
  readonly source: SkillSource;
  readonly path: string;
  readonly references?: readonly SkillReference[] | undefined;
  readonly limits?: Partial<SkillLimits> | undefined;
}

/**
 * Mem-parse dan memvalidasi isi `SKILL.md`.
 *
 * Melempar {@link SkillError} bila frontmatter, metadata, atau isi tidak
 * memenuhi format. Tidak ada eksekusi apa pun di sini.
 */
export function parseSkillDocument(raw: string, options: ParseSkillOptions): Skill {
  const limits: SkillLimits = { ...DEFAULT_SKILL_LIMITS, ...options.limits };
  const normalized = raw.replace(/^\uFEFF/, '').replace(/\r\n?/g, '\n');
  const lines = normalized.split('\n');

  if ((lines[0] ?? '').trim() !== '---') {
    throw new SkillError(
      'SKILL.md harus diawali frontmatter "---" berisi metadata.',
      'ERR_SKILL_FRONTMATTER',
    );
  }

  let end = -1;
  for (let index = 1; index < lines.length; index += 1) {
    if ((lines[index] ?? '').trim() === '---') {
      end = index;
      break;
    }
  }

  if (end < 0) {
    throw new SkillError(
      'Frontmatter SKILL.md tidak ditutup dengan "---".',
      'ERR_SKILL_FRONTMATTER',
    );
  }

  const metadata = new Map<string, string>();
  for (let index = 1; index < end; index += 1) {
    const line = (lines[index] ?? '').trim();
    if (line.length === 0) {
      continue;
    }

    const match = /^([a-z][a-z0-9-]*):(.*)$/.exec(line);
    if (match === null) {
      throw new SkillError(
        `Baris frontmatter tidak valid (baris ${index + 1}); gunakan format "kunci: nilai".`,
        'ERR_SKILL_FRONTMATTER',
      );
    }

    const key = match[1] ?? '';
    const value = unquote((match[2] ?? '').trim());
    if (!FRONTMATTER_KEYS.has(key)) {
      throw new SkillError(`Metadata tidak dikenal: "${key}".`, 'ERR_SKILL_METADATA');
    }

    if (metadata.has(key)) {
      throw new SkillError(`Metadata duplikat: "${key}".`, 'ERR_SKILL_METADATA');
    }

    if (hasTerminalControl(value)) {
      throw new SkillError(
        `Metadata "${key}" mengandung karakter kontrol atau arah teks terlarang.`,
        'ERR_SKILL_METADATA',
      );
    }

    metadata.set(key, value);
  }

  const name = metadata.get('name') ?? '';
  if (name.length === 0) {
    throw new SkillError('Metadata "name" wajib diisi.', 'ERR_SKILL_METADATA');
  }

  if (!SKILL_NAME_PATTERN.test(name)) {
    throw new SkillError(
      'Metadata "name" harus huruf kecil, angka, atau "-" (maksimal 64 karakter).',
      'ERR_SKILL_METADATA',
    );
  }

  if (name !== options.folderName) {
    throw new SkillError(
      `Metadata "name" (${name}) harus sama dengan nama folder (${options.folderName}).`,
      'ERR_SKILL_NAME_MISMATCH',
    );
  }

  const description = metadata.get('description') ?? '';
  if (description.length === 0) {
    throw new SkillError('Metadata "description" wajib diisi.', 'ERR_SKILL_METADATA');
  }

  if (description.length > limits.maxDescriptionChars) {
    throw new SkillError(
      `Metadata "description" melebihi ${limits.maxDescriptionChars} karakter.`,
      'ERR_SKILL_METADATA',
    );
  }

  const version = metadata.get('version');
  if (version !== undefined) {
    if (version.length === 0 || !SKILL_VERSION_PATTERN.test(version)) {
      throw new SkillError('Metadata "version" tidak valid (contoh: 1.0.0).', 'ERR_SKILL_METADATA');
    }
  }

  if (!metadata.has('allowed-tools')) {
    throw new SkillError(
      'Metadata "allowed-tools" wajib ada (nilai boleh kosong).',
      'ERR_SKILL_METADATA',
    );
  }

  const allowedRaw = metadata.get('allowed-tools') ?? '';
  const allowedTools: string[] = [];
  if (allowedRaw.length > 0) {
    for (const piece of allowedRaw.split(',')) {
      const tool = piece.trim();
      if (!SKILL_TOOL_NAME_PATTERN.test(tool)) {
        throw new SkillError(
          `Nama tool pada "allowed-tools" tidak valid: "${tool}".`,
          'ERR_SKILL_METADATA',
        );
      }

      if (allowedTools.includes(tool)) {
        throw new SkillError(
          `Nama tool duplikat pada "allowed-tools": "${tool}".`,
          'ERR_SKILL_METADATA',
        );
      }

      allowedTools.push(tool);
    }
  }

  if (allowedTools.length > limits.maxAllowedTools) {
    throw new SkillError(
      `"allowed-tools" melebihi ${limits.maxAllowedTools} tool.`,
      'ERR_SKILL_METADATA',
    );
  }

  const rawBody = lines
    .slice(end + 1)
    .join('\n')
    .trim();
  if (rawBody.length === 0) {
    throw new SkillError('Isi instruksi SKILL.md kosong.', 'ERR_SKILL_BODY');
  }

  if (hasTerminalControl(rawBody)) {
    throw new SkillError(
      'Isi SKILL.md mengandung karakter kontrol atau arah teks terlarang.',
      'ERR_SKILL_BODY',
    );
  }

  const bodyTruncated = rawBody.length > limits.maxBodyChars;
  const body = bodyTruncated ? rawBody.slice(0, limits.maxBodyChars).trimEnd() : rawBody;

  return {
    name,
    description,
    ...(version === undefined ? {} : { version }),
    allowedTools,
    source: options.source,
    trust: trustForSource(options.source),
    body,
    bodyTruncated,
    references: options.references ?? [],
    path: options.path,
  };
}

async function lstatIfExists(target: string): Promise<Stats | null> {
  try {
    return await lstat(target);
  } catch (error) {
    if (errnoCode(error) === 'ENOENT') {
      return null;
    }

    throw error;
  }
}

async function inspectReferences(skillDir: string, limits: SkillLimits): Promise<SkillReference[]> {
  const refDir = join(skillDir, SKILL_REFERENCES_DIRECTORY);

  let stats: Stats | null;
  try {
    stats = await lstatIfExists(refDir);
  } catch {
    throw new SkillError('Direktori references tidak dapat diperiksa.', 'ERR_SKILL_REFERENCES');
  }

  if (stats === null) {
    return [];
  }

  if (stats.isSymbolicLink()) {
    throw new SkillError('Direktori references berupa symlink; ditolak.', 'ERR_SKILL_REFERENCES');
  }

  if (!stats.isDirectory()) {
    throw new SkillError('"references" harus berupa direktori.', 'ERR_SKILL_REFERENCES');
  }

  let entries: string[];
  try {
    entries = await readdir(refDir);
  } catch {
    throw new SkillError('Direktori references tidak dapat dibaca.', 'ERR_SKILL_REFERENCES');
  }

  entries.sort();
  const references: SkillReference[] = [];

  for (const name of entries) {
    if (!name.toLowerCase().endsWith('.md')) {
      continue;
    }

    if (hasTerminalControl(name)) {
      throw new SkillError(
        'Nama file referensi mengandung karakter terlarang.',
        'ERR_SKILL_REFERENCES',
      );
    }

    let info: Stats;
    try {
      info = await lstat(join(refDir, name));
    } catch {
      throw new SkillError(
        `File referensi "${name}" tidak dapat diperiksa.`,
        'ERR_SKILL_REFERENCES',
      );
    }

    if (info.isSymbolicLink()) {
      throw new SkillError(
        `File referensi "${name}" berupa symlink; ditolak.`,
        'ERR_SKILL_REFERENCES',
      );
    }

    if (!info.isFile()) {
      continue;
    }

    if (info.size > limits.maxReferenceBytes) {
      throw new SkillError(
        `File referensi "${name}" melebihi ${limits.maxReferenceBytes} byte.`,
        'ERR_SKILL_REFERENCES',
      );
    }

    if (references.length >= limits.maxReferences) {
      throw new SkillError(
        `Jumlah file referensi melebihi ${limits.maxReferences}.`,
        'ERR_SKILL_REFERENCES',
      );
    }

    references.push({ name, bytes: info.size });
  }

  return references;
}

interface ScanState {
  readonly limits: SkillLimits;
  readonly skills: Skill[];
  readonly invalid: SkillDiagnostic[];
  readonly seen: Map<string, SkillSource>;
}

async function scanRoot(
  root: string,
  displayRoot: string,
  source: SkillSource,
  state: ScanState,
): Promise<void> {
  const rootDiagnostic = (reason: string): void => {
    state.invalid.push({ source, name: '(root)', path: displayRoot, reason });
  };

  let rootStats: Stats | null;
  try {
    rootStats = await lstatIfExists(root);
  } catch {
    rootDiagnostic('direktori skills tidak dapat diperiksa');
    return;
  }

  if (rootStats === null) {
    return;
  }

  if (rootStats.isSymbolicLink()) {
    rootDiagnostic('direktori skills berupa symlink; dilewati');
    return;
  }

  if (!rootStats.isDirectory()) {
    rootDiagnostic('direktori skills bukan direktori; dilewati');
    return;
  }

  let entries: string[];
  try {
    entries = await readdir(root);
  } catch {
    rootDiagnostic('direktori skills tidak dapat dibaca');
    return;
  }

  entries.sort();

  for (const folderName of entries) {
    if (state.skills.length >= state.limits.maxSkills) {
      state.invalid.push({
        source,
        name: folderName,
        path: join(displayRoot, folderName),
        reason: `batas jumlah skill (${state.limits.maxSkills}) tercapai; entri dilewati`,
      });
      continue;
    }

    const dir = join(root, folderName);
    const displayDir = join(displayRoot, folderName);

    let dirStats: Stats;
    try {
      const info = await lstat(dir);
      if (info.isSymbolicLink()) {
        if (SKILL_NAME_PATTERN.test(folderName)) {
          state.invalid.push({
            source,
            name: folderName,
            path: displayDir,
            reason: 'folder skill berupa symlink; dilewati',
          });
        }
        continue;
      }

      if (!info.isDirectory()) {
        continue;
      }

      dirStats = info;
    } catch {
      if (SKILL_NAME_PATTERN.test(folderName)) {
        state.invalid.push({
          source,
          name: folderName,
          path: displayDir,
          reason: 'folder skill tidak dapat diperiksa',
        });
      }
      continue;
    }

    void dirStats;

    if (!SKILL_NAME_PATTERN.test(folderName)) {
      state.invalid.push({
        source,
        name: folderName,
        path: displayDir,
        reason: 'nama folder tidak valid (huruf kecil, angka, atau "-", maksimal 64 karakter)',
      });
      continue;
    }

    const skillFile = join(dir, SKILL_FILE_NAME);
    const displayFile = join(displayDir, SKILL_FILE_NAME);

    try {
      const fileStats = await lstatIfExists(skillFile);
      if (fileStats === null) {
        state.invalid.push({
          source,
          name: folderName,
          path: displayFile,
          reason: 'SKILL.md tidak ditemukan',
        });
        continue;
      }

      if (fileStats.isSymbolicLink()) {
        state.invalid.push({
          source,
          name: folderName,
          path: displayFile,
          reason: 'SKILL.md berupa symlink; ditolak',
        });
        continue;
      }

      if (!fileStats.isFile()) {
        state.invalid.push({
          source,
          name: folderName,
          path: displayFile,
          reason: 'SKILL.md bukan file biasa',
        });
        continue;
      }

      if (fileStats.size > state.limits.maxFileBytes) {
        state.invalid.push({
          source,
          name: folderName,
          path: displayFile,
          reason: `ukuran SKILL.md melebihi ${state.limits.maxFileBytes} byte`,
        });
        continue;
      }

      const existingSource = state.seen.get(folderName);
      if (existingSource !== undefined) {
        state.invalid.push({
          source,
          name: folderName,
          path: displayFile,
          reason: `nama skill sudah dipakai skill ${existingSource}; entri ini dilewati`,
        });
        continue;
      }

      let raw: string;
      try {
        raw = await readFile(skillFile, 'utf8');
      } catch {
        state.invalid.push({
          source,
          name: folderName,
          path: displayFile,
          reason: 'SKILL.md tidak dapat dibaca',
        });
        continue;
      }

      const references = await inspectReferences(dir, state.limits);
      const skill = parseSkillDocument(raw, {
        folderName,
        source,
        path: displayFile,
        references,
        limits: state.limits,
      });

      state.seen.set(skill.name, source);
      state.skills.push(skill);
    } catch (error) {
      const reason =
        error instanceof SkillError
          ? error.message
          : 'skill tidak dapat diproses karena kesalahan filesystem';
      state.invalid.push({ source, name: folderName, path: displayFile, reason });
    }
  }
}

/**
 * Menemukan, memvalidasi, dan memuat seluruh skill yang tersedia.
 *
 * Urutan pemindaian: skill user lebih dulu, lalu project. Bila nama sama,
 * skill user yang dipakai dan entri project dilaporkan sebagai diagnostik.
 * Fungsi ini tidak pernah menjalankan script atau mengubah file apa pun.
 */
export async function discoverSkills(options: DiscoverSkillsOptions): Promise<SkillDiscovery> {
  const limits: SkillLimits = { ...DEFAULT_SKILL_LIMITS, ...options.limits };
  const projectRoot = join(options.workspaceRoot, '.velanawa', 'skills');
  const userRoot = join(options.configDir, 'skills');

  const state: ScanState = { limits, skills: [], invalid: [], seen: new Map() };

  await scanRoot(userRoot, userRoot, 'user', state);
  await scanRoot(projectRoot, PROJECT_SKILLS_DIRECTORY, 'project', state);

  state.skills.sort((a, b) => a.name.localeCompare(b.name));
  state.invalid.sort((a, b) => a.name.localeCompare(b.name) || a.source.localeCompare(b.source));

  return {
    skills: state.skills,
    invalid: state.invalid,
    searchedDirectories: { project: PROJECT_SKILLS_DIRECTORY, user: userRoot },
  };
}
