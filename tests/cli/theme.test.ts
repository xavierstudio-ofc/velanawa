// © 2026 Velanawa · Dibuat oleh Xavier · All Rights Reserved · VLNW-XVR-20261214

import { describe, expect, it } from 'vitest';

import { createTheme, detectColorSupport, hexToRgb, PALETTE } from '../../src/cli/ui/theme.js';

describe('hexToRgb', () => {
  it('mengubah hex menjadi RGB', () => {
    expect(hexToRgb('#3998E8')).toEqual([57, 152, 232]);
    expect(hexToRgb('101827')).toEqual([16, 24, 39]);
  });

  it('menolak nilai yang bukan hex 6 digit', () => {
    expect(() => hexToRgb('#12345')).toThrow(TypeError);
    expect(() => hexToRgb('blue')).toThrow(TypeError);
  });
});

describe('palet', () => {
  it('sesuai panduan branding', () => {
    expect(PALETTE.primary).toBe('#3998E8');
    expect(PALETTE.background).toBe('#101827');
    expect(PALETTE.surface).toBe('#192438');
    expect(PALETTE.text).toBe('#EAF2FF');
    expect(PALETTE.muted).toBe('#91A4BD');
    expect(PALETTE.success).toBe('#2ECC71');
    expect(PALETTE.warning).toBe('#F1C40F');
    expect(PALETTE.error).toBe('#EF5350');
  });
});

describe('detectColorSupport', () => {
  it('mengikuti TTY bila tidak ada override', () => {
    expect(detectColorSupport({ isTTY: true, env: {} })).toBe(true);
    expect(detectColorSupport({ isTTY: false, env: {} })).toBe(false);
  });

  it('NO_COLOR mematikan warna walau TTY', () => {
    expect(detectColorSupport({ isTTY: true, env: { NO_COLOR: '1' } })).toBe(false);
  });

  it('NO_COLOR kosong diabaikan', () => {
    expect(detectColorSupport({ isTTY: true, env: { NO_COLOR: '' } })).toBe(true);
  });

  it('TERM=dumb mematikan warna', () => {
    expect(detectColorSupport({ isTTY: true, env: { TERM: 'dumb' } })).toBe(false);
  });

  it('FORCE_COLOR menyalakan warna pada output non-TTY', () => {
    expect(detectColorSupport({ isTTY: false, env: { FORCE_COLOR: '1' } })).toBe(true);
    expect(detectColorSupport({ isTTY: false, env: { FORCE_COLOR: '0' } })).toBe(false);
    expect(detectColorSupport({ isTTY: false, env: { FORCE_COLOR: 'false' } })).toBe(false);
  });
});

describe('createTheme', () => {
  it('tanpa warna mengembalikan teks apa adanya', () => {
    const theme = createTheme({ color: false });
    expect(theme.paint('primary', 'halo')).toBe('halo');
    expect(theme.bold('halo')).toBe('halo');
    expect(theme.dim('halo')).toBe('halo');
    expect(theme.color).toBe(false);
  });

  it('dengan warna memakai ANSI truecolor dan reset', () => {
    const theme = createTheme({ color: true });
    const painted = theme.paint('primary', 'halo');
    expect(painted).toBe('\u001b[38;2;57;152;232mhalo\u001b[0m');
    expect(theme.bold('x')).toBe('\u001b[1mx\u001b[0m');
    expect(theme.dim('x')).toBe('\u001b[38;2;145;164;189mx\u001b[0m');
  });
});
