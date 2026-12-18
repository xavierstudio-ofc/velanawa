// © 2026 Velanawa · Dibuat oleh Xavier · All Rights Reserved · VLNW-XVR-20261214

import { z } from 'zod';

import { ProviderError } from '../provider/errors.js';
import { DEFAULT_AGENT_BUDGET, type AgentBudget } from './types.js';

const budgetSchema = z
  .object({
    maxIterations: z.number().int().min(1).max(50).default(DEFAULT_AGENT_BUDGET.maxIterations),
    maxToolCallsPerTurn: z
      .number()
      .int()
      .min(1)
      .max(100)
      .default(DEFAULT_AGENT_BUDGET.maxToolCallsPerTurn),
    turnTimeoutMs: z
      .number()
      .int()
      .min(1_000)
      .max(3_600_000)
      .default(DEFAULT_AGENT_BUDGET.turnTimeoutMs),
    toolTimeoutMs: z
      .number()
      .int()
      .min(100)
      .max(600_000)
      .default(DEFAULT_AGENT_BUDGET.toolTimeoutMs),
    toolOutputBytes: z
      .number()
      .int()
      .min(1_024)
      .max(10 * 1024 * 1024)
      .default(DEFAULT_AGENT_BUDGET.toolOutputBytes),
    maxConsecutiveErrors: z
      .number()
      .int()
      .min(1)
      .max(10)
      .default(DEFAULT_AGENT_BUDGET.maxConsecutiveErrors),
    maxRetries: z.number().int().min(0).max(5).default(DEFAULT_AGENT_BUDGET.maxRetries),
    retryBaseDelayMs: z
      .number()
      .int()
      .min(0)
      .max(10_000)
      .default(DEFAULT_AGENT_BUDGET.retryBaseDelayMs),
    maxIdenticalToolCalls: z
      .number()
      .int()
      .min(1)
      .max(20)
      .default(DEFAULT_AGENT_BUDGET.maxIdenticalToolCalls),
  })
  .strict();

/**
 * Memvalidasi budget runtime.
 *
 * Nilai di luar batas ditolak, bukan dijepit diam-diam, agar perilaku agent
 * tidak berbeda dari yang dikonfigurasi pengguna.
 */
export function parseAgentBudget(input: unknown = {}): AgentBudget {
  const result = budgetSchema.safeParse(input);
  if (!result.success) {
    const issues = result.error.issues.map((issue) => {
      const path = issue.path.length > 0 ? issue.path.join('.') : '(root)';
      return `${path}: ${issue.message}`;
    });

    throw new ProviderError(`Budget agent tidak valid: ${issues.join('; ')}`, {
      category: 'invalid_configuration',
      code: 'ERR_AGENT_BUDGET_INVALID',
      details: { issues },
    });
  }

  return result.data;
}
