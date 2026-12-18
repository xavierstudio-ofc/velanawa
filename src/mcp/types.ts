// © 2026 Velanawa · Dibuat oleh Xavier · All Rights Reserved · VLNW-XVR-20261214

import { VERSION } from '../shared/version.js';

/**
 * Konstanta dan tipe MCP.
 *
 * Versi spesifikasi yang dipilih: MCP `2025-06-18` (stdio transport,
 * JSON-RPC 2.0 newline-delimited). Versi/transport lain belum didukung dan
 * tidak diklaim (lihat panduan skills dan MCP).
 */
export const MCP_PROTOCOL_VERSION = '2025-06-18';
export const MCP_CONFIG_FILE_NAME = 'mcp.json';
export const MCP_CONFIG_SCHEMA_VERSION = 1;
export const MCP_TRANSPORTS = ['stdio'] as const;
export type McpTransport = (typeof MCP_TRANSPORTS)[number];

/**
 * Permission per-server. `allow` sengaja tidak ada: setiap pemanggilan tool
 * MCP adalah aksi eksternal yang wajib melewati approval (`ask`) atau ditolak
 * seluruhnya (`deny`).
 */
export const MCP_SERVER_PERMISSIONS = ['ask', 'deny'] as const;
export type McpServerPermission = (typeof MCP_SERVER_PERMISSIONS)[number];

export const DEFAULT_MCP_TIMEOUT_MS = 30_000;

export interface McpServerConfig {
  readonly id: string;
  readonly name: string;
  readonly transport: McpTransport;
  readonly command: string;
  readonly args: readonly string[];
  /**
   * Environment tambahan untuk proses server. Nilai wajib referensi
   * `env:NAMA_VARIABEL`; nilai secret plaintext ditolak saat validasi.
   */
  readonly env: Readonly<Record<string, string>>;
  readonly permission: McpServerPermission;
  /** `false` secara default: server baru tidak pernah dihubungkan diam-diam. */
  readonly enabled: boolean;
  readonly timeoutMs: number;
}

export interface McpConfig {
  readonly schemaVersion: typeof MCP_CONFIG_SCHEMA_VERSION;
  readonly servers: readonly McpServerConfig[];
}

export const DEFAULT_MCP_CONFIG: McpConfig = Object.freeze({
  schemaVersion: MCP_CONFIG_SCHEMA_VERSION,
  servers: [],
});

export interface McpServerInfo {
  readonly name: string;
  readonly title?: string | undefined;
  readonly version: string;
}

export interface McpInitializeResult {
  readonly protocolVersion: string;
  readonly capabilities: Readonly<Record<string, unknown>>;
  readonly serverInfo: McpServerInfo;
  readonly instructions?: string | undefined;
}

export interface McpDiscoveredTool {
  readonly name: string;
  readonly title?: string | undefined;
  readonly description: string;
  readonly inputSchema: Readonly<Record<string, unknown>>;
}

export interface McpRejectedTool {
  readonly name: string;
  readonly reason: string;
}

export interface McpToolDiscovery {
  readonly tools: readonly McpDiscoveredTool[];
  readonly rejected: readonly McpRejectedTool[];
}

export interface McpToolCallOutcome {
  readonly output: string;
  readonly isError: boolean;
}

export interface McpErrorOptions {
  readonly cause?: unknown;
  readonly rpcCode?: number | undefined;
}

/** Error MCP dengan kode stabil untuk UI/audit; pesan tidak boleh berisi secret. */
export class McpError extends Error {
  readonly code: string;
  readonly rpcCode: number | undefined;

  constructor(message: string, code: string, options: McpErrorOptions = {}) {
    super(message, options.cause === undefined ? undefined : { cause: options.cause });
    this.name = 'McpError';
    this.code = code;
    this.rpcCode = options.rpcCode;
  }
}

export const MCP_CLIENT_INFO: Readonly<Record<string, string>> = Object.freeze({
  name: 'velanawa',
  title: 'Velanawa',
  version: VERSION,
});
