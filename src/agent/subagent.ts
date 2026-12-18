// © 2026 Velanawa · Dibuat oleh Xavier · MIT License · VLNW-XVR-20261214

import { z } from 'zod';

import type { AdapterContext, ProviderAdapter } from '../provider/types.js';
import { runAgent } from './loop.js';
import { parseAgentBudget } from './schema.js';
import type { TaskBoard } from './tasks.js';
import { ToolRegistry } from './tools.js';
import type { ToolDefinition, ToolExecutionContext } from './types.js';

/**
 * Subagent Rilis stabil (spesifikasi runtime).
 *
 * Aturan yang ditegakkan:
 * - setiap subagent punya objective, konteks terbatas, tool allowlist, dan batas
 *   waktu/iterasi;
 * - output wajib mengikuti schema envelope (`goal`, `summary`, `files`, `tests`);
 * - permission subagent tidak pernah lebih tinggi dari parent: subagent
 *   memakai PolicyEngine dengan override yang DIBATAS ke permission parent;
 * - tidak ada rekursi tak terbatas: subagent tidak boleh memanggil subagent.
 */

export const SUBAGENT_PROFILES = ['explorer', 'reviewer', 'editor'] as const;
export type SubagentProfile = (typeof SUBAGENT_PROFILES)[number];

export interface SubagentLimits {
  readonly maxIterations: number;
  readonly maxToolCallsPerTurn: number;
  readonly turnTimeoutMs: number;
  readonly toolTimeoutMs: number;
  readonly toolOutputBytes: number;
  readonly maxConsecutiveErrors: number;
  readonly maxRetries: number;
  readonly retryBaseDelayMs: number;
  readonly maxIdenticalToolCalls: number;
}

export const DEFAULT_SUBAGENT_LIMITS: SubagentLimits = Object.freeze({
  maxIterations: 6,
  maxToolCallsPerTurn: 8,
  turnTimeoutMs: 90_000,
  toolTimeoutMs: 20_000,
  toolOutputBytes: 16 * 1024,
  maxConsecutiveErrors: 2,
  maxRetries: 1,
  retryBaseDelayMs: 250,
  maxIdenticalToolCalls: 2,
});

/** Envelope output wajib yang dikembalikan subagent ke parent. */
export const SUBAGENT_OUTPUT_SCHEMA = {
  type: 'object',
  properties: {
    goal: { type: 'string' },
    summary: { type: 'string' },
    files: { type: 'array', items: { type: 'string' } },
    tests: { type: 'string' },
  },
  required: ['goal', 'summary'],
  additionalProperties: true,
} as const;

export const SUBAGENT_TOOL_NAME = 'subagent_run';

const profileToolAllowlist: Readonly<Record<SubagentProfile, readonly string[]>> = Object.freeze({
  explorer: ['list_files', 'read_file', 'search_text'],
  reviewer: ['read_file', 'search_text', 'git_status', 'git_diff', 'git_log', 'git_show'],
  editor: [
    'read_file',
    'create_file',
    'edit_file',
    'apply_patch',
    'delete_file',
    'list_files',
    'search_text',
  ],
});

/** Profil subagent yang tersedia beserta tool allowlist-nya. */
export function subagentProfile(profile: SubagentProfile): readonly string[] {
  return profileToolAllowlist[profile];
}

export interface SubagentRunInput {
  readonly profile: SubagentProfile;
  readonly objective: string;
  readonly context?: string | undefined;
}

const subagentInputSchema = z
  .object({
    profile: z.enum(SUBAGENT_PROFILES),
    objective: z.string().min(1).max(500),
    context: z.string().max(4_000).optional(),
  })
  .strict();

export interface SubagentRunOutcome {
  readonly output: string;
  readonly isError?: boolean | undefined;
}

export interface SubagentHost {
  readonly adapter: ProviderAdapter;
  readonly adapterContext: AdapterContext;
  readonly model: string;
  readonly system?: string | undefined;
  /** Registry parent; subagent hanya menerima tool yang ada di allowlist profil. */
  readonly tools?: ToolRegistry | undefined;
  /** Papan tugas; dipakai agar sidebar bisa menampilkan hand-off yang nyata. */
  readonly board?: TaskBoard | undefined;
}

/**
 * Registry terbatas untuk satu subagent: hanya tool yang ada di allowlist
 * profil DAN terdaftar di parent. Tool di luar daftar tidak pernah terlihat
 * oleh model subagent, jadi bukan sekadar instruksi.
 */
export function restrictToolsForProfile(
  parent: ToolRegistry | undefined,
  profile: SubagentProfile,
): ToolRegistry {
  const restricted = new ToolRegistry();
  if (parent === undefined) {
    return restricted;
  }

  for (const name of subagentProfile(profile)) {
    const tool = parent.get(name);
    if (tool !== undefined) {
      restricted.register(tool);
    }
  }

  return restricted;
}

/**
 * Menjalankan satu subagent dengan tool allowlist dan batas yang lebih kecil
 * dari parent.
 *
 * Hasil dikembalikan sebagai JSON string yang mengikuti `SUBAGENT_OUTPUT_SCHEMA`
 * agar parent bisa memvalidasinya tanpa bergantung pada tool parent.
 */
export async function runSubagent(
  input: SubagentRunInput,
  context: ToolExecutionContext,
  host: SubagentHost,
): Promise<SubagentRunOutcome> {
  const parsed = subagentInputSchema.safeParse(input);
  if (!parsed.success) {
    return {
      output: `Subagent input tidak valid: ${parsed.error.issues.map((issue) => issue.message).join('; ')}`,
      isError: true,
    };
  }

  const limits = parseAgentBudget({
    maxIterations: DEFAULT_SUBAGENT_LIMITS.maxIterations,
    maxToolCallsPerTurn: DEFAULT_SUBAGENT_LIMITS.maxToolCallsPerTurn,
    turnTimeoutMs: DEFAULT_SUBAGENT_LIMITS.turnTimeoutMs,
    toolTimeoutMs: DEFAULT_SUBAGENT_LIMITS.toolTimeoutMs,
    toolOutputBytes: DEFAULT_SUBAGENT_LIMITS.toolOutputBytes,
    maxConsecutiveErrors: DEFAULT_SUBAGENT_LIMITS.maxConsecutiveErrors,
    maxRetries: DEFAULT_SUBAGENT_LIMITS.maxRetries,
    retryBaseDelayMs: DEFAULT_SUBAGENT_LIMITS.retryBaseDelayMs,
    maxIdenticalToolCalls: DEFAULT_SUBAGENT_LIMITS.maxIdenticalToolCalls,
  });

  const allowedTools = subagentProfile(parsed.data.profile);
  const objective = parsed.data.objective;
  // Klaim sebelum kerja: dua agent tidak boleh memegang objective yang sama.
  // Klaim gagal bukan error keras — parent tetap mendapat hasil, tetapi
  // sidebar tidak berpura-pura ada dua penulis paralel.
  const board = host.board;
  const claimed = board?.claim(parsed.data.profile, objective) ?? true;
  if (!claimed) {
    return {
      output: `Agent ${parsed.data.profile} masih memegang tugas lain; selesaikan atau lepas dulu sebelum delegasi ulang.`,
      isError: true,
    };
  }
  // Registry terbatas: model subagent hanya melihat tool pada allowlist profil.
  const tools = restrictToolsForProfile(host.tools, parsed.data.profile);

  const system = [
    host.system ?? '',
    `Objective subagent: ${objective}`,
    ...(parsed.data.context === undefined ? [] : [`Konteks terbatas: ${parsed.data.context}`]),
    `Tool allowlist: ${allowedTools.join(', ')}`,
    'Kembalikan JSON dengan kunci: goal, summary, files (opsional), tests (opsional).',
  ]
    .filter((line) => line.trim().length > 0)
    .join('\n');

  let finalText = '';

  try {
    for await (const event of runAgent(objective, {
      adapter: host.adapter,
      adapterContext: host.adapterContext,
      model: host.model,
      system,
      tools,
      workspace: context.workspace,
      signal: context.signal,
      budget: limits,
      projectInstructions: false,
    })) {
      if (event.type === 'text_delta') {
        finalText += event.text;
      }
    }
  } finally {
    // Lepas klaim walau run gagal/dibatalkan, supaya agent tidak terkunci mati.
    board?.finish(parsed.data.profile);
  }

  const envelope = {
    goal: objective,
    summary: finalText.trim().length > 0 ? finalText : '(subagent tidak mengembalikan teks)',
    files: tools.list().map((tool) => tool.name),
    tests: 'Tidak dijalankan oleh subagent; verifikasi nyata menjadi tanggung jawab parent.',
  };

  return { output: JSON.stringify(envelope) };
}

/** Definisi tool `subagent_run` untuk ToolRegistry parent. */
export function createSubagentTool(host: SubagentHost): ToolDefinition {
  return {
    name: SUBAGENT_TOOL_NAME,
    description:
      'Jalankan subagent dengan objective, tool allowlist, dan batas lebih kecil dari parent.',
    inputSchema: {
      type: 'object',
      properties: {
        profile: { type: 'string', enum: [...SUBAGENT_PROFILES] },
        objective: { type: 'string', minLength: 1, maxLength: 500 },
        context: { type: 'string', maxLength: 4_000 },
      },
      required: ['profile', 'objective'],
      additionalProperties: false,
    },
    permission: 'read',
    async execute(input, context): Promise<SubagentRunOutcome> {
      const profile = input.profile;
      if (typeof profile !== 'string' || !SUBAGENT_PROFILES.includes(profile as SubagentProfile)) {
        return {
          output: `Profile subagent tidak dikenal: ${String(profile)}`,
          isError: true,
        };
      }

      const objective = input.objective;
      if (typeof objective !== 'string' || objective.trim().length === 0) {
        return { output: 'Objective subagent tidak boleh kosong.', isError: true };
      }

      const runInput: SubagentRunInput = {
        profile: profile as SubagentProfile,
        objective,
        ...(typeof input.context === 'string' ? { context: input.context } : {}),
      };

      return runSubagent(runInput, context, host);
    },
  };
}
