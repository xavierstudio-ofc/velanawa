// © 2026 Velanawa · Dibuat oleh Xavier · MIT License · VLNW-XVR-20261214

import type { AgentBudget } from './types.js';

/** Tingkat usaha agent; urut dari paling hemat ke paling agresif. */
export const EFFORT_LEVELS = ['low', 'medium', 'high', 'max'] as const;

export type EffortLevel = (typeof EFFORT_LEVELS)[number];

export const DEFAULT_EFFORT: EffortLevel = 'medium';

/**
 * Anggaran runtime per tingkat usaha.
 *
 * Hanya field yang benar-benar berbeda antar tingkat; sisanya memakai default
 * `AgentBudget` agar tidak ada angka ajaib yang tersebar.
 */
const EFFORT_BUDGET: Readonly<Record<EffortLevel, Partial<AgentBudget>>> = Object.freeze({
  low: { maxIterations: 4, maxToolCallsPerTurn: 8, maxRetries: 1, turnTimeoutMs: 60_000 },
  medium: {},
  high: { maxIterations: 16, maxToolCallsPerTurn: 32, maxRetries: 3, turnTimeoutMs: 300_000 },
  max: { maxIterations: 32, maxToolCallsPerTurn: 64, maxRetries: 4, turnTimeoutMs: 600_000 },
});

/** Budget parsial untuk satu tingkat usaha. */
export function budgetForEffort(level: EffortLevel): Partial<AgentBudget> {
  return { ...EFFORT_BUDGET[level] };
}

/** Menafsirkan nama tingkat; peka huruf kecil. `null` bila tidak dikenal. */
export function parseEffort(input: string): EffortLevel | null {
  const value = input.trim().toLowerCase();
  return (EFFORT_LEVELS as readonly string[]).includes(value) ? (value as EffortLevel) : null;
}

/** Mode kerja agent. `plan` hanya membaca; `build` boleh menulis. */
export const AGENT_MODES = ['build', 'plan'] as const;

export type AgentMode = (typeof AGENT_MODES)[number];

export const DEFAULT_AGENT_MODE: AgentMode = 'build';

export function parseAgentMode(input: string): AgentMode | null {
  const value = input.trim().toLowerCase();
  return (AGENT_MODES as readonly string[]).includes(value) ? (value as AgentMode) : null;
}

/**
 * Override policy untuk mode `plan`.
 *
 * Semua permission yang bisa mengubah workspace ditolak, bukan sekadar
 * meminta izin: mode plan tidak boleh menyentuh file sama sekali.
 */
export const PLAN_MODE_POLICY = Object.freeze({
  create: 'deny',
  edit: 'deny',
  delete: 'deny',
  shell: 'deny',
  'git-write': 'deny',
} as const);
