// © 2026 Velanawa · Dibuat oleh Xavier · All Rights Reserved · VLNW-XVR-20261214

/** Opsi pembuatan {@link VelanawaError}. */
export interface VelanawaErrorOptions {
  /** Kode error stabil untuk dipetakan ke pesan UI dan exit code. */
  readonly code: string;
  /** Penyebab asli (misalnya error jaringan), disimpan untuk diagnosa. */
  readonly cause?: unknown;
  /** Konteks tambahan yang aman ditampilkan; jangan pernah berisi secret. */
  readonly details?: Readonly<Record<string, unknown>>;
}

/**
 * Error dasar Velanawa.
 *
 * Semua error yang dibuat kode Velanawa membawa `code` agar lapisan CLI dapat
 * menerjemahkannya menjadi pesan pengguna tanpa mencocokkan teks pesan.
 */
export class VelanawaError extends Error {
  readonly code: string;
  readonly details: Readonly<Record<string, unknown>> | undefined;

  constructor(message: string, options: VelanawaErrorOptions) {
    if (options.code.trim().length === 0) {
      throw new TypeError('VelanawaError membutuhkan kode error yang tidak kosong.');
    }

    super(message, options.cause === undefined ? undefined : { cause: options.cause });

    this.name = 'VelanawaError';
    this.code = options.code;
    this.details = options.details;

    // Menjaga `instanceof` tetap benar saat target kompilasi berbeda.
    Object.setPrototypeOf(this, new.target.prototype);
  }
}

/** Type guard untuk {@link VelanawaError}. */
export function isVelanawaError(value: unknown): value is VelanawaError {
  return value instanceof VelanawaError;
}

/** Mengubah nilai yang dilempar apa pun menjadi `Error`. */
export function toError(value: unknown): Error {
  if (value instanceof Error) {
    return value;
  }

  if (typeof value === 'string' && value.trim().length > 0) {
    return new Error(value, { cause: value });
  }

  return new Error('Terjadi error yang tidak dikenali.', { cause: value });
}
