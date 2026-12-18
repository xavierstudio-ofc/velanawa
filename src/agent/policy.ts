// © 2026 Velanawa · Dibuat oleh Xavier · All Rights Reserved · VLNW-XVR-20261214

import {
  TOOL_PERMISSIONS,
  type PolicyAction,
  type PolicyDecision,
  type ToolDefinition,
  type ToolPermission,
} from './types.js';

/**
 * Kebijakan default dari `kebijakan keamanan`.
 *
 * `ask` dan `deny` adalah nilai aman: bila tidak ada approval handler,
 * coordinator memperlakukan `ask` sebagai penolakan.
 */
export const DEFAULT_POLICY: Readonly<Record<ToolPermission, PolicyAction>> = Object.freeze({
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
});

const ACTION_REASON: Readonly<Record<PolicyAction, string>> = Object.freeze({
  allow: 'diizinkan oleh kebijakan default',
  ask: 'memerlukan persetujuan pengguna',
  deny: 'ditolak oleh kebijakan default',
});

/**
 * Policy engine allow/ask/deny.
 *
 * Override hanya boleh untuk permission class yang dikenal; nilai asing
 * diabaikan agar konfigurasi tidak bisa membuka kelas yang tidak ada.
 */
export class PolicyEngine {
  readonly #actions: Record<ToolPermission, PolicyAction>;

  constructor(overrides: Partial<Record<ToolPermission, PolicyAction>> = {}) {
    this.#actions = { ...DEFAULT_POLICY };

    for (const permission of TOOL_PERMISSIONS) {
      const action = overrides[permission];
      if (action !== undefined) {
        this.#actions[permission] = action;
      }
    }
  }

  /** Keputusan untuk satu tool; permission tak dikenal selalu ditolak. */
  evaluate(tool: Pick<ToolDefinition, 'name' | 'permission'>): PolicyDecision {
    const action = this.#actions[tool.permission];

    if (action === undefined) {
      return {
        action: 'deny',
        reason: `permission class "${String(tool.permission)}" tidak dikenal`,
      };
    }

    return { action, reason: ACTION_REASON[action] };
  }

  actionFor(permission: ToolPermission): PolicyAction {
    return this.#actions[permission];
  }
}
