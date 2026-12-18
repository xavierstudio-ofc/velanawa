// © 2026 Velanawa · Dibuat oleh Xavier · All Rights Reserved · VLNW-XVR-20261214

import { ProviderError, describeCategory } from '../errors.js';
import { httpStatusError, type HttpResponse } from '../http.js';
import type { Redactor } from '../redact.js';
import type { StopReason } from '../types.js';

export function isRecord(value: unknown): value is Record<string, unknown> {
  return typeof value === 'object' && value !== null && !Array.isArray(value);
}

export function asString(value: unknown): string | undefined {
  return typeof value === 'string' ? value : undefined;
}

export function asNumber(value: unknown): number | undefined {
  return typeof value === 'number' && Number.isFinite(value) ? value : undefined;
}

export function asArray(value: unknown): readonly unknown[] | undefined {
  return Array.isArray(value) ? value : undefined;
}

/** Nilai sebagai objek bila memang objek (bukan array/null). */
export function asRecord(value: unknown): Record<string, unknown> | undefined {
  return isRecord(value) ? value : undefined;
}

/** Melempar {@link ProviderError} untuk respons non-2xx. */
export async function ensureResponseOk(response: HttpResponse, redactor: Redactor): Promise<void> {
  if (response.status >= 200 && response.status < 300) {
    return;
  }

  throw await httpStatusError(response, redactor);
}

/** JSON parse yang aman dengan kategori `malformed_response`. */
export function parseJson(text: string, context: string): unknown {
  try {
    return JSON.parse(text) as unknown;
  } catch (error) {
    throw new ProviderError(`Respons bukan JSON valid (${context}).`, {
      category: 'malformed_response',
      code: 'ERR_PROVIDER_MALFORMED_RESPONSE',
      cause: error,
    });
  }
}

/** Parse argumen tool call; `null` bila bukan objek JSON. */
export function parseToolArguments(raw: string): Record<string, unknown> | null {
  if (raw.trim().length === 0) {
    return {};
  }

  try {
    const parsed: unknown = JSON.parse(raw);
    return isRecord(parsed) ? parsed : null;
  } catch {
    return null;
  }
}

/** Memetakan alasan berhenti lintas protokol ke nilai internal. */
export function mapStopReason(reason: string | undefined | null): StopReason {
  switch (reason) {
    case 'stop':
    case 'end_turn':
    case 'stop_sequence':
    case 'pause_turn':
      return 'stop';
    case 'length':
    case 'max_tokens':
      return 'length';
    case 'tool_calls':
    case 'tool_use':
      return 'tool_calls';
    case 'content_filter':
      return 'content_filter';
    case 'refusal':
      return 'content_filter';
    default:
      return 'unknown';
  }
}

/** Memeriksa tipe content-type SSE secara longgar. */
export function isEventStream(contentType: string | null): boolean {
  return (contentType ?? '').toLowerCase().includes('text/event-stream');
}

export function malformedResponse(message: string): ProviderError {
  return new ProviderError(message, {
    category: 'malformed_response',
    code: 'ERR_PROVIDER_MALFORMED_RESPONSE',
  });
}

export function unsupported(message: string): ProviderError {
  return new ProviderError(message, {
    category: 'unsupported',
    code: 'ERR_PROVIDER_UNSUPPORTED',
  });
}

export { describeCategory };
