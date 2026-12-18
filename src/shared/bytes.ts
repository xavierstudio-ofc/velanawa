// © 2026 Velanawa · Dibuat oleh Xavier · All Rights Reserved · VLNW-XVR-20261214

/**
 * Pemotongan teks/buffer berbasis byte UTF-8.
 *
 * Dipakai bersama oleh coordinator tool dan tool filesystem agar batas output
 * konsisten dan tidak memecah karakter multibyte.
 */

export interface TruncatedBuffer {
  readonly bytes: Buffer;
  readonly truncated: boolean;
}

export interface TruncatedText {
  readonly text: string;
  readonly truncated: boolean;
}

export function truncateUtf8Bytes(buffer: Buffer, maxBytes: number): TruncatedBuffer {
  if (buffer.byteLength <= maxBytes) {
    return { bytes: buffer, truncated: false };
  }

  if (maxBytes <= 0) {
    return { bytes: Buffer.alloc(0), truncated: true };
  }

  let lead = maxBytes - 1;
  while (lead > 0 && (buffer[lead] ?? 0) >= 0x80 && (buffer[lead] ?? 0) < 0xc0) {
    lead -= 1;
  }

  const first = buffer[lead] ?? 0;
  const length = first < 0x80 ? 1 : first >= 0xf0 ? 4 : first >= 0xe0 ? 3 : 2;
  const end = lead + length <= maxBytes ? maxBytes : lead;

  return { bytes: buffer.subarray(0, end), truncated: true };
}

export function truncateUtf8(text: string, maxBytes: number): TruncatedText {
  const limited = truncateUtf8Bytes(Buffer.from(text, 'utf8'), maxBytes);
  return { text: limited.bytes.toString('utf8'), truncated: limited.truncated };
}
