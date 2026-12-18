// © 2026 Velanawa · Dibuat oleh Xavier · All Rights Reserved · VLNW-XVR-20261214

import { describe, expect, it } from 'vitest';

import { hasTerminalControl, sanitizeTerminal } from '../../src/shared/terminal.js';

describe('sanitizeTerminal', () => {
  it('membiarkan teks biasa, newline, dan tab', () => {
    expect(sanitizeTerminal('halo dunia\nbaris\tdetail')).toBe('halo dunia\nbaris\tdetail');
  });

  it('membuang escape CSI dan OSC', () => {
    expect(sanitizeTerminal('\u001b[31mmerah\u001b[0m')).toBe('merah');
    expect(sanitizeTerminal('a\u001b]0;judul\u0007b')).toBe('ab');
    expect(sanitizeTerminal('a\u001b]52;c;ZXZpbA==\u001b\\b')).toBe('ab');
  });

  it('membuang carriage return dan karakter kontrol', () => {
    expect(sanitizeTerminal('aman\r\nsembunyi\u0007')).toBe('aman\nsembunyi');
  });

  it('membuang bidi override dan zero-width', () => {
    expect(sanitizeTerminal('kode\u202eaman\u200b')).toBe('kodeaman');
  });

  it('mendeteksi karakter berbahaya', () => {
    expect(hasTerminalControl('biasa')).toBe(false);
    expect(hasTerminalControl('\u001b[2J')).toBe(true);
    expect(hasTerminalControl('x\u202ey')).toBe(true);
  });
});
