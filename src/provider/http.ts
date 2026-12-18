// © 2026 Velanawa · Dibuat oleh Xavier · All Rights Reserved · VLNW-XVR-20261214

import { promises as dns } from 'node:dns';
import { request as httpRequest, type IncomingHttpHeaders, type IncomingMessage } from 'node:http';
import { request as httpsRequest } from 'node:https';
import { isIP, type LookupFunction } from 'node:net';
import { Readable } from 'node:stream';

import { ProviderError, classifyStatus, describeCategory } from './errors.js';
import type { Redactor } from './redact.js';
import { truncate } from './redact.js';
import { sanitizeTerminal } from '../shared/terminal.js';
import {
  assertAddressesAllowed,
  validateRedirectUrl,
  type UrlPolicyOptions,
} from './url-policy.js';

const DEFAULT_MAX_BYTES = 5 * 1024 * 1024;
const DEFAULT_MAX_REDIRECTS = 3;

/** Alamat hasil resolusi DNS yang dipakai untuk validasi dan koneksi. */
export interface ResolvedAddress {
  readonly address: string;
  readonly family: number;
}

export interface HttpRequestOptions extends UrlPolicyOptions {
  readonly url: URL;
  readonly method: 'GET' | 'POST';
  readonly headers: Readonly<Record<string, string>>;
  readonly body?: string;
  readonly timeoutMs: number;
  readonly maxResponseBytes?: number;
  readonly maxRedirects?: number;
  readonly signal?: AbortSignal;
  /** Untuk pengujian DNS; default `dns.lookup(host, { all: true })`. */
  readonly lookup?: (hostname: string) => Promise<readonly ResolvedAddress[]>;
}

export type AbortReason = 'timeout' | 'cancelled';

export interface HttpResponse {
  readonly status: number;
  readonly headers: Headers;
  readonly url: URL;
  readonly body: ReadableStream<Uint8Array>;
  /** Alasan abort; dipakai untuk memetakan error stream. */
  abortReason(): AbortReason | undefined;
  /** Membersihkan timer dan membatalkan stream. */
  dispose(): void;
}

function isRedirect(status: number): boolean {
  return status === 301 || status === 302 || status === 303 || status === 307 || status === 308;
}

async function defaultResolve(hostname: string): Promise<readonly ResolvedAddress[]> {
  const addresses = await dns.lookup(hostname, { all: true, verbatim: true });
  return addresses.map((entry) => ({ address: entry.address, family: entry.family }));
}

function errorCode(error: unknown): string | undefined {
  if (typeof error !== 'object' || error === null) {
    return undefined;
  }

  const maybe = error as { code?: unknown; cause?: unknown };
  if (typeof maybe.code === 'string') {
    return maybe.code;
  }

  const cause = maybe.cause;
  if (typeof cause === 'object' && cause !== null) {
    const code = (cause as { code?: unknown }).code;
    return typeof code === 'string' ? code : undefined;
  }

  return undefined;
}

/** Memetakan kegagalan transport/DNS ke kategori stabil. */
export function toTransportError(
  error: unknown,
  abortReason: AbortReason | undefined,
): ProviderError {
  if (error instanceof ProviderError) {
    return error;
  }

  if (abortReason === 'timeout') {
    return new ProviderError(describeCategory('timeout'), {
      category: 'timeout',
      cause: error,
    });
  }

  if (abortReason === 'cancelled') {
    return new ProviderError(describeCategory('cancelled'), {
      category: 'cancelled',
      cause: error,
    });
  }

  const code = errorCode(error);
  if (code !== undefined) {
    if (
      code.startsWith('CERT_') ||
      code.startsWith('ERR_SSL_') ||
      code === 'UNABLE_TO_VERIFY_LEAF_SIGNATURE' ||
      code === 'DEPTH_ZERO_SELF_SIGNED_CERT' ||
      code === 'SELF_SIGNED_CERT_IN_CHAIN' ||
      code === 'ERR_TLS_CERT_ALTNAME_INVALID' ||
      code === 'EPROTO'
    ) {
      return new ProviderError(describeCategory('tls'), { category: 'tls', cause: error });
    }

    if (
      code === 'ENOTFOUND' ||
      code === 'EAI_AGAIN' ||
      code === 'ECONNREFUSED' ||
      code === 'ECONNRESET' ||
      code === 'ECONNABORTED' ||
      code === 'EPIPE' ||
      code === 'ETIMEDOUT' ||
      code === 'EHOSTUNREACH' ||
      code === 'ENETUNREACH'
    ) {
      return new ProviderError(describeCategory('network'), {
        category: 'network',
        cause: error,
        details: { code },
      });
    }
  }

  if (error instanceof Error && error.name === 'AbortError') {
    return new ProviderError(describeCategory('cancelled'), {
      category: 'cancelled',
      cause: error,
    });
  }

  return new ProviderError(describeCategory('network'), { category: 'network', cause: error });
}

/**
 * Lookup yang memvalidasi setiap alamat hasil resolusi lalu mengembalikan
 * alamat yang sama ke socket. Ini menutup celah DNS rebinding: alamat yang
 * diperiksa adalah alamat yang benar-benar dihubungi, bukan hasil lookup kedua.
 */
function createPinnedLookup(options: HttpRequestOptions): LookupFunction {
  const resolve = options.lookup ?? defaultResolve;

  return (hostname, lookupOptions, callback) => {
    void (async (): Promise<void> => {
      const host = hostname.replace(/^\[|\]$/g, '');
      const family = isIP(host);
      const addresses = family === 0 ? await resolve(host) : [{ address: host, family }];

      if (addresses.length === 0) {
        throw new ProviderError('DNS tidak mengembalikan alamat.', {
          category: 'network',
          code: 'ERR_PROVIDER_DNS_EMPTY',
        });
      }

      assertAddressesAllowed(
        host,
        addresses.map((entry) => entry.address),
        options,
      );

      if (lookupOptions.all === true) {
        callback(
          null,
          addresses.map((entry) => ({ address: entry.address, family: entry.family })),
          addresses[0]?.family,
        );
        return;
      }

      const first = addresses[0];
      if (first === undefined) {
        throw new ProviderError('DNS tidak mengembalikan alamat.', {
          category: 'network',
          code: 'ERR_PROVIDER_DNS_EMPTY',
        });
      }

      callback(null, first.address, first.family);
    })().catch((error: unknown) => {
      const nodeError =
        error instanceof Error
          ? (error as NodeJS.ErrnoException)
          : Object.assign(new Error(String(error)), { code: 'ERR_PROVIDER_DNS' });
      callback(nodeError, '', 0);
    });
  };
}

function toHeaders(raw: IncomingHttpHeaders): Headers {
  const headers = new Headers();

  for (const [name, value] of Object.entries(raw)) {
    if (value === undefined) {
      continue;
    }

    if (Array.isArray(value)) {
      for (const entry of value) {
        headers.append(name, entry);
      }
    } else {
      headers.set(name, value);
    }
  }

  return headers;
}

function toWebStream(message: IncomingMessage): ReadableStream<Uint8Array> {
  return Readable.toWeb(message) as ReadableStream<Uint8Array>;
}

function sendRequest(
  url: URL,
  method: 'GET' | 'POST',
  headers: Readonly<Record<string, string>>,
  body: string | undefined,
  lookup: LookupFunction,
  signal: AbortSignal,
): Promise<IncomingMessage> {
  return new Promise<IncomingMessage>((resolve, reject) => {
    const requestFn = url.protocol === 'https:' ? httpsRequest : httpRequest;

    const request = requestFn(
      url,
      {
        method,
        headers,
        lookup,
        // Koneksi baru per permintaan: tidak ada socket reuse lintas origin.
        agent: false,
        signal,
      },
      resolve,
    );

    request.once('error', reject);

    if (body !== undefined) {
      request.write(body);
    }

    request.end();
  });
}

/**
 * Permintaan HTTP dengan timeout total, batas redirect, DNS yang di-pin ke
 * koneksi, dan penolakan redirect lintas origin.
 *
 * Redirect lintas origin ditolak seluruhnya (bukan hanya membuang header
 * otorisasi) karena endpoint provider yang sah tidak memerlukannya dan
 * header kustom bisa saja berisi credential.
 */
export async function requestHttp(options: HttpRequestOptions): Promise<HttpResponse> {
  const controller = new AbortController();
  let abortReason: AbortReason | undefined;

  const timer = setTimeout(() => {
    abortReason = 'timeout';
    controller.abort();
  }, options.timeoutMs);

  const onExternalAbort = (): void => {
    abortReason = 'cancelled';
    controller.abort();
  };

  if (options.signal !== undefined) {
    if (options.signal.aborted) {
      onExternalAbort();
    } else {
      options.signal.addEventListener('abort', onExternalAbort, { once: true });
    }
  }

  const cleanup = (): void => {
    clearTimeout(timer);
    options.signal?.removeEventListener('abort', onExternalAbort);
  };

  const lookup = createPinnedLookup(options);
  const maxRedirects = options.maxRedirects ?? DEFAULT_MAX_REDIRECTS;

  let currentUrl = options.url;
  let method: 'GET' | 'POST' = options.method;
  let body = options.body;
  const headers: Record<string, string> = { ...options.headers };

  try {
    for (let redirectCount = 0; ; redirectCount += 1) {
      const message = await sendRequest(
        currentUrl,
        method,
        headers,
        body,
        lookup,
        controller.signal,
      );
      const status = message.statusCode ?? 0;

      if (isRedirect(status)) {
        const stream = toWebStream(message);
        await stream.cancel().catch(() => undefined);

        const location = message.headers.location;
        if (location === undefined) {
          throw new ProviderError('Redirect tanpa header Location.', {
            category: 'bad_request',
            code: 'ERR_PROVIDER_REDIRECT_REJECTED',
          });
        }

        if (redirectCount >= maxRedirects) {
          throw new ProviderError('Terlalu banyak redirect.', {
            category: 'bad_request',
            code: 'ERR_PROVIDER_REDIRECT_REJECTED',
          });
        }

        const nextUrl = validateRedirectUrl(new URL(location, currentUrl).toString(), options);

        if (nextUrl.origin !== currentUrl.origin) {
          throw new ProviderError('Redirect lintas origin ditolak demi keamanan credential.', {
            category: 'bad_request',
            code: 'ERR_PROVIDER_REDIRECT_REJECTED',
          });
        }

        if (status === 303 || (method === 'POST' && (status === 301 || status === 302))) {
          method = 'GET';
          body = undefined;
        }

        currentUrl = nextUrl;
        continue;
      }

      const stream = toWebStream(message);
      const url = currentUrl;

      return {
        status,
        headers: toHeaders(message.headers),
        url,
        body: stream,
        abortReason: () => abortReason,
        dispose: () => {
          cleanup();
          void stream.cancel().catch(() => undefined);
        },
      };
    }
  } catch (error) {
    cleanup();
    throw toTransportError(error, abortReason);
  }
}

/** Membaca body dengan batas ukuran (dipakai untuk JSON dan body error). */
export async function readLimitedText(
  response: HttpResponse,
  maxBytes = DEFAULT_MAX_BYTES,
): Promise<string> {
  const reader = response.body.getReader();
  const chunks: Uint8Array[] = [];
  let total = 0;

  try {
    while (true) {
      const { done, value } = await reader.read();
      if (done) break;
      total += value.byteLength;
      if (total > maxBytes) {
        throw new ProviderError('Respons melebihi batas ukuran.', {
          category: 'response_too_large',
          code: 'ERR_PROVIDER_RESPONSE_TOO_LARGE',
          details: { limitBytes: maxBytes },
        });
      }

      chunks.push(value);
    }
  } finally {
    try {
      await reader.cancel();
    } catch {
      // Tidak ada yang perlu ditangani bila stream sudah selesai.
    }
    reader.releaseLock();
  }

  return Buffer.concat(chunks.map((chunk) => Buffer.from(chunk))).toString('utf8');
}

/** Ringkasan body error yang sudah dipotong dan di-redact. */
export async function readErrorBody(
  response: HttpResponse,
  redactor: Redactor,
  maxBytes = 16 * 1024,
): Promise<string> {
  try {
    const text = await readLimitedText(response, maxBytes);
    return truncate(sanitizeTerminal(redactor.redact(text.trim())), 400);
  } catch {
    return '';
  }
}

/** Error HTTP non-2xx dengan kategori, status, dan body yang aman. */
export async function httpStatusError(
  response: HttpResponse,
  redactor: Redactor,
): Promise<ProviderError> {
  const category = classifyStatus(response.status);
  const body = await readErrorBody(response, redactor);
  const message = `${describeCategory(category)} (HTTP ${response.status})${
    body.length > 0 ? `: ${body}` : ''
  }`;

  return new ProviderError(message, { category, status: response.status });
}

/** Memetakan kegagalan saat membaca stream (abort/timeout/putus). */
export function streamFailure(error: unknown, response: HttpResponse): ProviderError {
  if (error instanceof ProviderError) {
    return error;
  }

  const reason = response.abortReason();
  if (reason !== undefined) {
    return toTransportError(error, reason);
  }

  return new ProviderError(describeCategory('stream_interrupted'), {
    category: 'stream_interrupted',
    cause: error,
  });
}
