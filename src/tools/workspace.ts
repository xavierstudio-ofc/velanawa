// © 2026 Velanawa · Dibuat oleh Xavier · All Rights Reserved · VLNW-XVR-20261214

import { lstat, realpath } from 'node:fs/promises';
import path from 'node:path';

/**
 * Path safety untuk semua tool filesystem.
 *
 * Semua path dari model adalah data tidak tepercaya. Aturan di modul ini:
 * - path tool selalu relatif terhadap workspace (path absolut ditolak);
 * - pemisah `/` dan `\` diperlakukan sama agar konsisten lintas OS;
 * - `..`, karakter kontrol, nama device Windows, dan karakter yang tidak valid
 *   di Windows ditolak;
 * - symlink di-resolve untuk operasi baca; hasil resolve wajib tetap di dalam
 *   workspace;
 * - operasi tulis/hapus menolak symlink pada target maupun parent;
 * - file sensitif (`.env`, private key, metadata `.git`, dll.) tidak disentuh.
 */

const MAX_PATH_LENGTH = 4_096;
const MAX_SEGMENT_LENGTH = 255;

// eslint-disable-next-line no-control-regex -- sengaja menolak karakter kontrol pada path.
const CONTROL_CHARACTERS = /[\u0000-\u001f\u007f]/;
const BIDI_OVERRIDES = /[\u202a-\u202e\u2066-\u2069]/;
const FORBIDDEN_SEGMENT_CHARS = /[<>:"|?*]/;
const WINDOWS_RESERVED = /^(con|prn|aux|nul|clock\$|conin\$|conout\$|com[0-9]|lpt[0-9])(\..*)?$/i;

/** Segmen direktori yang tidak boleh disentuh tool filesystem. */
const SENSITIVE_DIRECTORIES = new Set(['.git', '.ssh', '.aws', '.gnupg', '.velanawa', '.docker']);

const SENSITIVE_BASENAME =
  /^(\.npmrc|\.netrc|\.pgpass|credentials?(\..*)?|secrets?(\..*)?|id_(rsa|dsa|ecdsa|ed25519)(\..*)?)$/i;
const SENSITIVE_EXTENSION = /\.(pem|key|p12|pfx|jks|keystore|asc|gpg)$/i;
const ENV_TEMPLATE = /^\.env\.(example|sample|template)$/i;

export type PathMode = 'read' | 'list' | 'create' | 'edit' | 'delete';

export type PathKind = 'file' | 'directory' | 'other' | 'missing';

export interface ResolvedTarget {
  /** Path relatif ternormalisasi (pemisah `/`). */
  readonly relative: string;
  /** Path absolut yang aman dipakai untuk operasi. */
  readonly absolute: string;
  readonly exists: boolean;
  readonly kind: PathKind;
}

export class PathSafetyError extends Error {
  readonly code: string;

  constructor(message: string, code: string) {
    super(message);
    this.name = 'PathSafetyError';
    this.code = code;
  }
}

function short(value: string): string {
  return value.length <= 120 ? value : `${value.slice(0, 117)}...`;
}

function errnoCode(error: unknown): string | undefined {
  if (typeof error === 'object' && error !== null && 'code' in error) {
    const code = (error as { readonly code?: unknown }).code;
    return typeof code === 'string' ? code : undefined;
  }

  return undefined;
}

/**
 * Menormalkan path relatif dari model.
 *
 * Nilai `'.'` dikembalikan untuk root workspace (hanya valid untuk list).
 */
export function normalizeRelativePath(raw: string): string {
  if (typeof raw !== 'string') {
    throw new PathSafetyError('Path harus berupa string.', 'ERR_PATH_INVALID');
  }

  if (raw.length === 0) {
    throw new PathSafetyError('Path tidak boleh kosong.', 'ERR_PATH_INVALID');
  }

  if (raw.length > MAX_PATH_LENGTH) {
    throw new PathSafetyError(`Path melebihi ${MAX_PATH_LENGTH} karakter.`, 'ERR_PATH_TOO_LONG');
  }

  if (CONTROL_CHARACTERS.test(raw) || BIDI_OVERRIDES.test(raw)) {
    throw new PathSafetyError(
      'Path mengandung karakter kontrol atau override arah teks.',
      'ERR_PATH_CONTROL_CHARACTER',
    );
  }

  // Perlakukan backslash sebagai pemisah di semua OS agar trik Windows tidak
  // berubah menjadi nama file aneh di POSIX.
  const unified = raw.replace(/\\/g, '/');

  if (unified.startsWith('/')) {
    throw new PathSafetyError(
      'Path absolut tidak diizinkan; gunakan path relatif.',
      'ERR_PATH_ABSOLUTE',
    );
  }

  if (/^[a-zA-Z]:/.test(unified)) {
    throw new PathSafetyError('Drive letter tidak diizinkan.', 'ERR_PATH_ABSOLUTE');
  }

  const segments: string[] = [];

  for (const segment of unified.split('/')) {
    if (segment.length === 0 || segment === '.') {
      continue;
    }

    if (segment === '..') {
      throw new PathSafetyError('Path traversal ".." ditolak.', 'ERR_PATH_TRAVERSAL');
    }

    if (segment.length > MAX_SEGMENT_LENGTH) {
      throw new PathSafetyError(
        `Nama segmen melebihi ${MAX_SEGMENT_LENGTH} karakter.`,
        'ERR_PATH_TOO_LONG',
      );
    }

    if (FORBIDDEN_SEGMENT_CHARS.test(segment)) {
      throw new PathSafetyError(
        `Nama "${short(segment)}" mengandung karakter yang tidak diizinkan.`,
        'ERR_PATH_INVALID_CHARACTER',
      );
    }

    if (/[. ]$/.test(segment)) {
      throw new PathSafetyError(
        `Nama "${short(segment)}" tidak boleh berakhir dengan titik atau spasi.`,
        'ERR_PATH_TRAILING_CHARACTER',
      );
    }

    if (WINDOWS_RESERVED.test(segment)) {
      throw new PathSafetyError(
        `Nama "${short(segment)}" adalah nama device Windows yang dicadangkan.`,
        'ERR_PATH_RESERVED_NAME',
      );
    }

    segments.push(segment);
  }

  return segments.length === 0 ? '.' : segments.join('/');
}

/**
 * `true` bila path (relatif) menyentuh file/direktori sensitif.
 *
 * Dipakai sebelum membaca, menulis, atau menghapus. Listing tetap boleh
 * menampilkan nama file, tetapi isinya tidak pernah dibaca otomatis.
 */
export function isSensitivePath(relative: string): boolean {
  const normalized = relative.replace(/\\/g, '/');
  const segments = normalized.split('/').filter((segment) => segment.length > 0);

  for (const segment of segments.slice(0, -1)) {
    if (SENSITIVE_DIRECTORIES.has(segment.toLowerCase())) {
      return true;
    }
  }

  const basename = segments.at(-1);
  if (basename === undefined) {
    return false;
  }

  if (basename.toLowerCase() === '.env') {
    return true;
  }

  if (basename.toLowerCase().startsWith('.env.')) {
    return !ENV_TEMPLATE.test(basename);
  }

  if (SENSITIVE_BASENAME.test(basename) || SENSITIVE_EXTENSION.test(basename)) {
    return true;
  }

  return segments.some((segment) => SENSITIVE_DIRECTORIES.has(segment.toLowerCase()));
}

/** Memastikan `target` berada di dalam `root` secara leksikal. */
export function assertInside(root: string, target: string): void {
  const relative = path.relative(root, target);

  if (relative === '') {
    return;
  }

  if (relative === '..' || relative.startsWith(`..${path.sep}`) || path.isAbsolute(relative)) {
    throw new PathSafetyError('Path keluar dari workspace dan ditolak.', 'ERR_PATH_ESCAPE');
  }
}

function kindOf(info: { isFile(): boolean; isDirectory(): boolean }): PathKind {
  if (info.isFile()) {
    return 'file';
  }

  if (info.isDirectory()) {
    return 'directory';
  }

  return 'other';
}

/**
 * Workspace dengan root kanonik (realpath).
 *
 * Root di-resolve sekali saat dibuat; semua operasi memakai root tersebut
 * sebagai pembanding, bukan `process.cwd()` yang bisa berubah.
 */
export class Workspace {
  readonly root: string;

  private constructor(root: string) {
    this.root = root;
  }

  static async open(rootDirectory: string): Promise<Workspace> {
    const absolute = path.resolve(rootDirectory);

    let info;
    try {
      info = await lstat(absolute);
    } catch (error) {
      throw new PathSafetyError(
        `Workspace tidak dapat diakses: ${errnoCode(error) ?? 'unknown'}.`,
        'ERR_WORKSPACE_UNAVAILABLE',
      );
    }

    if (!info.isDirectory()) {
      throw new PathSafetyError('Workspace harus berupa direktori.', 'ERR_WORKSPACE_NOT_DIRECTORY');
    }

    const real = await realpath(absolute);
    return new Workspace(real);
  }

  /**
   * Resolve path relatif untuk satu operasi.
   *
   * - `read`/`list`: symlink di-resolve dan target harus tetap di workspace.
   * - `create`: target belum boleh ada; parent yang sudah ada tidak boleh symlink.
   * - `edit`/`delete`: target wajib ada dan bukan symlink; parent tidak boleh
   *   symlink agar penulisan tidak menembus link.
   */
  async resolve(mode: PathMode, input: string): Promise<ResolvedTarget> {
    const relative = normalizeRelativePath(input);

    if (relative === '.' && mode !== 'list') {
      throw new PathSafetyError('Operasi ini membutuhkan path file.', 'ERR_PATH_FILE_REQUIRED');
    }

    const lexical = path.resolve(this.root, relative === '.' ? '' : relative);
    assertInside(this.root, lexical);

    let info;
    try {
      info = await lstat(lexical);
    } catch (error) {
      if (errnoCode(error) !== 'ENOENT') {
        throw new PathSafetyError('Path tidak dapat diperiksa.', 'ERR_PATH_INSPECTION_FAILED');
      }

      if (mode !== 'create') {
        throw new PathSafetyError(
          `Path "${short(relative)}" tidak ditemukan.`,
          'ERR_PATH_NOT_FOUND',
        );
      }

      await this.#assertParentChain(lexical);
      this.#assertNotSensitive(relative);
      return { relative, absolute: lexical, exists: false, kind: 'missing' };
    }

    if (mode === 'create') {
      throw new PathSafetyError(
        `Path "${short(relative)}" sudah ada; gunakan edit_file.`,
        'ERR_PATH_EXISTS',
      );
    }

    if (info.isSymbolicLink() && mode !== 'read') {
      throw new PathSafetyError(
        `Path "${short(relative)}" adalah symlink; operasi tulis/hapus ditolak.`,
        'ERR_PATH_SYMLINK',
      );
    }

    if (mode === 'read' || mode === 'list') {
      this.#assertNotSensitive(relative);

      let real: string;
      try {
        real = await realpath(lexical);
      } catch (error) {
        throw new PathSafetyError(
          `Symlink tidak dapat di-resolve (${errnoCode(error) ?? 'unknown'}).`,
          'ERR_PATH_SYMLINK',
        );
      }

      assertInside(this.root, real);
      this.#assertNotSensitive(this.#relativeOf(real));

      let realInfo;
      try {
        realInfo = await lstat(real);
      } catch {
        throw new PathSafetyError(
          `Path "${short(relative)}" tidak ditemukan.`,
          'ERR_PATH_NOT_FOUND',
        );
      }

      return { relative, absolute: real, exists: true, kind: kindOf(realInfo) };
    }

    // edit/delete
    this.#assertNotSensitive(relative);
    await this.#assertParentChain(lexical);

    return {
      relative,
      absolute: lexical,
      exists: true,
      kind: kindOf(info),
    };
  }

  /** Path relatif POSIX dari path absolut di dalam workspace. */
  toRelative(absolute: string): string {
    const relative = path.relative(this.root, absolute);
    return relative.split(path.sep).join('/');
  }

  #relativeOf(absolute: string): string {
    const relative = path.relative(this.root, absolute);
    return relative.split(path.sep).join('/');
  }

  #assertNotSensitive(relative: string): void {
    if (relative !== '.' && isSensitivePath(relative)) {
      throw new PathSafetyError(
        `Path "${short(relative)}" adalah file sensitif dan ditolak.`,
        'ERR_PATH_SENSITIVE',
      );
    }
  }

  /**
   * Menolak symlink pada parent yang sudah ada.
   *
   * Parent yang belum ada boleh (create_file akan membuatnya), selama parent
   * terdekat yang ada tetap berada di dalam workspace tanpa symlink.
   */
  async #assertParentChain(absolute: string): Promise<void> {
    const parent = path.dirname(absolute);
    const relative = path.relative(this.root, parent);

    let current = this.root;

    for (const segment of relative.split(path.sep).filter((entry) => entry.length > 0)) {
      current = path.join(current, segment);

      let info;
      try {
        info = await lstat(current);
      } catch (error) {
        if (errnoCode(error) === 'ENOENT') {
          return;
        }

        throw new PathSafetyError(
          'Parent path tidak dapat diperiksa.',
          'ERR_PATH_INSPECTION_FAILED',
        );
      }

      if (info.isSymbolicLink()) {
        throw new PathSafetyError(
          'Parent path adalah symlink; operasi ditolak.',
          'ERR_PATH_SYMLINK',
        );
      }

      if (!info.isDirectory()) {
        throw new PathSafetyError('Parent path bukan direktori.', 'ERR_PATH_PARENT_NOT_DIRECTORY');
      }
    }
  }
}
