// © 2026 Velanawa · Dibuat oleh Xavier · All Rights Reserved · VLNW-XVR-20261214

import { ProviderError } from './errors.js';

export interface SseEvent {
  readonly event: string | undefined;
  readonly data: string;
  readonly id: string | undefined;
}

export interface SseOptions {
  readonly maxBytes?: number;
}

/**
 * Parser Server-Sent Events yang sadar batas ukuran.
 *
 * Baris diproses bertahap sehingga chunk yang terpotong di tengah baris tetap
 * aman. Komentar (`:`) diabaikan sesuai spesifikasi SSE.
 */
export async function* parseSse(
  body: ReadableStream<Uint8Array>,
  options: SseOptions = {},
): AsyncGenerator<SseEvent, void, unknown> {
  const maxBytes = options.maxBytes ?? 5 * 1024 * 1024;
  const reader = body.getReader();
  const decoder = new TextDecoder();

  let buffer = '';
  let receivedBytes = 0;
  let eventName: string | undefined;
  let eventId: string | undefined;
  let dataLines: string[] = [];

  const dispatch = (): SseEvent | undefined => {
    if (dataLines.length === 0 && eventName === undefined) {
      return undefined;
    }

    const event: SseEvent = {
      event: eventName,
      data: dataLines.join('\n'),
      id: eventId,
    };

    eventName = undefined;
    eventId = undefined;
    dataLines = [];
    return event;
  };

  try {
    while (true) {
      const { done, value } = await reader.read();
      if (done) {
        break;
      }

      receivedBytes += value.byteLength;
      if (receivedBytes > maxBytes) {
        throw new ProviderError('Respons streaming melebihi batas ukuran.', {
          category: 'response_too_large',
          code: 'ERR_PROVIDER_RESPONSE_TOO_LARGE',
          details: { limitBytes: maxBytes },
        });
      }

      buffer += decoder.decode(value, { stream: true });

      let newline = buffer.indexOf('\n');
      while (newline !== -1) {
        const rawLine = buffer.slice(0, newline);
        buffer = buffer.slice(newline + 1);
        const line = rawLine.endsWith('\r') ? rawLine.slice(0, -1) : rawLine;

        if (line.length === 0) {
          const event = dispatch();
          if (event !== undefined) {
            yield event;
          }
        } else if (!line.startsWith(':')) {
          const colon = line.indexOf(':');
          const field = colon === -1 ? line : line.slice(0, colon);
          let fieldValue = colon === -1 ? '' : line.slice(colon + 1);
          if (fieldValue.startsWith(' ')) {
            fieldValue = fieldValue.slice(1);
          }

          if (field === 'data') {
            dataLines.push(fieldValue);
          } else if (field === 'event') {
            eventName = fieldValue;
          } else if (field === 'id') {
            eventId = fieldValue;
          }
        }

        newline = buffer.indexOf('\n');
      }
    }

    buffer += decoder.decode();

    // Sebagian server tidak mengirim baris kosong terakhir; kirim sisa data.
    const tail = buffer.trim();
    if (tail.length > 0) {
      for (const line of tail.split('\n')) {
        const clean = line.endsWith('\r') ? line.slice(0, -1) : line;
        if (clean.startsWith('data:')) {
          const value = clean.slice(5).trimStart();
          dataLines.push(value);
        }
      }
    }

    const finalEvent = dispatch();
    if (finalEvent !== undefined) {
      yield finalEvent;
    }
  } finally {
    try {
      await reader.cancel();
    } catch {
      // Stream sudah selesai/abort; tidak ada yang perlu ditangani.
    }
    reader.releaseLock();
  }
}
