// © 2026 Velanawa · Dibuat oleh Xavier · MIT License · VLNW-XVR-20261214

/**
 * Layar penuh gaya terminal untuk sesi interaktif.
 *
 * Hanya dipakai saat stdin dan stdout benar-benar TTY. Output yang dipipe
 * tidak pernah menerima escape sequence, sehingga automasi dan test tetap
 * bersih.
 *
 * Pendekatan sengaja minimal: alternate screen + satu baris status yang
 * digambar ulang, bukan renderer frame penuh. Terminal milik pengguna tetap
 * dipulihkan walau proses keluar karena error.
 */

const ESC = '\u001b[';

/** Masuk alternate screen, sembunyikan kursor sementara saat menggambar. */
export const ENTER_SCREEN = `${ESC}?1049h`;

/** Kembali ke layar asli (scrollback pengguna utuh). */
export const LEAVE_SCREEN = `${ESC}?1049l`;

export const HIDE_CURSOR = `${ESC}?25l`;
export const SHOW_CURSOR = `${ESC}?25h`;

/** Pindah ke pojok kiri atas lalu bersihkan dari kursor sampai akhir layar. */
export const HOME_CLEAR = `${ESC}H${ESC}J`;

export interface ScreenMode {
  /** `true` bila kedua stream adalah TTY; menentukan penggunaan escape. */
  readonly interactive: boolean;
}

/**
 * Membungkus sesi dengan alternate screen.
 *
 * `cleanup` idempoten: aman dipanggil dari `finally` dan dari handler sinyal.
 */
export function openScreen(write: (text: string) => void, mode: ScreenMode): () => void {
  if (!mode.interactive) {
    return () => undefined;
  }

  let closed = false;
  write(ENTER_SCREEN);

  return () => {
    if (closed) {
      return;
    }

    closed = true;
    write(`${SHOW_CURSOR}${LEAVE_SCREEN}`);
  };
}

/** Menggambar ulang seluruh layar dari daftar baris. */
export function paintScreen(write: (text: string) => void, lines: readonly string[]): void {
  write(`${HIDE_CURSOR}${HOME_CLEAR}${lines.join('\r\n')}${SHOW_CURSOR}`);
}

/**
 * Memotong baris agar tidak melewati lebar terminal.
 *
 * Escape sequence dihitung nol supaya baris berwarna tidak terpotong di tengah
 * kode warna. Baris yang dipotong diberi elipsis.
 */
export function fitLine(line: string, columns: number): string {
  if (columns <= 0) {
    return '';
  }

  let visible = 0;
  let index = 0;

  while (index < line.length) {
    if (line.startsWith(`${ESC}`, index)) {
      const end = line.indexOf('m', index);
      index = end === -1 ? line.length : end + 1;
      continue;
    }

    if (visible >= columns) {
      // Reset warna dulu supaya sisa baris tidak ikut berwarna.
      return `${line.slice(0, index).trimEnd()}\u001b[0m…`;
    }

    visible += 1;
    index += 1;
  }

  return line;
}

export interface StatusLineInput {
  readonly mode: string;
  readonly effort: string;
  readonly model: string | null;
  readonly workspace: string;
}

/**
 * Baris status ringkas: mode, effort, model, lalu workspace.
 *
 * Workspace ditampilkan sebagai nama folder terakhir agar tidak memenuhi lebar
 * terminal pada path panjang.
 */
export function statusLine(input: StatusLineInput): string {
  const folder = input.workspace.split(/[\\/]/).filter(Boolean).pop() ?? input.workspace;
  const model = input.model ?? 'belum ada model';
  return `${input.mode} · effort ${input.effort} · ${model} · ${folder}`;
}
