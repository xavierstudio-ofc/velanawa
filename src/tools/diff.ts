// © 2026 Velanawa · Dibuat oleh Xavier · All Rights Reserved · VLNW-XVR-20261214

/**
 * Unified diff line-based yang dibatasi.
 *
 * Dipakai tool filesystem agar setiap perubahan bisa ditinjau sebelum/sesudah
 * dan ditampilkan ke pengguna. Algoritma memakai LCS dengan batas ukuran agar
 * file besar tidak menghabiskan memori; bila batas terlampaui, diff
 * disederhanakan dan ditandai jujur.
 */

const DEFAULT_CONTEXT_LINES = 3;
const DEFAULT_MAX_CELLS = 2_000_000;

type OpType = 'equal' | 'delete' | 'insert';

interface Op {
  readonly type: OpType;
  readonly line: string;
}

export interface DiffOptions {
  /** Baris konteks di sekitar perubahan (default 3). */
  readonly contextLines?: number;
  /** Batas sel matriks LCS (default 2.000.000). */
  readonly maxCells?: number;
  /** Tandai file baru sehingga header memakai `/dev/null`. */
  readonly newFile?: boolean;
}

export interface DiffResult {
  readonly text: string;
  readonly added: number;
  readonly removed: number;
  /** `true` bila diff tidak presisi karena perubahan terlalu besar. */
  readonly simplified: boolean;
}

function splitLines(text: string): string[] {
  const lines = text.split('\n').map((line) => (line.endsWith('\r') ? line.slice(0, -1) : line));

  if (lines.length > 0 && lines.at(-1) === '') {
    lines.pop();
  }

  return lines;
}

function countType(ops: readonly Op[], type: OpType): number {
  return ops.reduce((total, op) => (op.type === type ? total + 1 : total), 0);
}

function computeOps(
  a: readonly string[],
  b: readonly string[],
  maxCells: number,
): {
  readonly ops: readonly Op[];
  readonly simplified: boolean;
} {
  let start = 0;
  while (start < a.length && start < b.length && a[start] === b[start]) {
    start += 1;
  }

  let endA = a.length;
  let endB = b.length;
  while (endA > start && endB > start && a[endA - 1] === b[endB - 1]) {
    endA -= 1;
    endB -= 1;
  }

  const middleA = a.slice(start, endA);
  const middleB = b.slice(start, endB);
  const prefix = a.slice(0, start).map<Op>((line) => ({ type: 'equal', line }));
  const suffix = a.slice(endA).map<Op>((line) => ({ type: 'equal', line }));

  if (middleA.length === 0 && middleB.length === 0) {
    return { ops: [...prefix, ...suffix], simplified: false };
  }

  const rows = middleA.length;
  const columns = middleB.length;

  // Selalu sertakan satu baris/kolom ekstra untuk kemungkinan salah satu sisi
  // kosong; batas sel menjaga memori tetap wajar.
  if ((rows + 1) * (columns + 1) > maxCells) {
    const fallback: Op[] = [
      ...middleA.map<Op>((line) => ({ type: 'delete', line })),
      ...middleB.map<Op>((line) => ({ type: 'insert', line })),
    ];

    return { ops: [...prefix, ...fallback, ...suffix], simplified: true };
  }

  const width = columns + 1;
  const table = new Uint32Array((rows + 1) * width);

  for (let row = rows - 1; row >= 0; row -= 1) {
    for (let column = columns - 1; column >= 0; column -= 1) {
      const index = row * width + column;
      table[index] =
        middleA[row] === middleB[column]
          ? (table[(row + 1) * width + column + 1] ?? 0) + 1
          : Math.max(table[(row + 1) * width + column] ?? 0, table[row * width + column + 1] ?? 0);
    }
  }

  const middle: Op[] = [];
  let row = 0;
  let column = 0;

  while (row < rows && column < columns) {
    if (middleA[row] === middleB[column]) {
      middle.push({ type: 'equal', line: middleA[row] ?? '' });
      row += 1;
      column += 1;
      continue;
    }

    const down = table[(row + 1) * width + column] ?? 0;
    const right = table[row * width + column + 1] ?? 0;

    if (down >= right) {
      middle.push({ type: 'delete', line: middleA[row] ?? '' });
      row += 1;
    } else {
      middle.push({ type: 'insert', line: middleB[column] ?? '' });
      column += 1;
    }
  }

  while (row < rows) {
    middle.push({ type: 'delete', line: middleA[row] ?? '' });
    row += 1;
  }

  while (column < columns) {
    middle.push({ type: 'insert', line: middleB[column] ?? '' });
    column += 1;
  }

  return { ops: [...prefix, ...middle, ...suffix], simplified: false };
}

function buildHunks(ops: readonly Op[], contextLines: number): string[] {
  const changes: number[] = [];
  for (const [index, op] of ops.entries()) {
    if (op.type !== 'equal') {
      changes.push(index);
    }
  }

  if (changes.length === 0) {
    return [];
  }

  const oldBefore: number[] = [];
  const newBefore: number[] = [];
  let oldCount = 0;
  let newCount = 0;

  for (const op of ops) {
    oldBefore.push(oldCount);
    newBefore.push(newCount);

    if (op.type !== 'insert') {
      oldCount += 1;
    }

    if (op.type !== 'delete') {
      newCount += 1;
    }
  }

  const ranges: { start: number; end: number }[] = [];

  for (const index of changes) {
    const start = Math.max(0, index - contextLines);
    const end = Math.min(ops.length, index + contextLines + 1);
    const last = ranges.at(-1);

    if (last !== undefined && start <= last.end) {
      last.end = Math.max(last.end, end);
    } else {
      ranges.push({ start, end });
    }
  }

  const output: string[] = [];

  for (const range of ranges) {
    const slice = ops.slice(range.start, range.end);
    const removed = countType(slice, 'delete');
    const added = countType(slice, 'insert');
    const oldStart =
      removed === 0 ? (oldBefore[range.start] ?? 0) : (oldBefore[range.start] ?? 0) + 1;
    const newStart =
      added === 0 ? (newBefore[range.start] ?? 0) : (newBefore[range.start] ?? 0) + 1;
    const oldTotal = countType(slice, 'equal') + removed;
    const newTotal = countType(slice, 'equal') + added;

    output.push(
      `@@ -${oldStart},${removed === 0 ? 0 : oldTotal} +${newStart},${added === 0 ? 0 : newTotal} @@`,
    );

    for (const op of slice) {
      const marker = op.type === 'equal' ? ' ' : op.type === 'delete' ? '-' : '+';
      output.push(`${marker}${op.line}`);
    }
  }

  return output;
}

/**
 * Membuat unified diff `a/<label>` → `b/<label>`.
 *
 * @param oldText isi lama (string kosong untuk file baru)
 * @param newText isi baru
 * @param label path relatif untuk header diff
 */
export function createUnifiedDiff(
  oldText: string,
  newText: string,
  label: string,
  options: DiffOptions = {},
): DiffResult {
  if (oldText === newText) {
    return { text: '', added: 0, removed: 0, simplified: false };
  }

  if (oldText.replace(/\r\n/g, '\n') === newText.replace(/\r\n/g, '\n') && oldText !== newText) {
    return {
      text: '# Perbedaan hanya pada line ending (CRLF/LF).\n',
      added: 0,
      removed: 0,
      simplified: false,
    };
  }

  const oldLines = splitLines(oldText);
  const newLines = splitLines(newText);

  if (
    oldLines.length === newLines.length &&
    oldLines.every((line, index) => line === newLines[index])
  ) {
    return {
      text: '# Perbedaan hanya pada baris baru di akhir file (newline EOF).\n',
      added: 0,
      removed: 0,
      simplified: false,
    };
  }

  const { ops, simplified } = computeOps(
    oldLines,
    newLines,
    Math.max(1, options.maxCells ?? DEFAULT_MAX_CELLS),
  );
  const hunks = buildHunks(ops, options.contextLines ?? DEFAULT_CONTEXT_LINES);

  if (hunks.length === 0) {
    return {
      text: '# Tidak ada perbedaan baris yang terdeteksi.\n',
      added: 0,
      removed: 0,
      simplified,
    };
  }

  const oldHeader = options.newFile === true ? '/dev/null' : `a/${label}`;
  const lines = [
    ...(simplified
      ? ['# Diff disederhanakan: perubahan terlalu besar untuk dibandingkan presisi.']
      : []),
    `--- ${oldHeader}`,
    `+++ b/${label}`,
    ...hunks,
  ];

  return {
    text: `${lines.join('\n')}\n`,
    added: countType(ops, 'insert'),
    removed: countType(ops, 'delete'),
    simplified,
  };
}
