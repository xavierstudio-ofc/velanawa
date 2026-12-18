// © 2026 Velanawa · Dibuat oleh Xavier · All Rights Reserved · VLNW-XVR-20261214

import { describe, expect, it } from 'vitest';

import { ProviderError } from '../../src/provider/errors.js';
import {
  fallbackBackoffMs,
  isFallbackEligible,
  orderFallbackCandidates,
  RateLimitCooldown,
} from '../../src/provider/routing.js';
import type { FallbackEntry } from '../../src/provider/types.js';

function entry(providerId: string, modelId: string, priority?: number): FallbackEntry {
  return { providerId, modelId, ...(priority === undefined ? {} : { priority }) };
}

describe('isFallbackEligible', () => {
  it('menerima kategori sementara yang boleh di-fallback', () => {
    for (const category of ['network', 'timeout', 'rate_limited', 'server_error'] as const) {
      expect(isFallbackEligible({ category })).toBe(true);
    }
  });

  it('menolak error yang bukan kegagalan sementara', () => {
    for (const category of [
      'authentication',
      'bad_request',
      'invalid_configuration',
      'cancelled',
    ] as const) {
      expect(isFallbackEligible({ category })).toBe(false);
    }
  });
});

describe('orderFallbackCandidates', () => {
  const active = { providerId: 'openai', modelId: 'gpt-4.1-mini' };

  it('mengurutkan berdasarkan priority lalu mengurutkan konfigurasi', () => {
    const ordered = orderFallbackCandidates(
      [entry('anthropic', 'claude-b', 2), entry('openai', 'gpt-4.1', 1), entry('mistral', 'm', 3)],
      active,
    );

    expect(ordered.map((item) => item.modelId)).toEqual(['gpt-4.1', 'claude-b', 'm']);
  });

  it('membuang duplikat dengan model aktif dan entri sama', () => {
    const ordered = orderFallbackCandidates(
      [entry('openai', 'gpt-4.1-mini'), entry('openai', 'gpt-4.1-mini', 5), entry('x', 'y')],
      active,
    );

    expect(ordered).toHaveLength(1);
    expect(ordered[0]?.modelId).toBe('y');
  });

  it('priority default adalah 1', () => {
    const ordered = orderFallbackCandidates([entry('b', 'm2'), entry('a', 'm1')], active);
    expect(ordered.map((item) => item.providerId)).toEqual(['b', 'a']);
  });
});

describe('RateLimitCooldown', () => {
  it('menandai cooldown dan mengelompokkan candidate yang tersedia', () => {
    let now = 1_000;
    const cooldown = new RateLimitCooldown({ now: () => now });

    cooldown.mark('openai', 500);
    expect(cooldown.isCoolingDown('openai')).toBe(true);

    const available = cooldown.available(
      [entry('openai', 'gpt-4.1'), entry('anthropic', 'claude')],
      { providerId: 'openai', modelId: 'gpt-4.1-mini' },
    );

    expect(available.map((item) => item.providerId)).toEqual(['anthropic']);

    now = 2_000;
    expect(cooldown.isCoolingDown('openai')).toBe(false);
  });

  it('mark dengan ms 0 tidak pernah cooldown', () => {
    const cooldown = new RateLimitCooldown({ now: () => 0 });
    cooldown.mark('openai', 0);
    expect(cooldown.isCoolingDown('openai')).toBe(false);
  });

  it('reset membersihkan cooldown', () => {
    const cooldown = new RateLimitCooldown({ now: () => 0 });
    cooldown.mark('x', 1_000);
    cooldown.reset('x');
    expect(cooldown.isCoolingDown('x')).toBe(false);
  });
});

describe('fallbackBackoffMs', () => {
  it('backoff eksponensial dengan batas atas 5s', () => {
    expect(fallbackBackoffMs(1, 250)).toBe(250);
    expect(fallbackBackoffMs(2, 250)).toBe(500);
    expect(fallbackBackoffMs(3, 250)).toBe(1_000);
    expect(fallbackBackoffMs(20, 250)).toBe(5_000);
  });
});

describe('ProviderError retryable', () => {
  it('kategori sementara ditandai retryable', () => {
    const error = new ProviderError('tes', { category: 'server_error' });
    expect(error.retryable).toBe(true);
  });

  it('authentication tidak retryable', () => {
    const error = new ProviderError('tes', { category: 'authentication' });
    expect(error.retryable).toBe(false);
  });
});
