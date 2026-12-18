// © 2026 Velanawa · Dibuat oleh Xavier · MIT License · VLNW-XVR-20261214

import { describe, expect, it } from 'vitest';

import {
  AGENT_MODES,
  DEFAULT_EFFORT,
  EFFORT_LEVELS,
  PLAN_MODE_POLICY,
  budgetForEffort,
  parseAgentMode,
  parseEffort,
} from '../../src/agent/effort.js';
import { parseAgentBudget } from '../../src/agent/schema.js';

describe('parseEffort', () => {
  it('menerima semua tingkat resmi, tidak peka huruf', () => {
    for (const level of EFFORT_LEVELS) {
      expect(parseEffort(level)).toBe(level);
      expect(parseEffort(` ${level.toUpperCase()} `)).toBe(level);
    }
  });

  it('menolak nama lain dan string kosong', () => {
    expect(parseEffort('')).toBeNull();
    expect(parseEffort('ultra')).toBeNull();
  });
});

describe('budgetForEffort', () => {
  it('naik monoton dari low ke max', () => {
    const counts = EFFORT_LEVELS.map((level) => parseAgentBudget(budgetForEffort(level)));
    for (let index = 1; index < counts.length; index += 1) {
      const prev = counts[index - 1];
      const next = counts[index];
      expect(next?.maxIterations ?? 0).toBeGreaterThanOrEqual(prev?.maxIterations ?? 0);
      expect(next?.maxToolCallsPerTurn ?? 0).toBeGreaterThanOrEqual(prev?.maxToolCallsPerTurn ?? 0);
    }
  });

  it('low lebih ketat dari medium (default)', () => {
    const low = parseAgentBudget(budgetForEffort('low'));
    const medium = parseAgentBudget(budgetForEffort(DEFAULT_EFFORT));
    expect(low.maxIterations).toBeLessThan(medium.maxIterations);
    expect(low.maxToolCallsPerTurn).toBeLessThan(medium.maxToolCallsPerTurn);
  });

  it('setiap tingkat tetap menghasilkan budget valid', () => {
    for (const level of EFFORT_LEVELS) {
      expect(() => parseAgentBudget(budgetForEffort(level))).not.toThrow();
    }
  });
});

describe('mode agent', () => {
  it('hanya build dan plan', () => {
    expect(AGENT_MODES).toEqual(['build', 'plan']);
    expect(parseAgentMode('PLAN')).toBe('plan');
    expect(parseAgentMode('yolo')).toBeNull();
  });

  it('mode plan memblokir semua penulisan workspace', () => {
    for (const action of Object.values(PLAN_MODE_POLICY)) {
      expect(action).toBe('deny');
    }
  });
});
