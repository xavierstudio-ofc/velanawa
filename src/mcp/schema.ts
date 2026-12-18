// © 2026 Velanawa · Dibuat oleh Xavier · All Rights Reserved · VLNW-XVR-20261214

import { z } from 'zod';

import {
  MCP_CONFIG_SCHEMA_VERSION,
  MCP_PROTOCOL_VERSION,
  MCP_SERVER_PERMISSIONS,
  MCP_TRANSPORTS,
  McpError,
  type McpConfig,
  type McpServerConfig,
} from './types.js';

/**
 * Schema ketat untuk `mcp.json` (config server MCP).
 *
 * File terpisah dari `config.json` agar schema provider v1 tidak berubah dan
 * daftar server bisa dikelola/diinspeksi sendiri. Field tak dikenal ditolak.
 */

const SERVER_ID = /^[a-z0-9][a-z0-9_-]{0,31}$/;
const ENV_NAME = /^[A-Za-z_][A-Za-z0-9_]*$/;
const ENV_REF = /^env:([A-Za-z_][A-Za-z0-9_]*)$/;
// eslint-disable-next-line no-control-regex -- sengaja menolak karakter kontrol
const DISPLAY_TEXT = /^[^\u0000-\u001f\u007f-\u009f]+$/;

export const MCP_MAX_SERVERS = 32;
export const MCP_MAX_ARGS = 64;
export const MCP_MAX_ARG_LENGTH = 2_048;
export const MCP_MAX_ENV_ENTRIES = 32;
export const MCP_MIN_TIMEOUT_MS = 1_000;
export const MCP_MAX_TIMEOUT_MS = 600_000;

const serverSchema = z
  .object({
    id: z
      .string()
      .regex(SERVER_ID, 'id server harus huruf kecil, angka, - atau _ (maksimal 32 karakter)'),
    name: z.string().min(1).max(120).regex(DISPLAY_TEXT, 'nama server mengandung karakter kontrol'),
    transport: z.enum(MCP_TRANSPORTS),
    command: z
      .string()
      .min(1)
      .max(1_024)
      .regex(DISPLAY_TEXT, 'command mengandung karakter kontrol')
      .refine((value) => value.trim().length > 0, 'command tidak boleh kosong'),
    args: z
      .array(
        z
          .string()
          .max(MCP_MAX_ARG_LENGTH)
          .refine((value) => !value.includes('\u0000'), 'argumen mengandung karakter NUL'),
      )
      .max(MCP_MAX_ARGS)
      .default([]),
    env: z
      .record(z.string().min(1).max(128), z.string().min(1).max(256))
      .default({})
      .superRefine((env, ctx) => {
        const entries = Object.entries(env);
        if (entries.length > MCP_MAX_ENV_ENTRIES) {
          ctx.addIssue({
            code: 'custom',
            message: `env melebihi ${MCP_MAX_ENV_ENTRIES} entri`,
          });
        }

        for (const [key, value] of entries) {
          if (!ENV_NAME.test(key)) {
            ctx.addIssue({
              code: 'custom',
              path: [key],
              message: `nama variabel env tidak valid: ${key}`,
            });
          }

          const match = ENV_REF.exec(value);
          if (match === null) {
            ctx.addIssue({
              code: 'custom',
              path: [key],
              message: 'nilai env harus referensi env:NAMA_VARIABEL (secret plaintext ditolak)',
            });
          }
        }
      }),
    permission: z.enum(MCP_SERVER_PERMISSIONS).default('ask'),
    enabled: z.boolean().default(false),
    timeoutMs: z.number().int().min(MCP_MIN_TIMEOUT_MS).max(MCP_MAX_TIMEOUT_MS).default(30_000),
  })
  .strict();

const configSchema = z
  .object({
    schemaVersion: z.literal(MCP_CONFIG_SCHEMA_VERSION),
    servers: z.array(serverSchema).max(MCP_MAX_SERVERS).default([]),
  })
  .strict()
  .superRefine((config, ctx) => {
    const seen = new Set<string>();
    for (const [index, server] of config.servers.entries()) {
      if (seen.has(server.id)) {
        ctx.addIssue({
          code: 'custom',
          path: ['servers', index, 'id'],
          message: `id server duplikat: ${server.id}`,
        });
      }
      seen.add(server.id);
    }
  });

function describeIssues(issues: readonly z.core.$ZodIssue[]): string[] {
  return issues.map((issue) => {
    const path = issue.path.length > 0 ? issue.path.join('.') : '(root)';
    return `${path}: ${issue.message}`;
  });
}

/** Memvalidasi satu entri server MCP dan mengembalikan nilai bertipe. */
export function parseMcpServerConfig(input: unknown): McpServerConfig {
  const result = serverSchema.safeParse(input);
  if (!result.success) {
    const messages = describeIssues(result.error.issues);
    throw new McpError(
      `Konfigurasi server MCP tidak valid: ${messages.join('; ')}`,
      'ERR_MCP_CONFIG_INVALID',
    );
  }

  return result.data;
}

/** Memvalidasi seluruh `mcp.json`. */
export function parseMcpConfig(input: unknown): McpConfig {
  const result = configSchema.safeParse(input);
  if (!result.success) {
    const messages = describeIssues(result.error.issues);
    throw new McpError(
      `Konfigurasi MCP tidak valid: ${messages.join('; ')}`,
      'ERR_MCP_CONFIG_INVALID',
    );
  }

  return result.data;
}

/** Daftar pesan validasi tanpa melempar error (mirip `validateAppConfig`). */
export function validateMcpConfig(input: unknown): readonly string[] {
  const result = configSchema.safeParse(input);
  return result.success ? [] : describeIssues(result.error.issues);
}

/** Versi protokol yang dikirim saat `initialize` dan hanya versi ini yang diterima. */
export const SUPPORTED_MCP_PROTOCOL_VERSION = MCP_PROTOCOL_VERSION;
