// © 2026 Velanawa · Dibuat oleh Xavier · All Rights Reserved · VLNW-XVR-20261214

import type { ProviderErrorCategory } from './errors.js';
import type { FallbackEntry, ProviderConfig } from './types.js';

/** Kategori yang boleh memicu fallback (hanya kegagalan sementara). */
const FALLBACK_CATEGORIES: ReadonlySet<ProviderErrorCategory> = new Set([
  'network',
  'timeout',
  'rate_limited',
  'server_error',
  'stream_interrupted',
  'malformed_response',
]);

/**
 * Kapan fallback boleh dipakai.
 *
 * auth/bad_request/invalid_configuration tidak pernah di-fallback: error itu
 * bukan kegagalan sementara, jadi memindah provider hanya menyembunyikan
 * penyebab sebenarnya.
 */
export function isFallbackEligible(error: { readonly category: ProviderErrorCategory }): boolean {
  return FALLBACK_CATEGORIES.has(error.category);
}

/**
 * Urutan candidate fallback: `priority` naik, lalu urutan konfigurasi.
 *
 * Kandidat yang sama dengan model aktif disaring agar fallback tidak
 * mengulang provider yang sudah gagal.
 */
export function orderFallbackCandidates(
  candidates: readonly FallbackEntry[],
  active: Readonly<{ providerId: string; modelId: string }>,
): readonly FallbackEntry[] {
  const seen = new Set<string>([`${active.providerId}/${active.modelId}`]);

  return candidates
    .filter((entry) => {
      const key = `${entry.providerId}/${entry.modelId}`;
      if (seen.has(key)) {
        return false;
      }

      seen.add(key);
      return true;
    })
    .sort((left, right) => (left.priority ?? 1) - (right.priority ?? 1));
}

/**
 * Cooldown in-memory per provider setelah `rate_limited`.
 *
 * Tanpa cooldown, model yang sama bisa langsung dicoba ulang dan endpoint
 * tetap kebanjiran. Cooldown tidak menyimpan secret atau data percakapan.
 */
export class RateLimitCooldown {
  readonly #until = new Map<string, number>();
  readonly #now: () => number;

  constructor(options: { readonly now?: () => number } = {}) {
    this.#now = options.now ?? (() => Date.now());
  }

  /** Catat cooldown; `ms <= 0` berarti tanpa cooldown. */
  mark(providerId: string, ms: number): void {
    if (ms > 0) {
      this.#until.set(providerId, this.#now() + ms);
    }
  }

  /** `true` bila provider sedang didinginkan. */
  isCoolingDown(providerId: string): boolean {
    const until = this.#until.get(providerId);
    return until !== undefined && until > this.#now();
  }

  /** Candidate yang tidak sedang cooldown, sesuai urutan fallback. */
  available(
    candidates: readonly FallbackEntry[],
    active: Readonly<{ providerId: string; modelId: string }>,
  ): readonly FallbackEntry[] {
    return orderFallbackCandidates(candidates, active).filter(
      (entry) => !this.isCoolingDown(entry.providerId),
    );
  }

  reset(providerId: string): void {
    this.#until.delete(providerId);
  }
}

/** Jeda dasar backoff fallback; sama dengan retry provider (exponential, cap 5s). */
export function fallbackBackoffMs(attempt: number, baseDelayMs: number): number {
  return Math.min(baseDelayMs * 2 ** Math.max(0, attempt - 1), 5_000);
}

/** Deskripsi satu candidate untuk pesan notice yang tidak membocorkan secret. */
export function describeCandidate(entry: FallbackEntry, provider: ProviderConfig): string {
  return `${provider.id}/${entry.modelId}`;
}
