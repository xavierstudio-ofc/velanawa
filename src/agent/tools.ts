// © 2026 Velanawa · Dibuat oleh Xavier · All Rights Reserved · VLNW-XVR-20261214

import { VelanawaError } from '../shared/errors.js';
import {
  TOOL_PERMISSIONS,
  type AgentToolSchema,
  type ToolDefinition,
  type ToolPermission,
} from './types.js';

const TOOL_NAME = /^[a-z][a-z0-9_]{0,63}$/;

function isRecord(value: unknown): value is Record<string, unknown> {
  return typeof value === 'object' && value !== null && !Array.isArray(value);
}

function isPermission(value: unknown): value is ToolPermission {
  return typeof value === 'string' && (TOOL_PERMISSIONS as readonly string[]).includes(value);
}

/**
 * Registry tool yang tersedia untuk satu run.
 *
 * Tool hanya bisa dieksekusi lewat coordinator; registry sendiri tidak
 * mengeksekusi apa pun. Duplikat dan nama tidak valid ditolak agar model tidak
 * bisa menebak/menimpa tool lain.
 */
export class ToolRegistry {
  readonly #tools = new Map<string, ToolDefinition>();

  register(tool: ToolDefinition): void {
    if (!TOOL_NAME.test(tool.name)) {
      throw new VelanawaError(`Nama tool tidak valid: ${tool.name}`, {
        code: 'ERR_TOOL_NAME_INVALID',
        details: { tool: tool.name },
      });
    }

    if (tool.description.trim().length === 0) {
      throw new VelanawaError(`Tool ${tool.name} harus punya deskripsi.`, {
        code: 'ERR_TOOL_DESCRIPTION_EMPTY',
      });
    }

    if (!isRecord(tool.inputSchema)) {
      throw new VelanawaError(`inputSchema tool ${tool.name} harus objek JSON Schema.`, {
        code: 'ERR_TOOL_SCHEMA_INVALID',
      });
    }

    if (!isPermission(tool.permission)) {
      throw new VelanawaError(`Permission tool ${tool.name} tidak dikenal.`, {
        code: 'ERR_TOOL_PERMISSION_INVALID',
        details: { permission: String(tool.permission) },
      });
    }

    if (this.#tools.has(tool.name)) {
      throw new VelanawaError(`Tool ${tool.name} sudah terdaftar.`, {
        code: 'ERR_TOOL_DUPLICATE',
        details: { tool: tool.name },
      });
    }

    this.#tools.set(tool.name, tool);
  }

  registerAll(tools: readonly ToolDefinition[]): void {
    for (const tool of tools) {
      this.register(tool);
    }
  }

  /** Menghapus tool dari registry; `true` bila tool memang terdaftar. */
  unregister(name: string): boolean {
    return this.#tools.delete(name);
  }

  get(name: string): ToolDefinition | undefined {
    return this.#tools.get(name);
  }

  list(): readonly ToolDefinition[] {
    return [...this.#tools.values()];
  }

  /** Skema yang dikirim ke provider; urutan stabil sesuai pendaftaran. */
  schemas(): readonly AgentToolSchema[] {
    return this.list().map((tool) => ({
      name: tool.name,
      description: tool.description,
      inputSchema: tool.inputSchema,
    }));
  }

  get size(): number {
    return this.#tools.size;
  }
}
