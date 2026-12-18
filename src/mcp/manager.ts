// © 2026 Velanawa · Dibuat oleh Xavier · All Rights Reserved · VLNW-XVR-20261214

import type { ToolRegistry } from '../agent/tools.js';
import { truncate } from '../provider/redact.js';
import { sanitizeTerminal } from '../shared/terminal.js';
import { McpStdioClient } from './client.js';
import { registerMcpTools } from './tools.js';
import {
  McpError,
  type McpRejectedTool,
  type McpServerConfig,
  type McpServerInfo,
  type McpServerPermission,
  type McpTransport,
} from './types.js';

export interface McpNotice {
  readonly level: 'info' | 'warning';
  readonly message: string;
}

export interface McpConnectedTool {
  readonly name: string;
  readonly remoteName: string;
  readonly description: string;
}

/** Ringkasan koneksi untuk ditampilkan ke pengguna (nama, sumber, transport, tools, permission). */
export interface McpConnectionSummary {
  readonly id: string;
  readonly name: string;
  readonly transport: McpTransport;
  readonly source: string;
  readonly permission: McpServerPermission;
  readonly serverInfo: McpServerInfo;
  readonly protocolVersion: string;
  readonly tools: readonly McpConnectedTool[];
  readonly rejectedTools: readonly McpRejectedTool[];
}

/** Deskripsi sumber/transport yang aman ditampilkan (tanpa nilai env). */
export function describeMcpSource(server: Pick<McpServerConfig, 'command' | 'args'>): string {
  const raw = [server.command, ...server.args].join(' ');
  return truncate(sanitizeTerminal(raw), 240);
}

export function describeMcpServerLine(server: McpServerConfig): string {
  return `${server.id} (${sanitizeTerminal(server.name)}) · ${server.transport} · sumber: ${describeMcpSource(server)} · permission: ${server.permission} · ${server.enabled ? 'enabled' : 'disabled'}`;
}

export interface McpManagerOptions {
  readonly workspace: string;
  readonly registry: ToolRegistry;
  readonly env?: Readonly<Record<string, string | undefined>> | undefined;
  readonly maxMessageBytes?: number | undefined;
  readonly stderrLimitBytes?: number | undefined;
  readonly shutdownGraceMs?: number | undefined;
}

interface ConnectionEntry {
  readonly server: McpServerConfig;
  readonly client: McpStdioClient;
  readonly summary: McpConnectionSummary;
  readonly toolNames: readonly string[];
}

/**
 * Mengelola koneksi server MCP untuk satu sesi.
 *
 * Hanya server dengan `enabled: true` DAN `permission: 'ask'` yang
 * dihubungkan. Server baru default `enabled: false`, sehingga tidak ada
 * koneksi diam-diam. Semua tool yang terdaftar dicabut kembali saat
 * `disconnectAll()`.
 */
export class McpManager {
  readonly #workspace: string;
  readonly #registry: ToolRegistry;
  readonly #env: Readonly<Record<string, string | undefined>>;
  readonly #clientOptions: {
    readonly maxMessageBytes?: number | undefined;
    readonly stderrLimitBytes?: number | undefined;
    readonly shutdownGraceMs?: number | undefined;
  };
  readonly #entries: ConnectionEntry[] = [];

  constructor(options: McpManagerOptions) {
    this.#workspace = options.workspace;
    this.#registry = options.registry;
    this.#env = options.env ?? process.env;
    this.#clientOptions = {
      ...(options.maxMessageBytes === undefined
        ? {}
        : { maxMessageBytes: options.maxMessageBytes }),
      ...(options.stderrLimitBytes === undefined
        ? {}
        : { stderrLimitBytes: options.stderrLimitBytes }),
      ...(options.shutdownGraceMs === undefined
        ? {}
        : { shutdownGraceMs: options.shutdownGraceMs }),
    };
  }

  get connections(): readonly McpConnectionSummary[] {
    return this.#entries.map((entry) => entry.summary);
  }

  get hasTools(): boolean {
    return this.#entries.some((entry) => entry.toolNames.length > 0);
  }

  /** Menghubungkan semua server yang di-opt-in (`enabled`) dan diizinkan (`ask`). */
  async connectEnabled(
    servers: readonly McpServerConfig[],
    onNotice?: (notice: McpNotice) => void,
  ): Promise<void> {
    for (const server of servers) {
      if (!server.enabled) {
        continue;
      }

      if (server.permission === 'deny') {
        onNotice?.({
          level: 'warning',
          message: `Server MCP "${sanitizeTerminal(server.id)}" berstatus enabled tetapi permission deny; server tidak dihubungkan dan tool tidak diekspos.`,
        });
        continue;
      }

      await this.connectServer(server, onNotice);
    }
  }

  /** Menghubungkan satu server secara eksplisit dan mendaftarkan tool-nya. */
  async connectServer(
    server: McpServerConfig,
    onNotice?: (notice: McpNotice) => void,
  ): Promise<McpConnectionSummary | undefined> {
    if (server.permission !== 'ask') {
      onNotice?.({
        level: 'warning',
        message: `Server MCP "${sanitizeTerminal(server.id)}" memiliki permission "${server.permission}"; server tidak dihubungkan.`,
      });
      return undefined;
    }

    if (this.#entries.some((entry) => entry.server.id === server.id)) {
      onNotice?.({
        level: 'warning',
        message: `Server MCP "${sanitizeTerminal(server.id)}" sudah terhubung.`,
      });
      return undefined;
    }

    const client = new McpStdioClient({
      server,
      workspace: this.#workspace,
      env: this.#env,
      ...this.#clientOptions,
    });

    try {
      const init = await client.connect();
      const discovery = await client.listTools();
      const registration = registerMcpTools(this.#registry, {
        server,
        client,
        tools: discovery.tools,
      });

      const registeredByRemote = new Map(discovery.tools.map((tool) => [tool.name, tool] as const));

      const summary: McpConnectionSummary = {
        id: server.id,
        name: server.name,
        transport: server.transport,
        source: describeMcpSource(server),
        permission: server.permission,
        serverInfo: init.serverInfo,
        protocolVersion: init.protocolVersion,
        tools: registration.registered.map((item) => ({
          name: item.toolName,
          remoteName: item.remoteName,
          description: registeredByRemote.get(item.remoteName)?.description ?? '',
        })),
        rejectedTools: [...discovery.rejected, ...registration.skipped],
      };

      this.#entries.push({
        server,
        client,
        summary,
        toolNames: registration.registered.map((item) => item.toolName),
      });

      onNotice?.({
        level: 'info',
        message: `MCP "${sanitizeTerminal(server.id)}" terhubung · ${server.transport} · sumber: ${describeMcpSource(server)} · ${String(registration.registered.length)} tool · permission ${server.permission}`,
      });

      if (summary.rejectedTools.length > 0) {
        onNotice?.({
          level: 'warning',
          message: `MCP "${sanitizeTerminal(server.id)}": ${String(summary.rejectedTools.length)} tool ditolak (${summary.rejectedTools
            .map((tool) => `${sanitizeTerminal(tool.name)}: ${sanitizeTerminal(tool.reason)}`)
            .join('; ')})`,
        });
      }

      return summary;
    } catch (error) {
      await client.disconnect().catch(() => undefined);
      const detail =
        error instanceof McpError
          ? `${error.code}: ${error.message}`
          : error instanceof Error
            ? error.message
            : 'kesalahan tidak diketahui';
      onNotice?.({
        level: 'warning',
        message: `Server MCP "${sanitizeTerminal(server.id)}" gagal dihubungkan: ${sanitizeTerminal(truncate(detail, 400))}`,
      });
      return undefined;
    }
  }

  /** Memutus semua koneksi dan mencabut tool MCP dari registry. */
  async disconnectAll(): Promise<void> {
    const entries = this.#entries.splice(0);

    await Promise.allSettled(
      entries.map(async (entry) => {
        for (const name of entry.toolNames) {
          this.#registry.unregister(name);
        }
        await entry.client.disconnect();
      }),
    );
  }
}
