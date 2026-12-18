// © 2026 Velanawa · Dibuat oleh Xavier · MIT License · VLNW-XVR-20261214

import { mkdir, mkdtemp, rm, writeFile } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { join } from 'node:path';

import { afterAll, beforeAll, describe, expect, it } from 'vitest';

import {
  MAX_INLINE_BYTES,
  formatBytes,
  inspectAttachment,
  kindOf,
  mimeOf,
  renderAttachments,
  type Attachment,
} from '../../src/cli/ui/attachment.js';

let root: string;

beforeAll(async () => {
  root = await mkdtemp(join(tmpdir(), 'velanawa-attach-'));
  await writeFile(join(root, 'catatan.md'), '# judul\nisi catatan\n', 'utf8');
  await writeFile(join(root, 'klip.mp4'), Buffer.from([0, 0, 0, 32, 102, 116, 121, 112]));
  await writeFile(join(root, 'kosong.txt'), '');
  await mkdir(join(root, 'folder'), { recursive: true });
});

afterAll(async () => {
  await rm(root, { recursive: true, force: true });
});

describe('mimeOf dan kindOf', () => {
  it('mengenali gambar, video, audio, dan teks', () => {
    expect(mimeOf('a.MP4')).toBe('video/mp4');
    expect(kindOf('a.mp4')).toBe('video');
    expect(kindOf('a.png')).toBe('image');
    expect(kindOf('a.mp3')).toBe('audio');
    expect(kindOf('a.ts')).toBe('text');
    expect(kindOf('a.bin')).toBe('binary');
  });

  it('memberi mime netral untuk ekstensi tak dikenal', () => {
    expect(mimeOf('a.unknownext')).toBe('application/octet-stream');
  });
});

describe('formatBytes', () => {
  it('memakai satuan yang masuk akal', () => {
    expect(formatBytes(12)).toBe('12 B');
    expect(formatBytes(2048)).toBe('2.0 KB');
    expect(formatBytes(5 * 1024 * 1024)).toBe('5.0 MB');
  });
});

describe('inspectAttachment', () => {
  it('membaca file relatif terhadap workspace', async () => {
    const result = await inspectAttachment('catatan.md', root);
    expect('attachment' in result).toBe(true);
    if ('attachment' in result) {
      expect(result.attachment.kind).toBe('text');
      expect(result.attachment.name).toBe('catatan.md');
      expect(result.attachment.bytes).toBeGreaterThan(0);
    }
  });

  it('menerima mp4', async () => {
    const result = await inspectAttachment('klip.mp4', root);
    expect('attachment' in result && result.attachment.kind).toBe('video');
  });

  it('menolak file hilang, folder, dan file kosong', async () => {
    expect(await inspectAttachment('tidak-ada.txt', root)).toEqual({
      error: 'File tidak ditemukan: tidak-ada.txt',
    });
    expect(await inspectAttachment('folder', root)).toEqual({ error: 'Bukan file biasa: folder' });
    expect(await inspectAttachment('kosong.txt', root)).toEqual({
      error: 'File kosong: kosong.txt',
    });
    expect(await inspectAttachment('   ', root)).toEqual({ error: 'Nama file kosong.' });
  });
});

describe('renderAttachments', () => {
  it('mengembalikan string kosong tanpa lampiran', async () => {
    expect(await renderAttachments([])).toBe('');
  });

  it('meng-inline teks kecil dan merujuk biner lewat path', async () => {
    const text: Attachment = {
      path: join(root, 'catatan.md'),
      name: 'catatan.md',
      bytes: 18,
      mime: 'text/markdown',
      kind: 'text',
    };
    const video: Attachment = {
      path: join(root, 'klip.mp4'),
      name: 'klip.mp4',
      bytes: 8,
      mime: 'video/mp4',
      kind: 'video',
    };

    const output = await renderAttachments([text, video]);
    expect(output).toContain('Lampiran dari pengguna:');
    expect(output).toContain('isi catatan');
    expect(output).toContain('video/mp4');
    expect(output).toContain(`path: ${video.path}`);
    expect(MAX_INLINE_BYTES).toBeGreaterThan(0);
  });

  it('tidak meng-inline teks yang melewati batas', async () => {
    const big: Attachment = {
      path: join(root, 'catatan.md'),
      name: 'besar.md',
      bytes: MAX_INLINE_BYTES + 1,
      mime: 'text/markdown',
      kind: 'text',
    };

    const output = await renderAttachments([big]);
    expect(output).not.toContain('isi catatan');
    expect(output).toContain(`path: ${big.path}`);
  });
});
