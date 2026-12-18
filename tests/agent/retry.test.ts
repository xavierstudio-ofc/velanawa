// © 2026 Velanawa · Dibuat oleh Xavier · All Rights Reserved · VLNW-XVR-20261214

import { describe, expect, it } from 'vitest';

import { retryWithBackoff } from '../../src/agent/retry.js';
import { ProviderError } from '../../src/provider/errors.js';

const SIGNAL = new AbortController().signal;

function failure(retryable: boolean): ProviderError {
  return new ProviderError('gagal sementara', {
    category: retryable ? 'network' : 'authentication',
  });
}

describe('retryWithBackoff', () => {
  it('mengulang hanya error retryable dan berhenti setelah berhasil', async () => {
    let attempts = 0;

    const result = await retryWithBackoff(
      () => {
        attempts += 1;
        if (attempts < 3) {
          throw failure(true);
        }
        return Promise.resolve('ok');
      },
      {
        maxRetries: 2,
        baseDelayMs: 0,
        signal: SIGNAL,
        shouldRetry: (error) => error instanceof ProviderError && error.retryable,
      },
    );

    expect(result).toBe('ok');
    expect(attempts).toBe(3);
  });

  it('tidak mengulang error permanen', async () => {
    let attempts = 0;

    await expect(
      retryWithBackoff(
        () => {
          attempts += 1;
          throw failure(false);
        },
        {
          maxRetries: 3,
          baseDelayMs: 0,
          signal: SIGNAL,
          shouldRetry: (error) => error instanceof ProviderError && error.retryable,
        },
      ),
    ).rejects.toBeInstanceOf(ProviderError);

    expect(attempts).toBe(1);
  });

  it('berhenti setelah maxRetries', async () => {
    let attempts = 0;

    await expect(
      retryWithBackoff(
        () => {
          attempts += 1;
          throw failure(true);
        },
        {
          maxRetries: 2,
          baseDelayMs: 0,
          signal: SIGNAL,
          shouldRetry: () => true,
        },
      ),
    ).rejects.toBeInstanceOf(ProviderError);

    expect(attempts).toBe(3);
  });

  it('tidak mengulang saat signal sudah dibatalkan', async () => {
    const controller = new AbortController();
    controller.abort();
    let attempts = 0;

    await expect(
      retryWithBackoff(
        () => {
          attempts += 1;
          throw failure(true);
        },
        {
          maxRetries: 3,
          baseDelayMs: 0,
          signal: controller.signal,
          shouldRetry: () => true,
        },
      ),
    ).rejects.toBeInstanceOf(ProviderError);

    expect(attempts).toBe(1);
  });
});
