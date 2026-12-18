// © 2026 Velanawa · Dibuat oleh Xavier · All Rights Reserved · VLNW-XVR-20261214

import { VelanawaError } from '../shared/errors.js';

/** Kategori error yang tampil ke pengguna tanpa membocorkan detail sensitif. */
export const PROVIDER_ERROR_CATEGORIES = [
  'network',
  'tls',
  'timeout',
  'cancelled',
  'bad_request',
  'authentication',
  'forbidden',
  'not_found',
  'payload_too_large',
  'rate_limited',
  'server_error',
  'malformed_response',
  'stream_interrupted',
  'response_too_large',
  'unsupported',
  'malformed_tool_call',
  'secret_unavailable',
  'invalid_configuration',
] as const;

export type ProviderErrorCategory = (typeof PROVIDER_ERROR_CATEGORIES)[number];

export interface ProviderErrorOptions {
  readonly category: ProviderErrorCategory;
  readonly status?: number;
  readonly retryable?: boolean;
  readonly cause?: unknown;
  readonly details?: Readonly<Record<string, unknown>>;
  /** Kode error stabil; default diturunkan dari kategori. */
  readonly code?: string;
}

/** Error provider dengan kategori stabil dan pesan yang sudah aman dibagikan. */
export class ProviderError extends VelanawaError {
  readonly category: ProviderErrorCategory;
  readonly status: number | undefined;
  readonly retryable: boolean;

  constructor(message: string, options: ProviderErrorOptions) {
    super(message, {
      code: options.code ?? `ERR_PROVIDER_${options.category.toUpperCase()}`,
      ...(options.cause === undefined ? {} : { cause: options.cause }),
      ...(options.details === undefined ? {} : { details: options.details }),
    });

    this.name = 'ProviderError';
    this.category = options.category;
    this.status = options.status;
    this.retryable = options.retryable ?? isRetryableCategory(options.category);
    Object.setPrototypeOf(this, new.target.prototype);
  }
}

const RETRYABLE: ReadonlySet<ProviderErrorCategory> = new Set([
  'network',
  'timeout',
  'rate_limited',
  'server_error',
]);

/** Retry hanya untuk error yang aman diulang; auth/validasi tidak pernah. */
export function isRetryableCategory(category: ProviderErrorCategory): boolean {
  return RETRYABLE.has(category);
}

/** Memetakan status HTTP ke kategori error. */
export function classifyStatus(status: number): ProviderErrorCategory {
  if (status === 400 || status === 422) return 'bad_request';
  if (status === 401) return 'authentication';
  if (status === 403) return 'forbidden';
  if (status === 404) return 'not_found';
  if (status === 413) return 'payload_too_large';
  if (status === 429) return 'rate_limited';
  if (status >= 500) return 'server_error';
  if (status >= 300) return 'bad_request';
  return 'bad_request';
}

/** Pesan manusia untuk setiap kategori. */
export function describeCategory(category: ProviderErrorCategory): string {
  switch (category) {
    case 'network':
      return 'Gagal terhubung ke endpoint (DNS/jaringan).';
    case 'tls':
      return 'TLS gagal; periksa sertifikat endpoint.';
    case 'timeout':
      return 'Permintaan melewati batas waktu.';
    case 'cancelled':
      return 'Permintaan dibatalkan.';
    case 'bad_request':
      return 'Permintaan ditolak endpoint (400).';
    case 'authentication':
      return 'Autentikasi gagal; periksa referensi secret.';
    case 'forbidden':
      return 'Akses ditolak endpoint (403).';
    case 'not_found':
      return 'Endpoint atau model tidak ditemukan (404).';
    case 'payload_too_large':
      return 'Payload terlalu besar untuk endpoint (413).';
    case 'rate_limited':
      return 'Rate limit tercapai (429).';
    case 'server_error':
      return 'Endpoint mengalami error server (5xx).';
    case 'malformed_response':
      return 'Respons endpoint tidak sesuai protokol.';
    case 'stream_interrupted':
      return 'Stream terputus sebelum selesai.';
    case 'response_too_large':
      return 'Respons melebihi batas ukuran yang diizinkan.';
    case 'unsupported':
      return 'Fitur tidak didukung endpoint ini.';
    case 'malformed_tool_call':
      return 'Tool call dari model rusak dan tidak boleh dijalankan.';
    case 'secret_unavailable':
      return 'Referensi secret tidak dapat diselesaikan.';
    case 'invalid_configuration':
      return 'Konfigurasi provider tidak valid.';
  }
}
