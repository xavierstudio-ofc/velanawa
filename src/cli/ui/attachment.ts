// © 2026 Velanawa · Dibuat oleh Xavier · MIT License · VLNW-XVR-20261214

import { readFile, stat } from 'node:fs/promises';
import { basename, extname, isAbsolute, resolve } from 'node:path';

/**
 * Lampiran file untuk satu instruksi.
 *
 * Semua tipe diterima, termasuk mp4. File teks diikutsertakan isinya (dipotong
 * bila terlalu besar); file biner hanya dirujuk lewat path + ukuran supaya
 * agent membacanya dengan tool yang sesuai. Protokol chat saat ini hanya
 * membawa teks, jadi biner tidak pernah di-inline di prompt.
 *
 * ponytail: belum ada vision (gambar dikirim sebagai blob ke model). Tambahkan
 * saat adapter mendukung content block bergambar.
 */

/** Batas isi teks yang di-inline ke prompt. */
export const MAX_INLINE_BYTES = 64 * 1024;

const TEXT_EXTENSIONS = new Set([
  'txt',
  'md',
  'markdown',
  'json',
  'jsonl',
  'yaml',
  'yml',
  'toml',
  'ini',
  'env',
  'csv',
  'tsv',
  'log',
  'xml',
  'html',
  'css',
  'scss',
  'js',
  'mjs',
  'cjs',
  'ts',
  'tsx',
  'jsx',
  'py',
  'rb',
  'go',
  'rs',
  'java',
  'kt',
  'swift',
  'c',
  'h',
  'cpp',
  'hpp',
  'cs',
  'php',
  'sh',
  'ps1',
  'bat',
  'sql',
  'lua',
  'r',
  'dart',
  'vue',
  'svelte',
  'diff',
  'patch',
  'svg',
]);

const MIME_BY_EXTENSION: Readonly<Record<string, string>> = Object.freeze({
  png: 'image/png',
  jpg: 'image/jpeg',
  jpeg: 'image/jpeg',
  gif: 'image/gif',
  webp: 'image/webp',
  bmp: 'image/bmp',
  ico: 'image/x-icon',
  svg: 'image/svg+xml',
  pdf: 'application/pdf',
  mp4: 'video/mp4',
  m4v: 'video/mp4',
  mov: 'video/quicktime',
  webm: 'video/webm',
  mkv: 'video/x-matroska',
  avi: 'video/x-msvideo',
  mp3: 'audio/mpeg',
  wav: 'audio/wav',
  m4a: 'audio/mp4',
  ogg: 'audio/ogg',
  flac: 'audio/flac',
  zip: 'application/zip',
  gz: 'application/gzip',
  tar: 'application/x-tar',
  '7z': 'application/x-7z-compressed',
  doc: 'application/msword',
  docx: 'application/vnd.openxmlformats-officedocument.wordprocessingml.document',
  xls: 'application/vnd.ms-excel',
  xlsx: 'application/vnd.openxmlformats-officedocument.spreadsheetml.sheet',
  ppt: 'application/vnd.ms-powerpoint',
  pptx: 'application/vnd.openxmlformats-officedocument.presentationml.presentation',
  exe: 'application/vnd.microsoft.portable-executable',
});

export type AttachmentKind = 'text' | 'image' | 'video' | 'audio' | 'binary';

export interface Attachment {
  /** Path absolut; dipakai untuk membaca ulang saat prompt dikirim. */
  readonly path: string;
  /** Nama file untuk ditampilkan. */
  readonly name: string;
  readonly bytes: number;
  readonly mime: string;
  readonly kind: AttachmentKind;
}

export function extensionOf(path: string): string {
  return extname(path).slice(1).toLowerCase();
}

export function mimeOf(path: string): string {
  return MIME_BY_EXTENSION[extensionOf(path)] ?? 'application/octet-stream';
}

export function kindOf(path: string): AttachmentKind {
  const mime = mimeOf(path);
  if (mime.startsWith('image/')) {
    return 'image';
  }
  if (mime.startsWith('video/')) {
    return 'video';
  }
  if (mime.startsWith('audio/')) {
    return 'audio';
  }
  return TEXT_EXTENSIONS.has(extensionOf(path)) ? 'text' : 'binary';
}

/** Ukuran yang enak dibaca, misalnya `1.4 MB`. */
export function formatBytes(bytes: number): string {
  if (bytes < 1024) {
    return `${String(bytes)} B`;
  }

  const units = ['KB', 'MB', 'GB', 'TB'];
  let value = bytes / 1024;
  let unit = 0;
  while (value >= 1024 && unit < units.length - 1) {
    value /= 1024;
    unit += 1;
  }

  return `${value.toFixed(value >= 10 ? 0 : 1)} ${units[unit] ?? 'TB'}`;
}

/**
 * Memvalidasi dan membaca metadata file.
 *
 * `workspace` dipakai untuk path relatif, sehingga `/attach video.mp4`
 * mengarah ke file di dalam project — bukan ke direktori kerja proses.
 */
export async function inspectAttachment(
  input: string,
  workspace: string,
): Promise<{ attachment: Attachment } | { error: string }> {
  if (input.trim().length === 0) {
    return { error: 'Nama file kosong.' };
  }

  const path = isAbsolute(input) ? input : resolve(workspace, input);

  let info;
  try {
    info = await stat(path);
  } catch {
    return { error: `File tidak ditemukan: ${input}` };
  }

  if (!info.isFile()) {
    return { error: `Bukan file biasa: ${input}` };
  }

  if (info.size === 0) {
    return { error: `File kosong: ${input}` };
  }

  return {
    attachment: {
      path,
      name: basename(path),
      bytes: info.size,
      mime: mimeOf(path),
      kind: kindOf(path),
    },
  };
}

/**
 * Merangkai lampiran menjadi bagian prompt.
 *
 * File teks kecil di-inline; sisanya dirujuk dengan path absolut dan ukuran
 * supaya agent memakai `read_file` atau `run_shell` sesuai jenisnya.
 */
export async function renderAttachments(attachments: readonly Attachment[]): Promise<string> {
  if (attachments.length === 0) {
    return '';
  }

  const blocks: string[] = ['Lampiran dari pengguna:'];

  for (const [index, item] of attachments.entries()) {
    const label = `${String(index + 1)}. ${item.name} (${item.mime}, ${formatBytes(item.bytes)})`;

    if (item.kind === 'text' && item.bytes <= MAX_INLINE_BYTES) {
      const text = await readFile(item.path, 'utf8').catch(() => null);
      if (text !== null) {
        blocks.push(`${label}\n\`\`\`\n${text}\n\`\`\``);
        continue;
      }
    }

    blocks.push(`${label}\npath: ${item.path}`);
  }

  return `${blocks.join('\n')}\n`;
}
