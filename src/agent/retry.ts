// © 2026 Velanawa · Dibuat oleh Xavier · All Rights Reserved · VLNW-XVR-20261214

import { ProviderError, describeCategory } from '../provider/errors.js';

export interface RetryOptions {
  /** Jumlah percobaan ulang SETELAH percobaan pertama. */
  readonly maxRetries: number;
  readonly baseDelayMs: number;
  readonly signal: AbortSignal;
  readonly shouldRetry: (error: unknown) => boolean;
}

/** Jeda yang bisa dibatalkan; dipakai retry dan test. */
export function delay(ms: number, signal: AbortSignal): Promise<void> {
  if (signal.aborted) {
    return Promise.reject(newCancelled());
  }

  if (ms <= 0) {
    return Promise.resolve();
  }

  return new Promise<void>((resolve, reject) => {
    const timer = setTimeout(() => {
      signal.removeEventListener('abort', onAbort);
      resolve();
    }, ms);

    const onAbort = (): void => {
      clearTimeout(timer);
      reject(newCancelled());
    };

    signal.addEventListener('abort', onAbort, { once: true });
  });
}

function newCancelled(): ProviderError {
  return new ProviderError(describeCategory('cancelled'), { category: 'cancelled' });
}

/** Backoff eksponensial sederhana dengan batas atas. */
export function backoffDelay(attempt: number, baseDelayMs: number): number {
  return Math.min(baseDelayMs * 2 ** Math.max(0, attempt - 1), 5_000);
}

/**
 * Retry terbatas untuk operasi tanpa efek samping.
 *
 * Hanya error yang ditandai `retryable` yang diulang. Pemanggil wajib memastikan
 * operasi tidak punya efek samping yang belum idempoten; agent loop hanya
 * memakai ini untuk request provider sebelum ada event yang diteruskan.
 */
export async function retryWithBackoff<T>(
  operation: () => Promise<T>,
  options: RetryOptions,
): Promise<T> {
  let attempt = 0;

  for (;;) {
    try {
      return await operation();
    } catch (error) {
      const retryable = options.shouldRetry(error);
      if (!retryable || attempt >= options.maxRetries || options.signal.aborted) {
        throw error;
      }

      attempt += 1;
      await delay(backoffDelay(attempt, options.baseDelayMs), options.signal);
    }
  }
}
