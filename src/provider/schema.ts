// © 2026 Velanawa · Dibuat oleh Xavier · All Rights Reserved · VLNW-XVR-20261214

import { z } from 'zod';

import { ProviderError } from './errors.js';
import { parseSecretRef } from './secret.js';
import {
  CONFIG_SCHEMA_VERSION,
  DEFAULT_RATE_LIMIT_COOLDOWN_MS,
  PROTOCOLS,
  type AppConfig,
  type ProviderConfig,
} from './types.js';
import { validateBaseUrl } from './url-policy.js';

const PROVIDER_ID = /^[a-z0-9][a-z0-9_-]{0,63}$/;
const HEADER_NAME = /^[!#$%&'*+\-.^_`|~0-9A-Za-z]+$/;
/** Teks tampilan tidak boleh membawa karakter kontrol/escape. */
// eslint-disable-next-line no-control-regex -- sengaja menolak karakter kontrol
const DISPLAY_TEXT = /^[^\u0000-\u001f\u007f-\u009f]+$/;

/** Header yang tidak boleh diatur pengguna karena membawa secret/protokol. */
export const RESERVED_HEADERS: readonly string[] = [
  'authorization',
  'proxy-authorization',
  'x-api-key',
  'cookie',
  'host',
  'content-length',
  'connection',
  'transfer-encoding',
  'upgrade',
  'te',
  'trailer',
  'expect',
];

const modelSchema = z
  .object({
    id: z.string().min(1).max(200).regex(DISPLAY_TEXT, 'model id mengandung karakter kontrol'),
    label: z
      .string()
      .min(1)
      .max(200)
      .regex(DISPLAY_TEXT, 'label model mengandung karakter kontrol')
      .optional(),
    contextWindow: z.number().int().positive().max(100_000_000).optional(),
    maxOutputTokens: z.number().int().positive().max(10_000_000).optional(),
    capabilities: z.array(z.string().min(1).max(50)).max(32).optional(),
  })
  .strict();

const providerSchema = z
  .object({
    id: z.string().regex(PROVIDER_ID, 'id provider harus huruf kecil, angka, - atau _'),
    name: z
      .string()
      .min(1)
      .max(120)
      .regex(DISPLAY_TEXT, 'nama provider mengandung karakter kontrol'),
    protocol: z.enum(PROTOCOLS),
    baseUrl: z.string().min(1).max(2048),
    apiKeyRef: z.string().max(200),
    headers: z.record(z.string().max(100), z.string().max(4096)).default({}),
    timeoutMs: z.number().int().min(1_000).max(600_000),
    models: z.array(modelSchema).default([]),
    enabled: z.boolean().default(true),
    allowInsecureHttp: z.boolean().default(false),
    allowPrivateNetwork: z.boolean().default(false),
  })
  .strict()
  .superRefine((provider, ctx) => {
    for (const [name, value] of Object.entries(provider.headers)) {
      if (!HEADER_NAME.test(name)) {
        ctx.addIssue({
          code: 'custom',
          path: ['headers', name],
          message: `nama header tidak valid: ${name}`,
        });
      }

      if (RESERVED_HEADERS.includes(name.toLowerCase())) {
        ctx.addIssue({
          code: 'custom',
          path: ['headers', name],
          message: `header ${name} tidak boleh diatur; secret dikelola Velanawa`,
        });
      }

      if (/[\r\n]/.test(value)) {
        ctx.addIssue({
          code: 'custom',
          path: ['headers', name],
          message: 'nilai header tidak boleh berisi baris baru',
        });
      }
    }

    try {
      validateBaseUrl(provider.baseUrl, {
        allowInsecureHttp: provider.allowInsecureHttp,
        allowPrivateNetwork: provider.allowPrivateNetwork,
      });
    } catch (error) {
      ctx.addIssue({
        code: 'custom',
        path: ['baseUrl'],
        message: error instanceof Error ? error.message : 'baseUrl tidak valid',
      });
    }

    try {
      parseSecretRef(provider.apiKeyRef);
    } catch (error) {
      ctx.addIssue({
        code: 'custom',
        path: ['apiKeyRef'],
        message: error instanceof Error ? error.message : 'apiKeyRef tidak valid',
      });
    }
  });

const defaultModelSchema = z
  .object({
    providerId: z.string().min(1).regex(DISPLAY_TEXT, 'provider id mengandung karakter kontrol'),
    modelId: z.string().min(1).regex(DISPLAY_TEXT, 'model id mengandung karakter kontrol'),
  })
  .strict();

const fallbackEntrySchema = z
  .object({
    providerId: z.string().min(1).regex(DISPLAY_TEXT, 'provider id mengandung karakter kontrol'),
    modelId: z.string().min(1).regex(DISPLAY_TEXT, 'model id mengandung karakter kontrol'),
    priority: z.number().int().min(1).max(100).default(1),
  })
  .strict();

export const routingSchema = z
  .object({
    fallback: z.array(fallbackEntrySchema).max(16).default([]),
    rateLimitCooldownMs: z
      .number()
      .int()
      .min(0)
      .max(3_600_000)
      .default(DEFAULT_RATE_LIMIT_COOLDOWN_MS),
  })
  .strict();

export const appConfigSchema = z
  .object({
    schemaVersion: z.literal(CONFIG_SCHEMA_VERSION),
    defaultModel: defaultModelSchema.nullable().default(null),
    providers: z.array(providerSchema).default([]),
    routing: routingSchema.default({
      fallback: [],
      rateLimitCooldownMs: DEFAULT_RATE_LIMIT_COOLDOWN_MS,
    }),
  })
  .strict()
  .superRefine((config, ctx) => {
    const seen = new Set<string>();

    for (const [index, provider] of config.providers.entries()) {
      if (seen.has(provider.id)) {
        ctx.addIssue({
          code: 'custom',
          path: ['providers', index, 'id'],
          message: `id provider duplikat: ${provider.id}`,
        });
      }
      seen.add(provider.id);

      const seenModels = new Set<string>();
      for (const [modelIndex, model] of provider.models.entries()) {
        if (seenModels.has(model.id)) {
          ctx.addIssue({
            code: 'custom',
            path: ['providers', index, 'models', modelIndex, 'id'],
            message: `model duplikat pada provider ${provider.id}: ${model.id}`,
          });
        }
        seenModels.add(model.id);
      }
    }

    if (config.defaultModel !== null && !seen.has(config.defaultModel.providerId)) {
      ctx.addIssue({
        code: 'custom',
        path: ['defaultModel', 'providerId'],
        message: `defaultModel menunjuk provider yang tidak ada: ${config.defaultModel.providerId}`,
      });
    }

    // Fallback wajib menunjuk provider/model yang benar-benar ada dan tidak
    // boleh menunjuk provider yang nonaktif (tidak akan pernah dipakai).
    const seenFallbacks = new Set<string>();
    for (const [index, entry] of config.routing.fallback.entries()) {
      const provider = config.providers.find((candidate) => candidate.id === entry.providerId);
      if (provider === undefined) {
        ctx.addIssue({
          code: 'custom',
          path: ['routing', 'fallback', index, 'providerId'],
          message: `fallback menunjuk provider yang tidak ada: ${entry.providerId}`,
        });
        continue;
      }

      if (!provider.enabled) {
        ctx.addIssue({
          code: 'custom',
          path: ['routing', 'fallback', index, 'providerId'],
          message: `fallback menunjuk provider nonaktif: ${entry.providerId}`,
        });
      }

      if (!provider.models.some((model) => model.id === entry.modelId)) {
        ctx.addIssue({
          code: 'custom',
          path: ['routing', 'fallback', index, 'modelId'],
          message: `model tidak dikenal pada provider ${entry.providerId}: ${entry.modelId}`,
        });
      }

      const key = `${entry.providerId}/${entry.modelId}`;
      if (seenFallbacks.has(key)) {
        ctx.addIssue({
          code: 'custom',
          path: ['routing', 'fallback', index],
          message: `fallback duplikat: ${key}`,
        });
      }
      seenFallbacks.add(key);
    }
  });

function describeIssues(issues: readonly z.core.$ZodIssue[]): string[] {
  return issues.map((issue) => {
    const path = issue.path.length > 0 ? issue.path.join('.') : '(root)';
    return `${path}: ${issue.message}`;
  });
}

function configError(issues: readonly z.core.$ZodIssue[]): ProviderError {
  const messages = describeIssues(issues);
  return new ProviderError(`Konfigurasi tidak valid: ${messages.join('; ')}`, {
    category: 'invalid_configuration',
    code: 'ERR_PROVIDER_CONFIG_INVALID',
    details: { issues: messages },
  });
}

/** Memvalidasi satu provider dan mengembalikan nilai bertipe. */
export function parseProviderConfig(input: unknown): ProviderConfig {
  const result = providerSchema.safeParse(input);
  if (!result.success) {
    throw configError(result.error.issues);
  }

  return result.data;
}

/** Memvalidasi seluruh `config.json`. */
export function parseAppConfig(input: unknown): AppConfig {
  const result = appConfigSchema.safeParse(input);
  if (!result.success) {
    throw configError(result.error.issues);
  }

  return result.data;
}

/** Daftar pesan validasi tanpa melempar error (dipakai `doctor`). */
export function validateAppConfig(input: unknown): readonly string[] {
  const result = appConfigSchema.safeParse(input);
  return result.success ? [] : describeIssues(result.error.issues);
}
