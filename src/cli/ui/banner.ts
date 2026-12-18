// © 2026 Velanawa · Dibuat oleh Xavier · All Rights Reserved · VLNW-XVR-20261214

/** Wordmark polos untuk terminal sempit atau tanpa dukungan karakter block. */
export const WORDMARK = 'VELANAWA';

/**
 * Banner ASCII untuk startup dan `--version`.
 *
 * Karakter block Unicode aman pada terminal modern; bila kolom terminal lebih
 * sempit dari lebar banner, UI memakai {@link WORDMARK} agar tidak terpotong.
 */
export const BANNER_ART: readonly string[] = [
  '██╗   ██╗███████╗██╗      █████╗ ███╗   ██╗ █████╗ ██╗    ██╗ █████╗ ',
  '██║   ██║██╔════╝██║     ██╔══██╗████╗  ██║██╔══██╗██║    ██║██╔══██╗',
  '██║   ██║█████╗  ██║     ███████║██╔██╗ ██║███████║██║ █╗ ██║███████║',
  '╚██╗ ██╔╝██╔══╝  ██║     ██╔══██║██║╚██╗██║██╔══██║██║███╗██║██╔══██║',
  ' ╚████╔╝ ███████╗███████╗██║  ██║██║ ╚████║██║  ██║╚███╔███╔╝██║  ██║',
  '  ╚═══╝  ╚══════╝╚══════╝╚═╝  ╚═╝╚═╝  ╚═══╝╚═╝  ╚═╝ ╚══╝╚══╝ ╚═╝  ╚═╝',
];

/** Lebar banner dalam code point (bukan byte). */
export const BANNER_WIDTH = BANNER_ART.reduce(
  (widest, line) => Math.max(widest, [...line].length),
  0,
);

/**
 * Memilih bentuk banner sesuai lebar terminal.
 *
 * Mengembalikan baris tanpa ANSI; pewarnaan dilakukan oleh pemanggil agar
 * theme tetap satu sumber.
 */
export function renderBanner(options: { readonly columns: number }): readonly string[] {
  return options.columns >= BANNER_WIDTH ? BANNER_ART : [WORDMARK];
}
