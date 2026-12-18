// © 2026 Velanawa · Dibuat oleh Xavier · All Rights Reserved · VLNW-XVR-20261214

import type { NormalizedTool, StopReason } from '../provider/types.js';

/** Permission class yang menentukan kebijakan default sebuah tool. */
export const TOOL_PERMISSIONS = [
  'read',
  'create',
  'edit',
  'delete',
  'shell',
  'network',
  'git-read',
  'git-write',
  'external',
  'secret',
] as const;

export type ToolPermission = (typeof TOOL_PERMISSIONS)[number];

/** Keputusan policy engine. */
export type PolicyAction = 'allow' | 'ask' | 'deny';

export interface PolicyDecision {
  readonly action: PolicyAction;
  readonly reason: string;
}

/** Budget runtime; semua nilai positif dan dibatasi agar tidak membuka DoS. */
export interface AgentBudget {
  /** Jumlah maksimum turn model dalam satu run. */
  readonly maxIterations: number;
  /** Jumlah maksimum tool call yang dieksekusi dalam satu turn model. */
  readonly maxToolCallsPerTurn: number;
  /** Batas waktu total satu run (termasuk semua tool). */
  readonly turnTimeoutMs: number;
  /** Batas waktu satu eksekusi tool. */
  readonly toolTimeoutMs: number;
  /** Batas byte output satu tool sebelum dipotong. */
  readonly toolOutputBytes: number;
  /** Error berurutan sebelum run dihentikan. */
  readonly maxConsecutiveErrors: number;
  /** Percobaan ulang provider (0 berarti tanpa retry). */
  readonly maxRetries: number;
  /** Jeda dasar backoff retry. */
  readonly retryBaseDelayMs: number;
  /** Pemanggilan tool identik berurutan sebelum dianggap loop. */
  readonly maxIdenticalToolCalls: number;
}

export const DEFAULT_AGENT_BUDGET: AgentBudget = Object.freeze({
  maxIterations: 8,
  maxToolCallsPerTurn: 16,
  turnTimeoutMs: 120_000,
  toolTimeoutMs: 30_000,
  toolOutputBytes: 32 * 1024,
  maxConsecutiveErrors: 3,
  maxRetries: 2,
  retryBaseDelayMs: 250,
  maxIdenticalToolCalls: 3,
});

/** Alasan agent berhenti; dipakai UI dan audit. */
export type AgentStopReason =
  | 'completed'
  | 'cancelled'
  | 'timeout'
  | 'iteration_budget'
  | 'tool_budget'
  | 'consecutive_errors'
  | 'policy_denied'
  | 'repeated_tool_call'
  | 'provider_error';

/** Kode kegagalan tool yang stabil. */
export type ToolFailureCode =
  | 'unknown_tool'
  | 'malformed_arguments'
  | 'invalid_arguments'
  | 'policy_denied'
  | 'approval_denied'
  | 'tool_failed'
  | 'timeout'
  | 'cancelled'
  | 'output_too_large';

export interface ToolErrorInfo {
  readonly code: ToolFailureCode;
  readonly message: string;
}

/** Permintaan tool mentah dari model; argumen belum dipercaya. */
export interface ToolCallRequest {
  readonly id: string;
  readonly name: string;
  /** JSON mentah; parser coordinator yang memutuskan valid atau tidak. */
  readonly arguments: string;
}

/** Hasil eksekusi tool yang selalu aman dikirim kembali ke model. */
export interface ToolResult {
  readonly callId: string;
  readonly name: string;
  readonly ok: boolean;
  readonly output: string;
  readonly durationMs: number;
  readonly truncated: boolean;
  readonly error?: ToolErrorInfo | undefined;
}

/** Konteks yang diberikan ke implementasi tool. */
export interface ToolExecutionContext {
  readonly workspace: string;
  readonly signal: AbortSignal;
  readonly budget: AgentBudget;
}

export interface ToolExecutionOutcome {
  readonly output: string;
  /** `true` bila tool melaporkan kegagalan yang terlihat oleh model. */
  readonly isError?: boolean | undefined;
}

/** Kontrak tool; semua eksekusi wajib lewat coordinator. */
export interface ToolDefinition {
  readonly name: string;
  readonly description: string;
  readonly inputSchema: Readonly<Record<string, unknown>>;
  readonly permission: ToolPermission;
  readonly timeoutMs?: number | undefined;
  execute(
    input: Readonly<Record<string, unknown>>,
    context: ToolExecutionContext,
  ): Promise<ToolExecutionOutcome>;
}

/** Permintaan approval; harus spesifik pada aksi yang akan dijalankan. */
export interface ApprovalRequest {
  readonly toolName: string;
  readonly permission: ToolPermission;
  readonly description: string;
  readonly input: Readonly<Record<string, unknown>>;
}

/** Handler approval; `false` berarti pengguna menolak. */
export type ApprovalHandler = (request: ApprovalRequest) => boolean | Promise<boolean>;

/** Event runtime yang dikonsumsi UI. */
export type AgentEvent =
  | { readonly type: 'turn_start'; readonly iteration: number }
  | { readonly type: 'text_delta'; readonly text: string }
  | { readonly type: 'tool_call_start'; readonly id: string; readonly name: string }
  | {
      readonly type: 'tool_call';
      readonly id: string;
      readonly name: string;
      readonly arguments: string;
    }
  | { readonly type: 'tool_result'; readonly result: ToolResult }
  | {
      readonly type: 'notice';
      readonly level: 'info' | 'warning';
      readonly message: string;
    }
  | {
      readonly type: 'usage';
      readonly inputTokens?: number | undefined;
      readonly outputTokens?: number | undefined;
    }
  | {
      readonly type: 'completed';
      readonly stopReason: AgentStopReason;
      readonly iterations: number;
      readonly text: string;
      readonly finishReason: StopReason;
      readonly inputTokens?: number | undefined;
      readonly outputTokens?: number | undefined;
      readonly error?: { readonly category: string; readonly message: string } | undefined;
    };

/** Skema tool dalam bentuk yang dikirim ke provider. */
export type AgentToolSchema = NormalizedTool;
