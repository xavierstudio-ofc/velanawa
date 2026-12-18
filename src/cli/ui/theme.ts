// © 2026 Velanawa · Dibuat oleh Xavier · All Rights Reserved · VLNW-XVR-20261214

/** Palet awal Velanawa (panduan branding). */
export const PALETTE = {
  primary: '#3998E8',
  background: '#101827',
  surface: '#192438',
  text: '#EAF2FF',
  muted: '#91A4BD',
  success: '#2ECC71',
  warning: '#F1C40F',
  error: '#EF5350',
} as const;

export type PaletteKey = keyof typeof PALETTE;

/** Warna semantik yang boleh dipakai oleh UI terminal. */
export type ThemeColor = 'primary' | 'text' | 'muted' | 'success' | 'warning' | 'error';

const RESET = '\u001b[0m';
const BOLD = '\u001b[1m';

const HEX_PATTERN = /^#?([0-9a-fA-F]{6})$/;

/** Mengubah `#RRGGBB` menjadi triplet RGB. */
export function hexToRgb(hex: string): readonly [number, number, number] {
  const match = HEX_PATTERN.exec(hex);
  if (match?.[1] === undefined) {
    throw new TypeError(`Warna hex tidak valid: ${hex}`);
  }

  const value = Number.parseInt(match[1], 16);
  return [(value >> 16) & 0xff, (value >> 8) & 0xff, value & 0xff];
}

/** Escape sequence truecolor untuk warna latar depan. */
export function ansiForeground(hex: string): string {
  const [red, green, blue] = hexToRgb(hex);
  return `\u001b[38;2;${red};${green};${blue}m`;
}

/** Penulisan teks dengan atau tanpa ANSI. */
export interface Theme {
  readonly color: boolean;
  readonly paint: (color: ThemeColor, text: string) => string;
  readonly bold: (text: string) => string;
  readonly dim: (text: string) => string;
}

/**
 * Menentukan apakah ANSI aman dipakai.
 *
 * Prioritas: `NO_COLOR` dan `TERM=dumb` mematikan warna; `FORCE_COLOR`
 * menyalakannya walau output bukan TTY (untuk pipeline yang memintanya).
 */
export function detectColorSupport(input: {
  readonly isTTY: boolean;
  readonly env: Readonly<Record<string, string | undefined>>;
}): boolean {
  const noColor = input.env.NO_COLOR;
  if (noColor !== undefined && noColor !== '') {
    return false;
  }

  if (input.env.TERM === 'dumb') {
    return false;
  }

  const forceColor = input.env.FORCE_COLOR;
  if (forceColor !== undefined) {
    if (forceColor === '0' || forceColor.toLowerCase() === 'false') {
      return false;
    }

    if (forceColor !== '') {
      return true;
    }
  }

  return input.isTTY;
}

/** Membuat theme; bila `color` false semua fungsi menjadi identitas. */
export function createTheme(options: { readonly color: boolean }): Theme {
  const { color } = options;

  const paint = (name: ThemeColor, text: string): string => {
    if (!color) {
      return text;
    }

    return `${ansiForeground(PALETTE[name])}${text}${RESET}`;
  };

  return {
    color,
    paint,
    bold: (text: string) => (color ? `${BOLD}${text}${RESET}` : text),
    dim: (text: string) => paint('muted', text),
  };
}
