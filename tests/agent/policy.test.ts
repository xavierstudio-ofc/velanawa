// © 2026 Velanawa · Dibuat oleh Xavier · All Rights Reserved · VLNW-XVR-20261214

import { describe, expect, it } from 'vitest';

import { DEFAULT_POLICY, PolicyEngine } from '../../src/agent/policy.js';
import { TOOL_PERMISSIONS, type PolicyAction } from '../../src/agent/types.js';

describe('PolicyEngine — tabel kebijakan default', () => {
  it('cocok dengan kebijakan keamanan baris demi baris', () => {
    const expected: Record<string, PolicyAction> = {
      read: 'allow',
      create: 'allow',
      edit: 'allow',
      delete: 'ask',
      shell: 'ask',
      network: 'ask',
      'git-read': 'allow',
      'git-write': 'ask',
      external: 'deny',
      secret: 'deny',
    };

    expect(DEFAULT_POLICY).toEqual(expected);

    const engine = new PolicyEngine();
    for (const permission of TOOL_PERMISSIONS) {
      expect(engine.actionFor(permission)).toBe(expected[permission]);
    }
  });

  it('menolak akses luar workspace dan secret secara default', () => {
    const engine = new PolicyEngine();
    expect(engine.evaluate({ name: 'x', permission: 'external' }).action).toBe('deny');
    expect(engine.evaluate({ name: 'x', permission: 'secret' }).action).toBe('deny');
  });

  it('menerapkan override hanya untuk permission yang dikenal', () => {
    const engine = new PolicyEngine({ shell: 'deny', delete: 'allow' });
    expect(engine.evaluate({ name: 'x', permission: 'shell' }).action).toBe('deny');
    expect(engine.evaluate({ name: 'x', permission: 'delete' }).action).toBe('allow');
    expect(engine.evaluate({ name: 'x', permission: 'read' }).action).toBe('allow');
  });

  it('menolak permission class tak dikenal', () => {
    const engine = new PolicyEngine();
    const decision = engine.evaluate({
      name: 'x',
      permission: 'tidak-ada' as unknown as (typeof TOOL_PERMISSIONS)[number],
    });
    expect(decision.action).toBe('deny');
    expect(decision.reason).toContain('tidak dikenal');
  });
});
