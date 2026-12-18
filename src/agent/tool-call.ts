// © 2026 Velanawa · Dibuat oleh Xavier · All Rights Reserved · VLNW-XVR-20261214

/** Batas kedalaman schema agar validasi tidak bisa dipakai untuk DoS. */
const MAX_SCHEMA_DEPTH = 32;

export type ToolArgumentsParse =
  | { readonly ok: true; readonly value: Readonly<Record<string, unknown>> }
  | { readonly ok: false; readonly reason: string };

/**
 * Mem-parse argumen tool call dari model.
 *
 * Argumen adalah data tidak tepercaya: hanya objek JSON yang diterima. String
 * kosong dianggap objek kosong (tool tanpa parameter), sedangkan JSON rusak,
 * array, dan nilai primitif ditolak dan tidak boleh dieksekusi.
 */
export function parseToolCallArguments(raw: string): ToolArgumentsParse {
  const trimmed = raw.trim();
  if (trimmed.length === 0) {
    return { ok: true, value: {} };
  }

  let parsed: unknown;
  try {
    parsed = JSON.parse(trimmed) as unknown;
  } catch {
    return { ok: false, reason: 'argumen bukan JSON valid' };
  }

  if (typeof parsed !== 'object' || parsed === null || Array.isArray(parsed)) {
    return { ok: false, reason: 'argumen harus berupa objek JSON' };
  }

  return { ok: true, value: parsed as Record<string, unknown> };
}

function isRecord(value: unknown): value is Record<string, unknown> {
  return typeof value === 'object' && value !== null && !Array.isArray(value);
}

function isType(value: unknown, type: string): boolean {
  switch (type) {
    case 'object':
      return isRecord(value);
    case 'array':
      return Array.isArray(value);
    case 'string':
      return typeof value === 'string';
    case 'number':
      return typeof value === 'number' && Number.isFinite(value);
    case 'integer':
      return typeof value === 'number' && Number.isInteger(value);
    case 'boolean':
      return typeof value === 'boolean';
    case 'null':
      return value === null;
    default:
      return false;
  }
}

/** Representasi stabil untuk membandingkan nilai pada `enum`. */
function canonical(value: unknown, depth = 0): string {
  if (depth > MAX_SCHEMA_DEPTH) {
    return '"[maksimum kedalaman]"';
  }

  if (Array.isArray(value)) {
    return `[${value.map((entry) => canonical(entry, depth + 1)).join(',')}]`;
  }

  if (isRecord(value)) {
    const keys = Object.keys(value).sort();
    return `{${keys
      .map((key) => `${JSON.stringify(key)}:${canonical(value[key], depth + 1)}`)
      .join(',')}}`;
  }

  return JSON.stringify(value) ?? 'null';
}

function checkValue(
  schema: unknown,
  value: unknown,
  path: string,
  depth: number,
  issues: string[],
): void {
  if (!isRecord(schema)) {
    return;
  }

  if (depth > MAX_SCHEMA_DEPTH) {
    issues.push(`${path}: schema terlalu dalam`);
    return;
  }

  const type = schema.type;
  if (typeof type === 'string') {
    if (!isType(value, type)) {
      issues.push(`${path}: harus bertipe ${type}`);
      return;
    }
  } else if (Array.isArray(type)) {
    const allowed = type.filter((entry): entry is string => typeof entry === 'string');
    if (allowed.length > 0 && !allowed.some((entry) => isType(value, entry))) {
      issues.push(`${path}: harus salah satu dari ${allowed.join(', ')}`);
      return;
    }
  }

  const enumValues = schema.enum;
  if (Array.isArray(enumValues)) {
    const expected = enumValues.map((entry) => canonical(entry));
    if (!expected.includes(canonical(value))) {
      issues.push(`${path}: nilai tidak termasuk enum yang diizinkan`);
    }
  }

  if (isRecord(value)) {
    const properties = isRecord(schema.properties) ? schema.properties : undefined;

    if (Array.isArray(schema.required)) {
      for (const name of schema.required) {
        if (typeof name === 'string' && !(name in value)) {
          issues.push(`${path}: properti wajib "${name}" tidak ada`);
        }
      }
    }

    if (properties !== undefined) {
      for (const [name, childSchema] of Object.entries(properties)) {
        if (name in value) {
          checkValue(childSchema, value[name], `${path}.${name}`, depth + 1, issues);
        }
      }
    }

    if (schema.additionalProperties === false) {
      const known = new Set(properties === undefined ? [] : Object.keys(properties));
      for (const name of Object.keys(value)) {
        if (!known.has(name)) {
          issues.push(`${path}: properti tidak dikenal "${name}"`);
        }
      }
    } else if (isRecord(schema.additionalProperties)) {
      const known = new Set(properties === undefined ? [] : Object.keys(properties));
      for (const name of Object.keys(value)) {
        if (!known.has(name)) {
          checkValue(
            schema.additionalProperties,
            value[name],
            `${path}.${name}`,
            depth + 1,
            issues,
          );
        }
      }
    }
  }

  if (Array.isArray(value)) {
    if (typeof schema.minItems === 'number' && value.length < schema.minItems) {
      issues.push(`${path}: minimal ${schema.minItems} item`);
    }
    if (typeof schema.maxItems === 'number' && value.length > schema.maxItems) {
      issues.push(`${path}: maksimal ${schema.maxItems} item`);
    }
    if (schema.items !== undefined) {
      for (const [index, entry] of value.entries()) {
        checkValue(schema.items, entry, `${path}[${index}]`, depth + 1, issues);
      }
    }
  }

  if (typeof value === 'string') {
    if (typeof schema.minLength === 'number' && value.length < schema.minLength) {
      issues.push(`${path}: minimal ${schema.minLength} karakter`);
    }
    if (typeof schema.maxLength === 'number' && value.length > schema.maxLength) {
      issues.push(`${path}: maksimal ${schema.maxLength} karakter`);
    }
  }

  if (typeof value === 'number') {
    if (typeof schema.minimum === 'number' && value < schema.minimum) {
      issues.push(`${path}: minimal ${schema.minimum}`);
    }
    if (typeof schema.maximum === 'number' && value > schema.maximum) {
      issues.push(`${path}: maksimal ${schema.maximum}`);
    }
  }
}

/**
 * Validasi subset JSON Schema yang dipakai tool Velanawa.
 *
 * Pattern regex sengaja tidak didukung agar schema tidak bisa memicu ReDoS.
 * Schema yang bukan objek dianggap tanpa batasan; tool tetap bertanggung jawab
 * memvalidasi inputnya sendiri sebagai lapisan kedua.
 */
export function validateToolInput(
  schema: Readonly<Record<string, unknown>>,
  value: Readonly<Record<string, unknown>>,
): readonly string[] {
  const issues: string[] = [];
  checkValue(schema, value, '$', 0, issues);
  return issues;
}
