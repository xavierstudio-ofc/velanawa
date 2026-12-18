// © 2026 Velanawa · Dibuat oleh Xavier · All Rights Reserved · VLNW-XVR-20261214

import { truncateUtf8 } from '../shared/bytes.js';
import { truncate } from '../provider/redact.js';
import type { PolicyEngine } from './policy.js';
import { parseToolCallArguments, validateToolInput } from './tool-call.js';
import type { ToolRegistry } from './tools.js';
import type {
  AgentBudget,
  ApprovalHandler,
  ApprovalRequest,
  ToolCallRequest,
  ToolDefinition,
  ToolErrorInfo,
  ToolFailureCode,
  ToolResult,
} from './types.js';

export { truncateUtf8 } from '../shared/bytes.js';

class ToolAbortedError extends Error {
  constructor() {
    super('Eksekusi dibatalkan');
    this.name = 'ToolAbortedError';
  }
}

function raceAbort<T>(promise: Promise<T>, signal: AbortSignal): Promise<T> {
  if (signal.aborted) {
    return Promise.reject(new ToolAbortedError());
  }

  return new Promise<T>((resolve, reject) => {
    const onAbort = (): void => {
      reject(new ToolAbortedError());
    };

    signal.addEventListener('abort', onAbort, { once: true });
    promise.then(
      (value) => {
        signal.removeEventListener('abort', onAbort);
        resolve(value);
      },
      (error: unknown) => {
        signal.removeEventListener('abort', onAbort);
        reject(error instanceof Error ? error : new Error(String(error)));
      },
    );
  });
}

/**
 * Memotong teks berdasarkan byte UTF-8 tanpa memecah karakter multibyte.
 */
function safeMessage(error: unknown): string {
  if (error instanceof Error && error.message.trim().length > 0) {
    return truncate(error.message, 300);
  }

  return 'Tool gagal tanpa pesan error.';
}

export interface ToolCoordinatorOptions {
  readonly tools: ToolRegistry;
  readonly policy: PolicyEngine;
  readonly budget: AgentBudget;
  readonly workspace: string;
  readonly approve?: ApprovalHandler | undefined;
}

/**
 * Satu-satunya jalan eksekusi tool.
 *
 * Urutan: parse argumen → validasi schema → evaluasi policy → approval →
 * eksekusi dengan timeout/abort → batasi output. Argumen rusak atau tidak valid
 * tidak pernah sampai ke `execute`.
 */
export class ToolCoordinator {
  readonly #tools: ToolRegistry;
  readonly #policy: PolicyEngine;
  readonly #budget: AgentBudget;
  readonly #workspace: string;
  readonly #approve: ApprovalHandler | undefined;

  constructor(options: ToolCoordinatorOptions) {
    this.#tools = options.tools;
    this.#policy = options.policy;
    this.#budget = options.budget;
    this.#workspace = options.workspace;
    this.#approve = options.approve;
  }

  async execute(call: ToolCallRequest, signal: AbortSignal): Promise<ToolResult> {
    const started = performance.now();

    if (signal.aborted) {
      return this.#failure(call, 'cancelled', 'Run dibatalkan sebelum tool dijalankan.', started);
    }

    const tool = this.#tools.get(call.name);
    if (tool === undefined) {
      return this.#failure(
        call,
        'unknown_tool',
        `Tool "${call.name}" tidak terdaftar dan tidak dijalankan.`,
        started,
      );
    }

    const parsed = parseToolCallArguments(call.arguments);
    if (!parsed.ok) {
      return this.#failure(
        call,
        'malformed_arguments',
        `Argumen tool tidak dieksekusi: ${parsed.reason}.`,
        started,
      );
    }

    const input = Object.freeze({ ...parsed.value });
    const issues = validateToolInput(tool.inputSchema, input);
    if (issues.length > 0) {
      return this.#failure(
        call,
        'invalid_arguments',
        `Argumen tool tidak dieksekusi: ${issues.join('; ')}.`,
        started,
      );
    }

    const decision = this.#policy.evaluate(tool);
    if (decision.action === 'deny') {
      return this.#failure(call, 'policy_denied', `Tool ditolak: ${decision.reason}.`, started);
    }

    if (decision.action === 'ask') {
      const approved = await this.#requestApproval(call, tool, input, signal);

      // Abort saat menunggu approval bukan penolakan pengguna; laporkan
      // sebagai cancelled agar loop berhenti dengan alasan yang benar.
      if (signal.aborted) {
        return this.#failure(
          call,
          'cancelled',
          'Run dibatalkan saat menunggu persetujuan; tool tidak dijalankan.',
          started,
        );
      }

      if (approved === undefined) {
        return this.#failure(
          call,
          'policy_denied',
          'Persetujuan diperlukan tetapi tidak ada approval handler; tool tidak dijalankan.',
          started,
        );
      }

      if (!approved) {
        return this.#failure(call, 'approval_denied', 'Pengguna menolak eksekusi tool.', started);
      }
    }

    const controller = new AbortController();
    let timedOut = false;

    const onParentAbort = (): void => {
      controller.abort();
    };

    if (signal.aborted) {
      controller.abort();
    } else {
      signal.addEventListener('abort', onParentAbort, { once: true });
    }

    const timeoutMs = tool.timeoutMs ?? this.#budget.toolTimeoutMs;
    const timer = setTimeout(() => {
      timedOut = true;
      controller.abort();
    }, timeoutMs);

    try {
      const outcome = await raceAbort(
        tool.execute(input, {
          workspace: this.#workspace,
          signal: controller.signal,
          budget: this.#budget,
        }),
        controller.signal,
      );

      const limited = truncateUtf8(outcome.output, this.#budget.toolOutputBytes);
      const isError = outcome.isError === true;

      return {
        callId: call.id,
        name: call.name,
        ok: !isError,
        output: limited.text,
        durationMs: Math.round(performance.now() - started),
        truncated: limited.truncated,
        ...(isError
          ? { error: { code: 'tool_failed', message: 'Tool melaporkan kegagalan.' } }
          : {}),
      };
    } catch (error) {
      if (timedOut) {
        return this.#failure(
          call,
          'timeout',
          `Tool melebihi batas waktu ${timeoutMs} ms; proses mungkin masih berjalan bila tool tidak mendukung pembatalan.`,
          started,
        );
      }

      if (controller.signal.aborted) {
        return this.#failure(call, 'cancelled', 'Eksekusi tool dibatalkan.', started);
      }

      return this.#failure(call, 'tool_failed', safeMessage(error), started);
    } finally {
      clearTimeout(timer);
      signal.removeEventListener('abort', onParentAbort);
      controller.abort();
    }
  }

  /**
   * Menjalankan approval handler.
   *
   * `undefined` berarti tidak ada handler (fail closed). Error handler juga
   * diperlakukan sebagai penolakan agar kegagalan UI tidak membuka akses.
   */
  async #requestApproval(
    call: ToolCallRequest,
    tool: Pick<ToolDefinition, 'name' | 'description' | 'permission'>,
    input: Readonly<Record<string, unknown>>,
    signal: AbortSignal,
  ): Promise<boolean | undefined> {
    if (this.#approve === undefined) {
      return undefined;
    }

    const request: ApprovalRequest = {
      toolName: call.name,
      permission: tool.permission,
      description: tool.description,
      input,
    };

    try {
      return await raceAbort(Promise.resolve(this.#approve(request)), signal);
    } catch {
      return false;
    }
  }

  #failure(
    call: ToolCallRequest,
    code: ToolFailureCode,
    message: string,
    started: number,
  ): ToolResult {
    const error: ToolErrorInfo = { code, message };
    return {
      callId: call.id,
      name: call.name,
      ok: false,
      output: '',
      durationMs: Math.round(performance.now() - started),
      truncated: false,
      error,
    };
  }
}
