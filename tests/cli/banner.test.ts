// © 2026 Velanawa · Dibuat oleh Xavier · All Rights Reserved · VLNW-XVR-20261214

import { describe, expect, it } from 'vitest';

import { BANNER_ART, BANNER_WIDTH, renderBanner, WORDMARK } from '../../src/cli/ui/banner.js';

describe('banner', () => {
  it('memakai art ASCII pada terminal yang cukup lebar', () => {
    const lines = renderBanner({ columns: 120 });
    expect(lines).toEqual(BANNER_ART);
    expect(lines.length).toBe(6);
  });

  it('memakai wordmark polos pada terminal sempit', () => {
    expect(renderBanner({ columns: BANNER_WIDTH - 1 })).toEqual([WORDMARK]);
    expect(renderBanner({ columns: 40 })).toEqual(['VELANAWA']);
  });

  it('memakai art tepat pada lebar banner', () => {
    expect(renderBanner({ columns: BANNER_WIDTH })).toEqual(BANNER_ART);
  });

  it('tidak menyisipkan ANSI (pewarnaan dilakukan theme)', () => {
    for (const line of renderBanner({ columns: 120 })) {
      expect(line.includes('\u001b')).toBe(false);
    }
    expect(WORDMARK.includes('\u001b')).toBe(false);
  });

  it('lebar banner adalah lebar baris terpanjang', () => {
    const widest = Math.max(...BANNER_ART.map((line) => [...line].length));
    expect(BANNER_WIDTH).toBe(widest);
  });
});
