// © 2026 Velanawa · Dibuat oleh Xavier · All Rights Reserved · VLNW-XVR-20261214

/* eslint-disable no-control-regex -- file ini memang membersihkan karakter kontrol */

/**
 * Membersihkan teks yang berasal dari luar (model, endpoint, tool, file) agar
 * aman ditampilkan di terminal.
 *
 * Teks tidak tepercaya dapat berisi escape sequence yang memanipulasi layar,
 * menyembunyikan output, atau memicu fitur terminal (misalnya OSC 52 untuk
 * menulis clipboard). Karakter bidi/invisible juga dibuang agar teks tidak bisa
 * menyamar sebagai pesan lain. Newline dan tab dipertahankan; carriage return
 * dan karakter kontrol lain dibuang.
 */
export function sanitizeTerminal(text: string): string {
  return (
    text
      // OSC: ESC ] ... BEL atau ESC \
      .replace(/\u001b\][^\u0007\u001b]*(?:\u0007|\u001b\\)/g, '')
      // CSI: ESC [ parameter final-byte
      .replace(/\u001b\[[0-9;:?]*[ -/]*[@-~]/g, '')
      // Escape dua karakter lainnya (DCS, SOS, PM, APC, single shifts)
      .replace(/\u001b[@-_]/g, '')
      // Bidi override/isolate dan zero-width yang bisa menyamarkan teks.
      .replace(/[\u200b-\u200f\u202a-\u202e\u2060-\u2064\u2066-\u2069\ufeff]/g, '')
      // C0/C1 kontrol kecuali tab (\u0009) dan newline (\u000a)
      .replace(/[\u0000-\u0008\u000b-\u001f\u007f-\u009f]/g, '')
  );
}

/** Apakah teks mengandung escape/control sequence yang berbahaya. */
export function hasTerminalControl(text: string): boolean {
  return /[\u0000-\u0008\u000b-\u001f\u007f-\u009f]|\u001b|[\u200b-\u200f\u202a-\u202e\u2060-\u2064\u2066-\u2069\ufeff]/.test(
    text,
  );
}
