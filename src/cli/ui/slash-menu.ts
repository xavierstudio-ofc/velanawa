// © 2026 Velanawa · Dibuat oleh Xavier · MIT License · VLNW-XVR-20261214

/**
 * Menu perintah yang muncul saat baris input diawali `/`.
 *
 * Hanya aktif pada terminal interaktif (TTY). Saat input dipipe, menu tidak
 * digambar sama sekali agar output tetap bersih untuk automasi dan test.
 *
 * Menu digambar *di bawah* baris prompt milik readline. Setiap kali isi baris
 * berubah, blok menu sebelumnya dihapus lebih dulu supaya tidak menumpuk.
 */

const MAX_ROWS = 8;

export interface MenuEntry {
  readonly name: string;
  readonly description: string;
}

export interface SlashMenuHost {
  /** Menulis ke output terminal (biasanya stdout). */
  readonly write: (text: string) => void;
  /** Tinggi blok menu yang sedang tampil. */
  readonly height: number;
  readonly setHeight: (height: number) => void;
}

/** Menyaring perintah berdasarkan potongan yang diketik setelah `/`. */
export function filterCommands(
  commands: readonly (readonly [string, string])[],
  line: string,
): MenuEntry[] {
  const trimmed = line.trimStart();
  if (!trimmed.startsWith('/')) {
    return [];
  }

  // Hanya argumen pertama yang dipakai menyaring; setelah spasi menu ditutup.
  const query = trimmed.slice(1);
  if (query.includes(' ')) {
    return [];
  }

  const needle = query.toLowerCase();
  return commands
    .filter(([name]) => name.slice(1).toLowerCase().startsWith(needle))
    .map(([name, description]) => ({ name, description }));
}

function renderMenu(entries: readonly MenuEntry[], columns: number): string {
  const visible = entries.slice(0, MAX_ROWS);
  const width = visible.reduce((max, entry) => {
    // 2 spasi indentasi + nama + 2 spasi pemisah.
    return Math.max(max, entry.name.length + 4);
  }, 0);

  const lines = visible.map((entry) => {
    const name = entry.name.padEnd(width);
    const room = Math.max(8, columns - width - 2);
    const description =
      entry.description.length > room
        ? `${entry.description.slice(0, room - 1)}…`
        : entry.description;
    return `  \u001b[38;5;245m${name}\u001b[0m\u001b[2m${description}\u001b[0m`;
  });

  if (entries.length > visible.length) {
    lines.push(`  \u001b[2m… ${entries.length - visible.length} perintah lain\u001b[0m`);
  }

  return lines.join('\n');
}

export interface SlashMenu {
  /** Dipanggil setiap isi baris berubah. */
  readonly update: (line: string) => void;
  /** Hapus blok menu (dipanggil sebelum baris diproses atau saat keluar). */
  readonly clear: () => void;
}

/**
 * Membuat pengendali menu untuk satu sesi readline.
 *
 * `host.height` menyimpan tinggi blok yang sedang tampil sehingga penghapusan
 * selalu presisi, termasuk saat jumlah hasil berubah.
 */
export function createSlashMenu(options: {
  readonly commands: readonly (readonly [string, string])[];
  readonly columns: number;
  readonly host: SlashMenuHost;
}): SlashMenu {
  const { host } = options;
  let lastSignature = '';

  const erase = (): void => {
    if (host.height === 0) {
      return;
    }

    // Turun ke baris terakhir blok, hapus sampai akhir layar, lalu kembali.
    host.write(`\u001b[${String(host.height)}B\u001b[J\u001b[${String(host.height)}A`);
    host.setHeight(0);
  };

  const clear = (): void => {
    erase();
    lastSignature = '';
  };

  const update = (line: string): void => {
    const entries = filterCommands(options.commands, line);
    const signature = entries.map((entry) => entry.name).join(',');

    if (signature === lastSignature) {
      return;
    }

    erase();
    lastSignature = signature;

    if (entries.length === 0) {
      return;
    }

    const block = renderMenu(entries, options.columns);
    const height = block.split('\n').length;
    host.write(`\n${block}\u001b[${String(height)}A`);
    host.setHeight(height);
  };

  return { update, clear };
}
