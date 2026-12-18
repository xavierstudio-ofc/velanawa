// © 2026 Velanawa · Dibuat oleh Xavier · MIT License · VLNW-XVR-20261214

import { spawn } from 'node:child_process';
import { StringDecoder } from 'node:string_decoder';

/**
 * Shared process runner untuk shell dan git tools.
 *
 * Menyediakan: spawn executable+args, timeout dengan kill tree, output budget,
 * cancellation via AbortSignal. Digunakan oleh run_shell dan git tools.
 */

/** Jeda setelah proses `exit` bila pipe anak masih terbuka (mis. proses latar). */
const CLOSE_GRACE_MS = 100;

export interface ProcessRunnerOptions {
  /** Executable yang akan dijalankan (nama dari PATH atau path absolut). */
  readonly executable: string;
  /** Arguments terpisah (tanpa shell). */
  readonly args: readonly string[];
  /** Working directory (kanonik, sudah divalidasi di dalam workspace). */
  readonly cwd: string;
  /** Environment allowlist yang sudah difilter. */
  readonly env: Readonly<Record<string, string>>;
  /** Timeout dalam milidetik. */
  readonly timeoutMs: number;
  /** Maksimum byte output (stdout + stderr gabungan). */
  readonly maxOutputBytes: number;
  /** Signal pembatalan dari parent. */
  readonly signal: AbortSignal;
  /**
   * Potongan output apa adanya saat proses berjalan.
   *
   * Hanya dipanggil untuk byte yang masuk budget dan sudah didekode utuh;
   * pemanggil yang bertanggung jawab menyanitasi teks sebelum ditampilkan.
   */
  readonly onStream?:
    ((chunk: { readonly stream: 'stdout' | 'stderr'; readonly text: string }) => void) | undefined;
}

/** Hasil eksekusi proses. */
export interface ProcessRunnerResult {
  /** Exit code (null bila dihentikan via signal). */
  readonly code: number | null;
  /** Signal yang menghentikan proses (SIGKILL, SIGTERM, dll.). */
  readonly signal: NodeJS.Signals | null;
  /** True bila timeout tercapai dan proses dihentikan. */
  readonly timedOut: boolean;
  /** True bila dibatalkan via AbortSignal sebelum/saat berhenti. */
  readonly cancelled: boolean;
  /** Stdout yang tertangkap (sudah dipotong ke maxOutputBytes). */
  readonly stdout: string;
  /** Stderr yang tertangkap (sudah dipotong ke maxOutputBytes). */
  readonly stderr: string;
  /** True bila stdout melebihi budget output dan dipotong. */
  readonly stdoutTruncated: boolean;
  /** True bila stderr melebihi budget output dan dipotong. */
  readonly stderrTruncated: boolean;
  /** True bila stdout atau stderr terpotong. */
  readonly truncated: boolean;
  /** Durasi eksekusi dalam milidetik. */
  readonly durationMs: number;
}

interface Captured {
  text: string;
  bytes: number;
  truncated: boolean;
  readonly decoder: StringDecoder;
}

interface OutputBudget {
  remaining: number;
}

function capture(): Captured {
  return { text: '', bytes: 0, truncated: false, decoder: new StringDecoder('utf8') };
}

function append(captured: Captured, chunk: Buffer, budget: OutputBudget): string {
  if (captured.truncated) {
    return '';
  }

  const remaining = budget.remaining;

  if (chunk.byteLength <= remaining) {
    const text = captured.decoder.write(chunk);
    captured.text += text;
    captured.bytes += chunk.byteLength;
    budget.remaining -= chunk.byteLength;
    return text;
  }

  let text = '';

  if (remaining > 0) {
    // StringDecoder hanya mengeluarkan karakter UTF-8 lengkap; byte setengah
    // karakter di ujung slice ditahan decoder dan tidak ikut ditulis.
    const slice = chunk.subarray(0, remaining);
    text = captured.decoder.write(slice);
    captured.text += text;
    captured.bytes += remaining;
    budget.remaining = 0;
  }

  captured.truncated = true;
  return text;
}

/**
 * Mengambil teks akhir satu stream.
 *
 * Saat output dipotong, sisa byte setengah karakter sengaja tidak di-flush
 * agar tidak muncul karakter pengganti U+FFFD palsu.
 */
function finishCapture(captured: Captured): string {
  return captured.truncated ? captured.text : `${captured.text}${captured.decoder.end()}`;
}

function killTree(child: ReturnType<typeof spawn>): void {
  if (child.pid === undefined || child.killed) {
    return;
  }

  if (process.platform === 'win32') {
    const killer = spawn('taskkill', ['/pid', String(child.pid), '/T', '/F'], {
      windowsHide: true,
      stdio: 'ignore',
    });
    killer.on('error', () => undefined);
    child.kill();
    return;
  }

  try {
    process.kill(-child.pid, 'SIGKILL');
  } catch {
    child.kill('SIGKILL');
  }
}

/**
 * Menjalankan proses dengan batas timeout, output, dan pembatalan.
 *
 * Mengembalikan hasil terstruktur; tidak melempar kecuali error spawn fundamental.
 */
export async function runProcess(options: ProcessRunnerOptions): Promise<ProcessRunnerResult> {
  return new Promise<ProcessRunnerResult>((resolve, reject) => {
    const started = performance.now();
    const stdout = capture();
    const stderr = capture();
    const budget: OutputBudget = { remaining: options.maxOutputBytes };
    let timedOut = false;
    let cancelled = false;
    let settled = false;

    if (options.signal.aborted) {
      resolve({
        code: null,
        signal: null,
        timedOut: false,
        cancelled: true,
        stdout: '',
        stderr: '',
        stdoutTruncated: false,
        stderrTruncated: false,
        truncated: false,
        durationMs: 0,
      });
      return;
    }

    const child = spawn(options.executable, [...options.args], {
      cwd: options.cwd,
      env: { ...options.env },
      shell: false,
      windowsHide: true,
      stdio: ['ignore', 'pipe', 'pipe'],
      ...(process.platform === 'win32' ? {} : { detached: true }),
    });

    const terminate = (): void => {
      killTree(child);
    };

    const onAbort = (): void => {
      cancelled = true;
      terminate();
    };

    if (options.signal.aborted) {
      onAbort();
    } else {
      options.signal.addEventListener('abort', onAbort, { once: true });
    }

    const timer = setTimeout(() => {
      timedOut = true;
      terminate();
    }, options.timeoutMs);

    let closeGrace: NodeJS.Timeout | undefined;

    const buildResult = (
      code: number | null,
      signal: NodeJS.Signals | null,
    ): ProcessRunnerResult => ({
      code,
      signal,
      timedOut,
      cancelled,
      stdout: finishCapture(stdout),
      stderr: finishCapture(stderr),
      stdoutTruncated: stdout.truncated,
      stderrTruncated: stderr.truncated,
      truncated: stdout.truncated || stderr.truncated,
      durationMs: Math.round(performance.now() - started),
    });

    const finish = (result: ProcessRunnerResult): void => {
      if (settled) {
        return;
      }

      settled = true;
      clearTimeout(timer);
      clearTimeout(closeGrace);
      options.signal.removeEventListener('abort', onAbort);
      resolve(result);
    };

    child.stdout?.on('data', (chunk: Buffer) => {
      const text = append(stdout, chunk, budget);
      if (text.length > 0) {
        options.onStream?.({ stream: 'stdout', text });
      }
    });

    child.stderr?.on('data', (chunk: Buffer) => {
      const text = append(stderr, chunk, budget);
      if (text.length > 0) {
        options.onStream?.({ stream: 'stderr', text });
      }
    });

    child.on('error', (error) => {
      if (settled) {
        return;
      }

      settled = true;
      clearTimeout(timer);
      clearTimeout(closeGrace);
      options.signal.removeEventListener('abort', onAbort);
      reject(error);
    });

    // Proses bisa `exit` sementara pipe stdout/stderr masih dipegang anak
    // proses lain; `close` tidak akan pernah datang. Setelah jeda singkat,
    // tutup pipe dan selesaikan dengan output yang sudah terkumpul.
    child.on('exit', (code, signal) => {
      if (settled) {
        return;
      }

      closeGrace = setTimeout(() => {
        child.stdout?.destroy();
        child.stderr?.destroy();
        finish(buildResult(code, signal));
      }, CLOSE_GRACE_MS);
    });

    child.on('close', (code, signal) => {
      finish(buildResult(code, signal));
    });
  });
}
