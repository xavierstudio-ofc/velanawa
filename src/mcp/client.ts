// © 2026 Velanawa · Dibuat oleh Xavier · All Rights Reserved · VLNW-XVR-20261214

import { spawn, type ChildProcessWithoutNullStreams } from 'node:child_process';
import { StringDecoder } from 'node:string_decoder';

import { redact, truncate } from '../provider/redact.js';
import { sanitizeTerminal } from '../shared/terminal.js';
import {
  describeRejectedTool,
  formatToolCallResult,
  isRecord,
  parseDiscoveredTool,
  parseInitializeResult,
  parseToolsListPage,
  serverSupportsTools,
} from './protocol.js';
import {
  MCP_CLIENT_INFO,
  MCP_PROTOCOL_VERSION,
  McpError,
  type McpDiscoveredTool,
  type McpInitializeResult,
  type McpRejectedTool,
  type McpServerConfig,
  type McpToolCallOutcome,
  type McpToolDiscovery,
} from './types.js';

/**
 * MCP client untuk transport stdio (spesifikasi MCP `2025-06-18`).
 *
 * Fitur:
 * - spawn server tanpa shell, environment allowlist + referensi `env:`;
 * - framing JSON-RPC 2.0 newline-delimited di stdin/stdout;
 * - handshake `initialize` → `notifications/initialized`;
 * - `tools/list` dengan pagination dan validasi schema;
 * - `tools/call` dengan timeout, pembatalan (`notifications/cancelled`),
 *   dan validasi hasil;
 * - `disconnect` graceful (tutup stdin → SIGTERM → kill tree).
 *
 * Yang belum didukung dan tidak diklaim: Streamable HTTP, HTTP+SSE lama,
 * resources/prompts/sampling/roots/elicitation, progress notification,
 * `notifications/tools/list_changed` dinamis, dan OAuth.
 */

const ENV_ALLOWLIST = [
  'PATH',
  'PATHEXT',
  'SystemRoot',
  'SYSTEMROOT',
  'SYSTEMDRIVE',
  'WINDIR',
  'COMSPEC',
  'TEMP',
  'TMP',
  'TMPDIR',
  'HOME',
  'USERPROFILE',
  'APPDATA',
  'LOCALAPPDATA',
  'LANG',
  'LC_ALL',
  'LC_CTYPE',
  'TZ',
  'TERM',
  'SHELL',
  'PWD',
  'NUMBER_OF_PROCESSORS',
  'PROCESSOR_ARCHITECTURE',
  'OS',
] as const;

const DEFAULT_MAX_MESSAGE_BYTES = 4 * 1024 * 1024;
const DEFAULT_STDERR_LIMIT_BYTES = 8 * 1024;
const DEFAULT_SHUTDOWN_GRACE_MS = 400;
const MAX_TOOLS = 128;
const MAX_PAGES = 20;

type ClientState = 'idle' | 'connecting' | 'ready' | 'closing' | 'closed';

interface PendingRequest {
  readonly resolve: (value: unknown) => void;
  readonly reject: (error: McpError) => void;
}

function isInactive(state: ClientState): boolean {
  return state === 'closed' || state === 'closing';
}

export interface McpStdioClientOptions {
  readonly server: McpServerConfig;
  readonly workspace: string;
  /** Environment sumber untuk referensi `env:`; default `process.env`. */
  readonly env?: Readonly<Record<string, string | undefined>> | undefined;
  readonly maxMessageBytes?: number | undefined;
  readonly stderrLimitBytes?: number | undefined;
  readonly shutdownGraceMs?: number | undefined;
}

export interface BuildMcpEnvResult {
  readonly env: Record<string, string>;
  /** Nilai yang perlu di-redaksi dari output/error (berasal dari referensi env). */
  readonly secrets: string[];
}

const ENV_REF_PATTERN = /^env:([A-Za-z_][A-Za-z0-9_]*)$/;

/** Menyusun environment proses server: allowlist + referensi env yang di-resolve. */
export function buildMcpServerEnv(
  source: Readonly<Record<string, string | undefined>>,
  refs: Readonly<Record<string, string>>,
): BuildMcpEnvResult {
  const env: Record<string, string> = {};

  for (const name of ENV_ALLOWLIST) {
    const value = source[name];
    if (value !== undefined && value.length > 0) {
      env[name] = value;
    }
  }

  const secrets: string[] = [];

  for (const [key, ref] of Object.entries(refs)) {
    const match = ENV_REF_PATTERN.exec(ref);
    if (match === null) {
      throw new McpError(
        `Referensi environment untuk "${key}" harus berformat env:NAMA_VARIABEL.`,
        'ERR_MCP_ENV_INVALID',
      );
    }

    const sourceName = match[1] ?? '';
    const value = source[sourceName]?.trim();
    if (value === undefined || value.length === 0) {
      throw new McpError(
        `Variabel environment ${sourceName} untuk server MCP belum diset.`,
        'ERR_MCP_ENV_MISSING',
      );
    }

    if (value.includes('\u0000')) {
      throw new McpError(
        `Nilai environment ${sourceName} mengandung karakter NUL dan ditolak.`,
        'ERR_MCP_ENV_INVALID',
      );
    }

    env[key] = value;
    if (value.length >= 4) {
      secrets.push(value);
    }
  }

  return { env, secrets };
}

function killTree(child: ChildProcessWithoutNullStreams): void {
  if (child.pid === undefined || child.killed) {
    return;
  }

  if (process.platform === 'win32') {
    const killer = spawn('taskkill', ['/pid', String(child.pid), '/T', '/F'], {
      windowsHide: true,
      stdio: 'ignore',
    });
    killer.on('error', () => undefined);
    try {
      child.kill();
    } catch {
      // Proses mungkin sudah berhenti.
    }
    return;
  }

  try {
    process.kill(-child.pid, 'SIGKILL');
  } catch {
    try {
      child.kill('SIGKILL');
    } catch {
      // Proses mungkin sudah berhenti.
    }
  }
}

function errorMessage(error: unknown): string {
  return error instanceof Error ? error.message : String(error);
}

/**
 * Satu koneksi ke server MCP via stdio.
 *
 * Satu instance hanya untuk satu server; `disconnect()` wajib dipanggil agar
 * proses anak tidak tertinggal.
 */
export class McpStdioClient {
  readonly #server: McpServerConfig;
  readonly #workspace: string;
  readonly #sourceEnv: Readonly<Record<string, string | undefined>>;
  readonly #maxMessageBytes: number;
  readonly #stderrLimitChars: number;
  readonly #shutdownGraceMs: number;

  #state: ClientState = 'idle';
  #child: ChildProcessWithoutNullStreams | undefined;
  #exited = false;
  #exitPromise: Promise<void> = Promise.resolve();
  #nextId = 1;
  readonly #pending = new Map<number, PendingRequest>();
  #init: McpInitializeResult | undefined;
  #secrets: string[] = [];
  #stdoutBuffer = '';
  readonly #stdoutDecoder = new StringDecoder('utf8');
  #stderrBuffer = '';
  readonly #stderrDecoder = new StringDecoder('utf8');

  constructor(options: McpStdioClientOptions) {
    this.#server = options.server;
    this.#workspace = options.workspace;
    this.#sourceEnv = options.env ?? process.env;
    this.#maxMessageBytes = options.maxMessageBytes ?? DEFAULT_MAX_MESSAGE_BYTES;
    this.#stderrLimitChars = Math.max(256, options.stderrLimitBytes ?? DEFAULT_STDERR_LIMIT_BYTES);
    this.#shutdownGraceMs = options.shutdownGraceMs ?? DEFAULT_SHUTDOWN_GRACE_MS;
  }

  get connected(): boolean {
    return this.#state === 'ready';
  }

  get serverInfo(): McpInitializeResult | undefined {
    return this.#init;
  }

  /** PID proses server untuk diagnosa/test; `undefined` bila belum/tidak berjalan. */
  get pid(): number | undefined {
    return this.#child?.pid;
  }

  /** Ringkasan stderr terakhir (sudah disanitasi dan di-redaksi). */
  get stderrSummary(): string {
    return this.#stderrSummary();
  }

  /**
   * Menjalankan proses server dan melakukan handshake MCP.
   *
   * Melempar {@link McpError} bila spawn gagal, timeout, protokol/versi tidak
   * didukung, atau server berhenti sebelum selesai inisialisasi.
   */
  async connect(
    options: { readonly signal?: AbortSignal | undefined } = {},
  ): Promise<McpInitializeResult> {
    if (this.#state !== 'idle') {
      throw new McpError(
        `Client MCP untuk server "${this.#server.id}" sudah dipakai.`,
        'ERR_MCP_STATE',
      );
    }

    this.#state = 'connecting';

    try {
      if (options.signal?.aborted === true) {
        throw new McpError('Koneksi MCP dibatalkan sebelum dimulai.', 'ERR_MCP_CANCELLED');
      }

      const built = buildMcpServerEnv(this.#sourceEnv, this.#server.env);
      this.#secrets = built.secrets;
      await this.#startProcess(built.env);

      const raw = await this.#requestRaw(
        'initialize',
        {
          protocolVersion: MCP_PROTOCOL_VERSION,
          capabilities: {},
          clientInfo: MCP_CLIENT_INFO,
        },
        {
          timeoutMs: this.#server.timeoutMs,
          ...(options.signal === undefined ? {} : { signal: options.signal }),
          cancellable: false,
        },
      );

      const init = parseInitializeResult(raw);
      this.#init = init;

      if (this.#state !== 'connecting' || this.#exited) {
        throw new McpError(
          `Server MCP "${this.#server.id}" terputus saat inisialisasi.`,
          'ERR_MCP_DISCONNECTED',
        );
      }

      this.#sendNotification('notifications/initialized', undefined);
      this.#state = 'ready';
      return init;
    } catch (error) {
      await this.disconnect().catch(() => undefined);

      if (error instanceof McpError) {
        throw error;
      }

      throw new McpError(
        `Gagal menghubungkan server MCP "${this.#server.id}": ${truncate(redact(errorMessage(error), this.#secrets), 300)}`,
        'ERR_MCP_CONNECT_FAILED',
        { cause: error },
      );
    }
  }

  /**
   * Menemukan tool dari server (`tools/list`, mendukung pagination).
   *
   * Tool dengan schema tidak valid tidak menggagalkan seluruh discovery;
   * tool tersebut dilaporkan di `rejected`.
   */
  async listTools(
    options: { readonly signal?: AbortSignal | undefined } = {},
  ): Promise<McpToolDiscovery> {
    this.#ensureReady();

    if (this.#init === undefined || !serverSupportsTools(this.#init)) {
      throw new McpError(
        `Server MCP "${this.#server.id}" tidak menyatakan capability "tools".`,
        'ERR_MCP_CAPABILITY',
      );
    }

    const tools: McpDiscoveredTool[] = [];
    const rejected: McpRejectedTool[] = [];
    const seenCursors = new Set<string>();
    let cursor: string | undefined;

    for (let page = 0; page < MAX_PAGES; page += 1) {
      const raw = await this.#requestRaw('tools/list', cursor === undefined ? {} : { cursor }, {
        timeoutMs: this.#server.timeoutMs,
        ...(options.signal === undefined ? {} : { signal: options.signal }),
        cancellable: true,
      });

      const parsed = parseToolsListPage(raw);

      for (const entry of parsed.tools) {
        let tool: McpDiscoveredTool;
        try {
          tool = parseDiscoveredTool(entry);
        } catch (error) {
          rejected.push({
            name: describeRejectedTool(entry),
            reason: error instanceof McpError ? error.message : 'tool tidak valid',
          });
          continue;
        }

        if (tools.some((existing) => existing.name === tool.name)) {
          rejected.push({ name: tool.name, reason: 'nama tool duplikat dari server' });
          continue;
        }

        if (tools.length >= MAX_TOOLS) {
          rejected.push({
            name: tool.name,
            reason: `batas jumlah tool (${MAX_TOOLS}) tercapai`,
          });
          continue;
        }

        tools.push(tool);
      }

      if (parsed.nextCursor === undefined) {
        return { tools, rejected };
      }

      if (seenCursors.has(parsed.nextCursor)) {
        throw new McpError('Pagination tools/list berulang (nextCursor sama).', 'ERR_MCP_PROTOCOL');
      }

      seenCursors.add(parsed.nextCursor);
      cursor = parsed.nextCursor;
    }

    throw new McpError(
      `Pagination tools/list melebihi batas ${MAX_PAGES} halaman.`,
      'ERR_MCP_PROTOCOL',
    );
  }

  /**
   * Memanggil tool MCP (`tools/call`).
   *
   * Timeout dan abort mengirim `notifications/cancelled` lalu menolak promise
   * dengan `ERR_MCP_CANCELLED`/`ERR_MCP_TIMEOUT`. Error JSON-RPC dilaporkan
   * sebagai `ERR_MCP_RPC`.
   */
  async callTool(
    name: string,
    args: Readonly<Record<string, unknown>>,
    options: {
      readonly signal?: AbortSignal | undefined;
      readonly timeoutMs?: number | undefined;
    } = {},
  ): Promise<McpToolCallOutcome> {
    this.#ensureReady();

    if (typeof name !== 'string' || name.length === 0) {
      throw new McpError('Nama tool MCP tidak valid.', 'ERR_MCP_TOOL_INVALID');
    }

    const timeoutMs = options.timeoutMs ?? this.#server.timeoutMs;
    if (!Number.isFinite(timeoutMs) || timeoutMs < 1) {
      throw new McpError('Timeout tool MCP tidak valid.', 'ERR_MCP_TIMEOUT');
    }

    let raw: unknown;
    try {
      raw = await this.#requestRaw(
        'tools/call',
        { name, arguments: { ...args } },
        {
          timeoutMs,
          ...(options.signal === undefined ? {} : { signal: options.signal }),
          cancellable: true,
        },
      );
    } catch (error) {
      if (error instanceof McpError) {
        throw error;
      }

      throw new McpError(
        `Panggilan tool MCP "${sanitizeTerminal(name)}" gagal: ${truncate(redact(errorMessage(error), this.#secrets), 300)}`,
        'ERR_MCP_CALL_FAILED',
        { cause: error },
      );
    }

    return formatToolCallResult(raw, this.#secrets);
  }

  /**
   * Memutus koneksi: tolak request tertunda, tutup stdin, tunggu exit,
   * lalu SIGTERM dan kill tree bila server tidak berhenti.
   */
  async disconnect(): Promise<void> {
    if (this.#state === 'idle') {
      this.#state = 'closed';
      return;
    }

    if (this.#state === 'closed') {
      // Koneksi bisa sudah ditutup karena crash/pelanggaran protokol; tetap
      // pastikan proses anak benar-benar berhenti sebelum promise selesai.
      await this.#terminateChild();
      return;
    }

    this.#state = 'closing';
    this.#failAll(
      new McpError(`Koneksi ke server MCP "${this.#server.id}" ditutup.`, 'ERR_MCP_DISCONNECTED'),
    );
    await this.#terminateChild();
    this.#state = 'closed';
  }

  async #terminateChild(): Promise<void> {
    const child = this.#child;
    if (child === undefined || this.#exited || child.pid === undefined) {
      return;
    }

    try {
      child.stdin.end();
    } catch {
      // Stream mungkin sudah tertutup.
    }

    if (await this.#waitForExit(this.#shutdownGraceMs)) {
      return;
    }

    try {
      child.kill('SIGTERM');
    } catch {
      // Proses mungkin sudah berhenti.
    }

    if (await this.#waitForExit(this.#shutdownGraceMs)) {
      return;
    }

    killTree(child);
    await this.#waitForExit(this.#shutdownGraceMs);
  }

  #ensureReady(): void {
    if (this.#state !== 'ready' || this.#init === undefined || this.#exited) {
      throw new McpError(
        `Server MCP "${this.#server.id}" tidak terhubung.`,
        'ERR_MCP_DISCONNECTED',
      );
    }
  }

  async #startProcess(env: Record<string, string>): Promise<void> {
    let child: ChildProcessWithoutNullStreams;
    try {
      child = spawn(this.#server.command, [...this.#server.args], {
        cwd: this.#workspace,
        env,
        shell: false,
        windowsHide: true,
        stdio: ['pipe', 'pipe', 'pipe'],
        ...(process.platform === 'win32' ? {} : { detached: true }),
      });
    } catch (error) {
      throw new McpError(
        `Server MCP "${this.#server.id}" gagal dijalankan (${sanitizeTerminal(this.#server.command)}): ${truncate(redact(errorMessage(error), this.#secrets), 300)}`,
        'ERR_MCP_SPAWN',
        { cause: error },
      );
    }

    this.#child = child;
    this.#exited = false;
    this.#exitPromise = new Promise<void>((resolve) => {
      child.once('exit', () => {
        resolve();
      });
    });

    const spawned = new Promise<void>((resolve, reject) => {
      child.once('spawn', () => {
        resolve();
      });
      child.once('error', (error) => {
        reject(
          new McpError(
            `Server MCP "${this.#server.id}" gagal dijalankan (${sanitizeTerminal(this.#server.command)}): ${truncate(redact(error.message, this.#secrets), 300)}`,
            'ERR_MCP_SPAWN',
            { cause: error },
          ),
        );
      });
    });

    child.stdout.on('data', (chunk: Buffer) => {
      this.#onStdout(chunk);
    });
    child.stderr.on('data', (chunk: Buffer) => {
      this.#onStderr(chunk);
    });
    child.stdin.on('error', () => {
      // EPIPE saat server berhenti ditangani lewat event exit/error.
    });
    child.on('error', (error) => {
      this.#exited = true;
      this.#failAll(
        new McpError(
          `Server MCP "${this.#server.id}" mengalami error proses: ${truncate(redact(error.message, this.#secrets), 300)}`,
          'ERR_MCP_DISCONNECTED',
          { cause: error },
        ),
      );
      if (this.#state !== 'closing' && this.#state !== 'closed') {
        this.#state = 'closed';
      }
    });
    child.on('exit', (code, signal) => {
      this.#onExit(code, signal);
    });

    await spawned;
  }

  #onStdout(chunk: Buffer): void {
    if (isInactive(this.#state)) {
      return;
    }

    this.#stdoutBuffer += this.#stdoutDecoder.write(chunk);

    for (;;) {
      const newline = this.#stdoutBuffer.indexOf('\n');
      if (newline < 0) {
        break;
      }

      const line = this.#stdoutBuffer.slice(0, newline).replace(/\r$/, '');
      this.#stdoutBuffer = this.#stdoutBuffer.slice(newline + 1);

      if (line.trim().length === 0) {
        continue;
      }

      if (Buffer.byteLength(line, 'utf8') > this.#maxMessageBytes) {
        this.#protocolFailure(`baris pesan melebihi ${this.#maxMessageBytes} byte`);
        return;
      }

      this.#onLine(line);
      if (isInactive(this.#state)) {
        return;
      }
    }

    if (this.#stdoutBuffer.length > this.#maxMessageBytes) {
      this.#protocolFailure(`pesan tanpa newline melebihi ${this.#maxMessageBytes} byte`);
    }
  }

  #onStderr(chunk: Buffer): void {
    this.#stderrBuffer += this.#stderrDecoder.write(chunk);
    if (this.#stderrBuffer.length > this.#stderrLimitChars) {
      this.#stderrBuffer = this.#stderrBuffer.slice(-this.#stderrLimitChars);
    }
  }

  #onLine(line: string): void {
    let parsed: unknown;
    try {
      parsed = JSON.parse(line) as unknown;
    } catch {
      this.#protocolFailure('server menulis JSON tidak valid ke stdout');
      return;
    }

    if (!isRecord(parsed) || parsed.jsonrpc !== '2.0') {
      this.#protocolFailure('pesan bukan JSON-RPC 2.0');
      return;
    }

    const method = parsed.method;
    const id = parsed.id;

    if (typeof method === 'string') {
      if (id === undefined) {
        // Notification server (mis. notifications/tools/list_changed) diabaikan;
        // daftar tool dibaca ulang hanya saat koneksi/inspeksi eksplisit.
        return;
      }

      if (typeof id !== 'number' && typeof id !== 'string') {
        this.#protocolFailure('id permintaan server tidak valid');
        return;
      }

      if (method === 'ping') {
        this.#writeMessageSafe({ jsonrpc: '2.0', id, result: {} });
      } else {
        this.#writeMessageSafe({
          jsonrpc: '2.0',
          id,
          error: { code: -32601, message: 'Method not found' },
        });
      }
      return;
    }

    if (typeof id !== 'number') {
      // Respons dengan id yang tidak dikenal (atau id non-number) diabaikan.
      return;
    }

    const pending = this.#pending.get(id);
    if (pending === undefined) {
      return;
    }

    this.#pending.delete(id);

    if (isRecord(parsed.error)) {
      const rpcCode = typeof parsed.error.code === 'number' ? parsed.error.code : -32603;
      const rawMessage =
        typeof parsed.error.message === 'string' ? parsed.error.message : 'tanpa pesan error';
      const safeMessage = truncate(redact(sanitizeTerminal(rawMessage), this.#secrets), 300);
      pending.reject(
        new McpError(
          `Server MCP mengembalikan error JSON-RPC (kode ${rpcCode}): ${safeMessage}`,
          'ERR_MCP_RPC',
          { rpcCode },
        ),
      );
      return;
    }

    if ('result' in parsed) {
      pending.resolve(parsed.result);
      return;
    }

    pending.reject(
      new McpError('Respons JSON-RPC tidak memiliki result/error.', 'ERR_MCP_PROTOCOL'),
    );
  }

  #protocolFailure(reason: string): void {
    this.#failAll(new McpError(`Protokol MCP dilanggar: ${reason}.`, 'ERR_MCP_PROTOCOL'));
    this.#state = 'closed';
    if (this.#child !== undefined && !this.#exited) {
      killTree(this.#child);
    }
  }

  #onExit(code: number | null, signal: NodeJS.Signals | null): void {
    this.#exited = true;

    if (this.#state === 'closing' || this.#state === 'closed') {
      return;
    }

    const detail = this.#stderrSummary();
    const how = code === null ? `sinyal ${signal ?? 'tidak diketahui'}` : `kode ${String(code)}`;
    this.#failAll(
      new McpError(
        `Server MCP "${this.#server.id}" berhenti (${how})${detail === '' ? '' : `: ${detail}`}.`,
        'ERR_MCP_DISCONNECTED',
      ),
    );
    this.#state = 'closed';
  }

  #stderrSummary(): string {
    const collapsed = sanitizeTerminal(this.#stderrBuffer).replace(/\s+/g, ' ').trim();
    return truncate(redact(collapsed, this.#secrets), 300);
  }

  #failAll(error: McpError): void {
    const entries = [...this.#pending.values()];
    this.#pending.clear();
    for (const entry of entries) {
      entry.reject(error);
    }
  }

  #requestRaw(
    method: string,
    params: unknown,
    options: {
      readonly timeoutMs: number;
      readonly signal?: AbortSignal | undefined;
      readonly cancellable: boolean;
    },
  ): Promise<unknown> {
    return new Promise<unknown>((resolve, reject) => {
      if (this.#state !== 'connecting' && this.#state !== 'ready') {
        reject(
          new McpError(`Server MCP "${this.#server.id}" tidak terhubung.`, 'ERR_MCP_DISCONNECTED'),
        );
        return;
      }

      if (options.signal?.aborted === true) {
        reject(new McpError('Permintaan MCP dibatalkan.', 'ERR_MCP_CANCELLED'));
        return;
      }

      const id = this.#nextId;
      this.#nextId += 1;
      let settled = false;

      const settleOk = (value: unknown): void => {
        if (settled) {
          return;
        }
        settled = true;
        clearTimeout(timer);
        options.signal?.removeEventListener('abort', onAbort);
        this.#pending.delete(id);
        resolve(value);
      };

      const settleError = (error: McpError): void => {
        if (settled) {
          return;
        }
        settled = true;
        clearTimeout(timer);
        options.signal?.removeEventListener('abort', onAbort);
        this.#pending.delete(id);
        reject(error);
      };

      const onAbort = (): void => {
        settleError(new McpError('Permintaan MCP dibatalkan.', 'ERR_MCP_CANCELLED'));
        if (options.cancellable) {
          this.#sendNotification('notifications/cancelled', {
            requestId: id,
            reason: 'Dibatalkan oleh pengguna',
          });
        }
      };

      const timer = setTimeout(() => {
        settleError(
          new McpError(
            `Permintaan MCP "${sanitizeTerminal(method)}" melebihi batas waktu ${options.timeoutMs} ms.`,
            'ERR_MCP_TIMEOUT',
          ),
        );
        if (options.cancellable) {
          this.#sendNotification('notifications/cancelled', {
            requestId: id,
            reason: 'Timeout',
          });
        }
      }, options.timeoutMs);

      this.#pending.set(id, { resolve: settleOk, reject: settleError });
      options.signal?.addEventListener('abort', onAbort, { once: true });

      const message: Record<string, unknown> = { jsonrpc: '2.0', id, method };
      if (params !== undefined) {
        message.params = params;
      }

      try {
        this.#writeMessage(message);
      } catch (error) {
        settleError(
          error instanceof McpError
            ? error
            : new McpError('Gagal mengirim pesan ke server MCP.', 'ERR_MCP_DISCONNECTED', {
                cause: error,
              }),
        );
      }
    });
  }

  #sendNotification(method: string, params: unknown): void {
    const message: Record<string, unknown> = { jsonrpc: '2.0', method };
    if (params !== undefined) {
      message.params = params;
    }

    this.#writeMessageSafe(message);
  }

  #writeMessageSafe(message: Record<string, unknown>): void {
    try {
      this.#writeMessage(message);
    } catch {
      // Notifikasi fire-and-forget; kegagalan pipe ditangani lewat exit/error.
    }
  }

  #writeMessage(message: Record<string, unknown>): void {
    const child = this.#child;
    if (child === undefined || child.stdin.destroyed || child.stdin.writableEnded) {
      throw new McpError(
        `Server MCP "${this.#server.id}" tidak dapat menerima pesan (stdin tertutup).`,
        'ERR_MCP_DISCONNECTED',
      );
    }

    const line = `${JSON.stringify(message)}\n`;
    if (Buffer.byteLength(line, 'utf8') > this.#maxMessageBytes) {
      throw new McpError('Pesan keluar MCP melebihi batas ukuran.', 'ERR_MCP_MESSAGE_TOO_LARGE');
    }

    child.stdin.write(line, 'utf8');
  }

  async #waitForExit(timeoutMs: number): Promise<boolean> {
    if (this.#exited) {
      return true;
    }

    return new Promise<boolean>((resolve) => {
      let settled = false;
      const timer = setTimeout(() => {
        if (!settled) {
          settled = true;
          resolve(false);
        }
      }, timeoutMs);

      void this.#exitPromise.then(() => {
        if (!settled) {
          settled = true;
          clearTimeout(timer);
          resolve(true);
        }
      });
    });
  }
}
