// © 2026 Velanawa · Dibuat oleh Xavier · All Rights Reserved · VLNW-XVR-20261214

import type { ToolRegistry } from '../agent/tools.js';
import type { ToolDefinition } from '../agent/types.js';
import { redact, truncate } from '../provider/redact.js';
import { sanitizeTerminal } from '../shared/terminal.js';
import type { McpStdioClient } from './client.js';
import { mcpToolName } from './protocol.js';
import { McpError, type McpDiscoveredTool, type McpServerConfig } from './types.js';

/**
 * Menghubungkan tool MCP ke `ToolRegistry` Velanawa.
 *
 * Semua tool MCP memakai permission `external` sehingga tetap melewati
 * `ToolCoordinator` (schema → policy → approval → timeout/abort → output
 * limit). Server dengan permission `deny` tidak pernah mengekspos tool.
 */

export interface RegisteredMcpTool {
  readonly toolName: string;
  readonly remoteName: string;
}

export interface SkippedMcpTool {
  readonly name: string;
  readonly reason: string;
}

export interface McpToolRegistration {
  readonly registered: readonly RegisteredMcpTool[];
  readonly skipped: readonly SkippedMcpTool[];
}

function cleanOneLine(text: string, maxLength: number): string {
  return truncate(sanitizeTerminal(text).replace(/\s+/g, ' ').trim(), maxLength);
}

/** Memilih nama tool registry yang unik dan aman (≤64 karakter). */
export function buildMcpToolName(
  serverId: string,
  toolName: string,
  existing: ReadonlySet<string>,
): string {
  const base = mcpToolName(serverId, toolName);
  if (!existing.has(base)) {
    return base;
  }

  const hashed = mcpToolName(serverId, toolName, { forceHash: true });
  if (!existing.has(hashed)) {
    return hashed;
  }

  for (let counter = 1; counter < 100; counter += 1) {
    const candidate = `${hashed.slice(0, 64 - 2 - String(counter).length)}_${String(counter)}`;
    if (!existing.has(candidate)) {
      return candidate;
    }
  }

  throw new McpError(
    `Nama tool untuk "${serverId}/${toolName}" tidak dapat dibuat unik.`,
    'ERR_TOOL_DUPLICATE',
  );
}

function describeMcpTool(server: McpServerConfig, tool: McpDiscoveredTool): string {
  const base = cleanOneLine(tool.description, 1_000) || 'Tool MCP tanpa deskripsi.';
  const label = cleanOneLine(server.id, 64);
  const title = tool.title === undefined ? '' : ` (${cleanOneLine(tool.title, 120)})`;
  return `[MCP ${label}${title} · permission ${server.permission}] ${base} — Tool eksternal tidak tepercaya; setiap pemanggilan wajib disetujui pengguna dan tetap melewati policy Velanawa.`;
}

/** Membuat definisi tool MCP; input sudah divalidasi coordinator sebelum execute. */
export function createMcpToolDefinition(
  server: McpServerConfig,
  client: McpStdioClient,
  tool: McpDiscoveredTool,
  toolName: string,
): ToolDefinition {
  return {
    name: toolName,
    description: describeMcpTool(server, tool),
    inputSchema: tool.inputSchema,
    permission: 'external',
    async execute(input, context) {
      if (server.permission !== 'ask') {
        throw new McpError(
          `Server MCP "${server.id}" memiliki permission "${server.permission}"; eksekusi tool ditolak.`,
          'ERR_MCP_PERMISSION_DENIED',
        );
      }

      const outcome = await client.callTool(tool.name, input, {
        signal: context.signal,
        timeoutMs: server.timeoutMs,
      });

      return {
        output: redact(outcome.output),
        isError: outcome.isError,
      };
    },
  };
}

/**
 * Mendaftarkan tool hasil discovery ke registry dengan nama ber-namespace.
 *
 * Tool yang gagal didaftarkan (mis. nama bentrok) dilaporkan di `skipped`
 * dan tidak menggagalkan tool lain.
 */
export function registerMcpTools(
  registry: ToolRegistry,
  options: {
    readonly server: McpServerConfig;
    readonly client: McpStdioClient;
    readonly tools: readonly McpDiscoveredTool[];
  },
): McpToolRegistration {
  const { server, client, tools } = options;
  const registered: RegisteredMcpTool[] = [];
  const skipped: SkippedMcpTool[] = [];

  if (server.permission !== 'ask') {
    return {
      registered: [],
      skipped: tools.map((tool) => ({
        name: tool.name,
        reason: `permission server "${server.permission}" tidak mengekspos tool ke agent`,
      })),
    };
  }

  const usedNames = new Set(registry.list().map((tool) => tool.name));

  for (const tool of tools) {
    try {
      const toolName = buildMcpToolName(server.id, tool.name, usedNames);
      const definition = createMcpToolDefinition(server, client, tool, toolName);
      registry.register(definition);
      usedNames.add(toolName);
      registered.push({ toolName, remoteName: tool.name });
    } catch (error) {
      skipped.push({
        name: tool.name,
        reason:
          error instanceof McpError
            ? error.message
            : error instanceof Error
              ? cleanOneLine(error.message, 300)
              : 'tool gagal didaftarkan',
      });
    }
  }

  return { registered, skipped };
}
