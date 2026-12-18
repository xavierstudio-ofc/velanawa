// © 2026 Velanawa · Dibuat oleh Xavier · All Rights Reserved · VLNW-XVR-20261214

import { createHash } from 'node:crypto';

import { redact, truncate } from '../provider/redact.js';
import { hasTerminalControl, sanitizeTerminal } from '../shared/terminal.js';
import {
  MCP_PROTOCOL_VERSION,
  McpError,
  type McpDiscoveredTool,
  type McpInitializeResult,
  type McpToolCallOutcome,
} from './types.js';

/**
 * Validasi protokol MCP `2025-06-18` dan sanitasi data dari server.
 *
 * Semua payload server adalah data tidak tepercaya: bentuk respons divalidasi
 * ketat, schema tool dibatasi ke subset JSON Schema yang dipakai Velanawa,
 * teks dibersihkan dari karakter kontrol, dan output di-redaksi sebelum
 * dikirim ke model.
 */

const MAX_SCHEMA_DEPTH = 16;
const MAX_SCHEMA_NODES = 512;
const MAX_SCHEMA_PROPERTIES = 128;
const MAX_SCHEMA_CHARS = 32_768;
const MAX_ENUM_VALUES = 64;
const MAX_TOOLS_PER_PAGE = 256;
const MAX_CONTENT_ITEMS = 256;
const MAX_OUTPUT_CHARS = 262_144;
const TOOL_NAME_PATTERN = /^[A-Za-z0-9][A-Za-z0-9_.:-]{0,127}$/;
const SCHEMA_TYPES = new Set(['object', 'array', 'string', 'number', 'integer', 'boolean', 'null']);
const DANGEROUS_KEYS = new Set(['__proto__', 'constructor', 'prototype']);

export function isRecord(value: unknown): value is Record<string, unknown> {
  return typeof value === 'object' && value !== null && !Array.isArray(value);
}

function cleanText(value: string, maxLength: number): string {
  return truncate(sanitizeTerminal(value).trim(), maxLength);
}

function protocolError(reason: string): never {
  throw new McpError(`Pesan MCP tidak valid: ${reason}.`, 'ERR_MCP_PROTOCOL');
}

function schemaError(reason: string): never {
  throw new McpError(`inputSchema tool MCP tidak valid: ${reason}.`, 'ERR_MCP_TOOL_SCHEMA_INVALID');
}

/** Memvalidasi hasil `initialize` dan versi protokol yang dipilih server. */
export function parseInitializeResult(raw: unknown): McpInitializeResult {
  if (!isRecord(raw)) {
    protocolError('hasil initialize harus objek');
  }

  if (typeof raw.protocolVersion !== 'string' || raw.protocolVersion.length === 0) {
    protocolError('protocolVersion tidak ada');
  }

  if (raw.protocolVersion !== MCP_PROTOCOL_VERSION) {
    throw new McpError(
      `Server memilih protokol MCP "${sanitizeTerminal(raw.protocolVersion)}" yang tidak didukung; Velanawa hanya mendukung ${MCP_PROTOCOL_VERSION}.`,
      'ERR_MCP_VERSION_UNSUPPORTED',
    );
  }

  if (!isRecord(raw.capabilities)) {
    protocolError('capabilities harus objek');
  }

  if (!isRecord(raw.serverInfo)) {
    protocolError('serverInfo harus objek');
  }

  const name = raw.serverInfo.name;
  const version = raw.serverInfo.version;
  if (typeof name !== 'string' || name.trim().length === 0) {
    protocolError('serverInfo.name tidak valid');
  }
  if (typeof version !== 'string' || version.length === 0) {
    protocolError('serverInfo.version tidak valid');
  }

  const title = raw.serverInfo.title;
  if (title !== undefined && typeof title !== 'string') {
    protocolError('serverInfo.title harus string');
  }

  const instructions = raw.instructions;
  if (instructions !== undefined && typeof instructions !== 'string') {
    protocolError('instructions harus string');
  }

  return {
    protocolVersion: raw.protocolVersion,
    capabilities: raw.capabilities,
    serverInfo: {
      name: cleanText(name, 200),
      version: cleanText(version, 100),
      ...(title === undefined ? {} : { title: cleanText(title, 200) }),
    },
    ...(instructions === undefined ? {} : { instructions: cleanText(instructions, 4_000) }),
  };
}

/** Apakah server menyatakan capability `tools` pada hasil initialize. */
export function serverSupportsTools(init: McpInitializeResult): boolean {
  return isRecord(init.capabilities.tools);
}

export interface McpToolsListPage {
  readonly tools: readonly unknown[];
  readonly nextCursor: string | undefined;
}

/** Memvalidasi bentuk halaman `tools/list`; tiap tool divalidasi terpisah. */
export function parseToolsListPage(raw: unknown): McpToolsListPage {
  if (!isRecord(raw)) {
    protocolError('hasil tools/list harus objek');
  }

  if (!Array.isArray(raw.tools)) {
    protocolError('hasil tools/list tidak memiliki array tools');
  }

  if (raw.tools.length > MAX_TOOLS_PER_PAGE) {
    protocolError(`jumlah tool per halaman melebihi ${MAX_TOOLS_PER_PAGE}`);
  }

  const nextCursor = raw.nextCursor;
  if (nextCursor !== undefined) {
    if (typeof nextCursor !== 'string' || nextCursor.length === 0 || nextCursor.length > 1_024) {
      protocolError('nextCursor tidak valid');
    }
  }

  return {
    tools: raw.tools,
    nextCursor: typeof nextCursor === 'string' ? nextCursor : undefined,
  };
}

interface SchemaState {
  nodes: number;
}

function sanitizeType(raw: unknown): readonly string[] | string {
  if (typeof raw === 'string') {
    if (!SCHEMA_TYPES.has(raw)) {
      schemaError(`tipe "${sanitizeTerminal(raw)}" tidak didukung`);
    }
    return raw;
  }

  if (Array.isArray(raw)) {
    if (raw.length === 0 || raw.length > SCHEMA_TYPES.size) {
      schemaError('array type tidak valid');
    }

    const types: string[] = [];
    for (const entry of raw) {
      if (typeof entry !== 'string' || !SCHEMA_TYPES.has(entry) || types.includes(entry)) {
        schemaError('array type berisi tipe tidak valid/duplikat');
      }
      types.push(entry);
    }

    return types;
  }

  schemaError('type harus string atau array string');
}

function sanitizeEnum(raw: unknown): readonly (string | number | boolean | null)[] {
  if (!Array.isArray(raw) || raw.length === 0 || raw.length > MAX_ENUM_VALUES) {
    schemaError('enum harus array 1..64 nilai');
  }

  const values: (string | number | boolean | null)[] = [];
  for (const entry of raw as readonly unknown[]) {
    if (
      typeof entry === 'string' ||
      typeof entry === 'boolean' ||
      entry === null ||
      (typeof entry === 'number' && Number.isFinite(entry))
    ) {
      if (typeof entry === 'string' && hasTerminalControl(entry)) {
        schemaError('nilai enum mengandung karakter terlarang');
      }
      values.push(entry);
    } else {
      schemaError('nilai enum harus primitif JSON');
    }
  }

  return values;
}

function sanitizeSchemaNode(
  raw: unknown,
  depth: number,
  state: SchemaState,
): Record<string, unknown> {
  if (depth > MAX_SCHEMA_DEPTH) {
    schemaError('kedalaman schema melebihi batas');
  }

  if (!isRecord(raw)) {
    schemaError('node schema harus objek');
  }

  state.nodes += 1;
  if (state.nodes > MAX_SCHEMA_NODES) {
    schemaError('jumlah node schema melebihi batas');
  }

  const out: Record<string, unknown> = {};

  if (typeof raw.description === 'string') {
    out.description = cleanText(raw.description, 500);
  }

  if (typeof raw.title === 'string') {
    out.title = cleanText(raw.title, 200);
  }

  if (raw.type !== undefined) {
    out.type = sanitizeType(raw.type);
  }

  if (raw.enum !== undefined) {
    out.enum = sanitizeEnum(raw.enum);
  }

  if (raw.properties !== undefined) {
    if (!isRecord(raw.properties)) {
      schemaError('properties harus objek');
    }

    const entries = Object.entries(raw.properties);
    if (entries.length > MAX_SCHEMA_PROPERTIES) {
      schemaError(`jumlah properties melebihi ${MAX_SCHEMA_PROPERTIES}`);
    }

    const properties: Record<string, unknown> = {};
    for (const [key, child] of entries) {
      if (key.length === 0 || key.length > 128 || hasTerminalControl(key)) {
        schemaError('nama properti tidak valid');
      }
      if (DANGEROUS_KEYS.has(key)) {
        schemaError(`nama properti "${key}" ditolak`);
      }
      properties[key] = sanitizeSchemaNode(child, depth + 1, state);
    }
    out.properties = properties;
  }

  if (raw.required !== undefined) {
    if (!Array.isArray(raw.required)) {
      schemaError('required harus array string');
    }

    const required: string[] = [];
    for (const entry of raw.required) {
      if (typeof entry !== 'string' || entry.length === 0 || entry.length > 128) {
        schemaError('entri required tidak valid');
      }
      if (hasTerminalControl(entry) || required.includes(entry)) {
        schemaError('entri required mengandung karakter terlarang atau duplikat');
      }
      required.push(entry);
    }
    out.required = required;
  }

  if (raw.additionalProperties !== undefined) {
    if (typeof raw.additionalProperties === 'boolean') {
      out.additionalProperties = raw.additionalProperties;
    } else if (isRecord(raw.additionalProperties)) {
      out.additionalProperties = sanitizeSchemaNode(raw.additionalProperties, depth + 1, state);
    } else {
      schemaError('additionalProperties harus boolean atau schema');
    }
  }

  if (raw.items !== undefined) {
    out.items = sanitizeSchemaNode(raw.items, depth + 1, state);
  }

  for (const key of ['minItems', 'maxItems', 'minLength', 'maxLength'] as const) {
    const value = raw[key];
    if (value !== undefined) {
      if (typeof value !== 'number' || !Number.isInteger(value) || value < 0 || value > 1_000_000) {
        schemaError(`${key} harus integer 0..1000000`);
      }
      out[key] = value;
    }
  }

  for (const key of ['minimum', 'maximum'] as const) {
    const value = raw[key];
    if (value !== undefined) {
      if (typeof value !== 'number' || !Number.isFinite(value)) {
        schemaError(`${key} harus angka finite`);
      }
      out[key] = value;
    }
  }

  // Keyword di luar subset (pattern, oneOf, $ref, dll.) sengaja tidak diteruskan:
  // validasi lokal memakai subset aman, server tetap memvalidasi input sendiri.
  return out;
}

/**
 * Memvalidasi dan menyalin `inputSchema` MCP ke subset JSON Schema Velanawa.
 *
 * Root wajib bertipe `object`. Keyword yang tidak didukung validator lokal
 * dibuang (bukan dijalankan), sehingga tidak ada ReDoS/regex dari server.
 */
export function sanitizeToolInputSchema(raw: unknown): Readonly<Record<string, unknown>> {
  if (!isRecord(raw)) {
    schemaError('inputSchema harus objek JSON Schema');
  }

  if (raw.type !== 'object') {
    schemaError('root inputSchema harus bertipe "object"');
  }

  const state: SchemaState = { nodes: 0 };
  const sanitized = sanitizeSchemaNode(raw, 0, state);

  let serialized: string;
  try {
    serialized = JSON.stringify(sanitized);
  } catch {
    schemaError('inputSchema tidak dapat diserialisasi');
  }

  if (serialized.length > MAX_SCHEMA_CHARS) {
    schemaError(`inputSchema melebihi ${MAX_SCHEMA_CHARS} karakter`);
  }

  return sanitized;
}

/** Nama tool yang aman untuk registry Velanawa (`mcp_<server>_<tool>`). */
export function mcpToolName(
  serverId: string,
  toolName: string,
  options: { readonly forceHash?: boolean | undefined } = {},
): string {
  const slug = (value: string): string =>
    value
      .toLowerCase()
      .replace(/[^a-z0-9_]+/g, '_')
      .replace(/^_+|_+$/g, '');

  const serverPart = slug(serverId) || 'server';
  const toolPart = slug(toolName) || 'tool';
  const base = `mcp_${serverPart}_${toolPart}`;

  if (options.forceHash !== true && base.length <= 64) {
    return base;
  }

  const digest = createHash('sha256').update(`${serverId}\u0000${toolName}`, 'utf8').digest('hex');
  const short = digest.slice(0, 8);
  // 4 ("mcp_") + server + 1 ("_") + tool + 1 ("_") + 8 (hash) = 64 → 50 untuk server+tool.
  const available = 64 - 4 - 1 - 1 - 8;
  const serverShort = serverPart.slice(0, Math.min(serverPart.length, 16));
  const toolShort = toolPart.slice(0, Math.max(1, available - serverShort.length));
  return `mcp_${serverShort}_${toolShort}_${short}`;
}

function toolNameFromRaw(raw: unknown): string {
  if (isRecord(raw) && typeof raw.name === 'string' && raw.name.trim().length > 0) {
    return cleanText(raw.name, 128);
  }

  return '(tanpa nama)';
}

/** Memvalidasi satu tool hasil `tools/list` dan menyanasi schema-nya. */
export function parseDiscoveredTool(raw: unknown): McpDiscoveredTool {
  if (!isRecord(raw)) {
    throw new McpError('Definisi tool MCP harus berupa objek.', 'ERR_MCP_TOOL_INVALID');
  }

  if (typeof raw.name !== 'string' || !TOOL_NAME_PATTERN.test(raw.name)) {
    throw new McpError(
      'Nama tool MCP tidak valid (huruf, angka, _, ., :, -, maksimal 128 karakter).',
      'ERR_MCP_TOOL_INVALID',
    );
  }

  if (raw.description !== undefined && typeof raw.description !== 'string') {
    throw new McpError('Deskripsi tool MCP harus string.', 'ERR_MCP_TOOL_INVALID');
  }

  if (raw.title !== undefined && typeof raw.title !== 'string') {
    throw new McpError('Title tool MCP harus string.', 'ERR_MCP_TOOL_INVALID');
  }

  const description = raw.description === undefined ? '' : cleanText(raw.description, 1_500);
  const title = raw.title === undefined ? undefined : cleanText(raw.title, 200);
  const inputSchema = sanitizeToolInputSchema(raw.inputSchema);

  return {
    name: raw.name,
    ...(title === undefined ? {} : { title }),
    description,
    inputSchema,
  };
}

/** Mengambil nama tool mentah untuk diagnostik penolakan. */
export function describeRejectedTool(raw: unknown): string {
  return toolNameFromRaw(raw);
}

/**
 * Mengubah hasil `tools/call` MCP menjadi teks aman untuk model.
 *
 * Konten biner (image/audio) tidak pernah dimasukkan ke konteks; hanya
 * placeholder ringkas. Teks dibersihkan dari karakter kontrol dan di-redaksi.
 */
export function formatToolCallResult(
  raw: unknown,
  secrets: readonly string[] = [],
): McpToolCallOutcome {
  if (!isRecord(raw)) {
    protocolError('hasil tools/call harus objek');
  }

  const content = raw.content;
  if (content !== undefined && !Array.isArray(content)) {
    protocolError('content harus array');
  }
  if (Array.isArray(content) && content.length > MAX_CONTENT_ITEMS) {
    protocolError('content melebihi batas item');
  }

  if (raw.isError !== undefined && typeof raw.isError !== 'boolean') {
    protocolError('isError harus boolean');
  }

  const parts: string[] = [];
  let hasText = false;

  for (const item of Array.isArray(content) ? content : []) {
    if (!isRecord(item) || typeof item.type !== 'string') {
      protocolError('item konten tidak valid');
    }

    switch (item.type) {
      case 'text': {
        if (typeof item.text !== 'string') {
          protocolError('text content tanpa field text');
        }
        parts.push(item.text);
        hasText = true;
        break;
      }

      case 'image':
      case 'audio': {
        const mimeType =
          typeof item.mimeType === 'string' ? cleanText(item.mimeType, 100) : 'tidak diketahui';
        const bytes = typeof item.data === 'string' ? Math.floor((item.data.length * 3) / 4) : 0;
        parts.push(`[konten ${item.type} ${mimeType}: ${bytes} byte base64 tidak ditampilkan]`);
        break;
      }

      case 'resource_link': {
        const name = typeof item.name === 'string' ? cleanText(item.name, 200) : '(tanpa nama)';
        const uri = typeof item.uri === 'string' ? cleanText(item.uri, 500) : '(tanpa uri)';
        parts.push(`[tautan resource: ${name} <${uri}>]`);
        break;
      }

      case 'resource': {
        const resource = item.resource;
        if (!isRecord(resource)) {
          protocolError('resource tertanam tidak valid');
        }
        if (typeof resource.text === 'string') {
          parts.push(resource.text);
          hasText = true;
        } else {
          const uri =
            typeof resource.uri === 'string' ? cleanText(resource.uri, 500) : '(tanpa uri)';
          const mimeType =
            typeof resource.mimeType === 'string'
              ? cleanText(resource.mimeType, 100)
              : 'tidak diketahui';
          parts.push(`[resource tertanam ${uri} (${mimeType}) tanpa teks]`);
        }
        break;
      }

      default:
        parts.push(`[konten ${cleanText(item.type, 100)} tidak didukung]`);
        break;
    }
  }

  if (!hasText && raw.structuredContent !== undefined) {
    try {
      parts.push(JSON.stringify(raw.structuredContent));
    } catch {
      protocolError('structuredContent tidak dapat diserialisasi');
    }
  }

  const output = truncate(
    redact(sanitizeTerminal(parts.join('\n')), secrets).trim(),
    MAX_OUTPUT_CHARS,
  );
  return { output, isError: raw.isError === true };
}
