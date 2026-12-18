// © 2026 Velanawa · Dibuat oleh Xavier · All Rights Reserved · VLNW-XVR-20261214

import { describe, expect, it } from 'vitest';

import { parseToolCallArguments, validateToolInput } from '../../src/agent/tool-call.js';

const schema: Record<string, unknown> = {
  type: 'object',
  properties: {
    path: { type: 'string', minLength: 1, maxLength: 10 },
    depth: { type: 'integer', minimum: 1, maximum: 5 },
    mode: { type: 'string', enum: ['read', 'write'] },
    tags: { type: 'array', items: { type: 'string' }, maxItems: 2 },
    options: {
      type: 'object',
      properties: { follow: { type: 'boolean' } },
      required: ['follow'],
      additionalProperties: false,
    },
  },
  required: ['path'],
  additionalProperties: false,
};

describe('parseToolCallArguments', () => {
  it('menerima objek JSON dan string kosong', () => {
    expect(parseToolCallArguments('{"path":"a"}')).toEqual({
      ok: true,
      value: { path: 'a' },
    });
    expect(parseToolCallArguments('   ')).toEqual({ ok: true, value: {} });
  });

  it('menolak JSON rusak, array, dan primitive tanpa melempar', () => {
    for (const raw of ['{"path":', '[1,2]', '"teks"', '42', 'null']) {
      const parsed = parseToolCallArguments(raw);
      expect(parsed.ok).toBe(false);
    }
  });
});

describe('validateToolInput', () => {
  it('menerima input sesuai schema', () => {
    expect(
      validateToolInput(schema, {
        path: 'src/a.ts',
        depth: 2,
        mode: 'read',
        tags: ['x'],
        options: { follow: true },
      }),
    ).toEqual([]);
  });

  it('melaporkan properti wajib, tipe, dan nilai di luar batas', () => {
    const issues = validateToolInput(schema, {
      path: '',
      depth: 9,
      mode: 'hapus',
      tags: ['a', 'b', 'c'],
    });

    expect(issues.some((issue) => issue.includes('path'))).toBe(true);
    expect(issues.some((issue) => issue.includes('depth'))).toBe(true);
    expect(issues.some((issue) => issue.includes('enum'))).toBe(true);
    expect(issues.some((issue) => issue.includes('tags'))).toBe(true);
  });

  it('menolak properti tambahan dan objek bersarang yang salah', () => {
    const issues = validateToolInput(schema, {
      path: 'ok',
      ekstra: true,
      options: { follow: 'ya' },
    });

    expect(issues.some((issue) => issue.includes('tidak dikenal'))).toBe(true);
    expect(issues.some((issue) => issue.includes('options.follow'))).toBe(true);
  });

  it('menolak input yang bukan objek', () => {
    const issues = validateToolInput(schema, { path: 12 });
    expect(issues).toContain('$.path: harus bertipe string');
  });

  it('membatasi kedalaman schema', () => {
    let nestedSchema: Record<string, unknown> = { type: 'string' };
    let nestedValue: Record<string, unknown> = {};
    for (let index = 0; index < 40; index += 1) {
      nestedSchema = { type: 'object', properties: { next: nestedSchema } };
      nestedValue = { next: nestedValue };
    }

    const issues = validateToolInput(nestedSchema, nestedValue);
    expect(issues.some((issue) => issue.includes('terlalu dalam'))).toBe(true);
  });
});
