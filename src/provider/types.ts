// © 2026 Velanawa · Dibuat oleh Xavier · All Rights Reserved · VLNW-XVR-20261214

/** Protokol endpoint yang didukung pada Rilis stabil. */
export const PROTOCOLS = ['openai-chat', 'anthropic-messages'] as const;

export type Protocol = (typeof PROTOCOLS)[number];

/** Satu model yang dikenal pada sebuah provider. */
export interface ModelConfig {
  /** ID persis dari provider; tidak boleh dikarang. */
  readonly id: string;
  /** Label tampilan opsional. */
  readonly label?: string | undefined;
  /** Batas konteks hanya bila diketahui. */
  readonly contextWindow?: number | undefined;
  /** Batas output hanya bila diketahui. */
  readonly maxOutputTokens?: number | undefined;
  /** Capability yang sudah diuji, misalnya `tools` atau `streaming`. */
  readonly capabilities?: readonly string[] | undefined;
}

/** Konfigurasi satu provider; tidak pernah berisi secret plaintext. */
export interface ProviderConfig {
  readonly id: string;
  readonly name: string;
  readonly protocol: Protocol;
  /** Basis API tanpa trailing slash, mis. `https://api.openai.com/v1`. */
  readonly baseUrl: string;
  /** Referensi secret, mis. `env:OPENAI_API_KEY`. */
  readonly apiKeyRef: string;
  readonly headers: Readonly<Record<string, string>>;
  readonly timeoutMs: number;
  readonly models: readonly ModelConfig[];
  readonly enabled: boolean;
  /** Mengizinkan HTTP hanya untuk loopback (development). */
  readonly allowInsecureHttp: boolean;
  /** Mengizinkan endpoint di private network (kecuali metadata cloud). */
  readonly allowPrivateNetwork: boolean;
}

export interface DefaultModel {
  readonly providerId: string;
  readonly modelId: string;
}

/** Satu baris fallback: dipakai bila model aktif gagal sementara. */
export interface FallbackEntry {
  readonly providerId: string;
  readonly modelId: string;
  /** Nomor urutan; lebih kecil = lebih dulu dicoba. Default `1`. */
  readonly priority?: number | undefined;
}

export interface RoutingConfig {
  /** Candidate fallback setelah model aktif; kosong = tanpa fallback. */
  readonly fallback: readonly FallbackEntry[];
  /** Cooldown per provider setelah `429 rate_limited` (ms). */
  readonly rateLimitCooldownMs: number;
}

/** Isi `config.json` yang ditulis Velanawa. */
export interface AppConfig {
  readonly schemaVersion: 1;
  readonly defaultModel: DefaultModel | null;
  readonly providers: readonly ProviderConfig[];
  readonly routing: RoutingConfig;
}

export const CONFIG_SCHEMA_VERSION = 1;

export const DEFAULT_RATE_LIMIT_COOLDOWN_MS = 30_000;

export const DEFAULT_CONFIG: AppConfig = Object.freeze({
  schemaVersion: CONFIG_SCHEMA_VERSION,
  defaultModel: null,
  providers: [],
  routing: Object.freeze({
    fallback: [],
    rateLimitCooldownMs: DEFAULT_RATE_LIMIT_COOLDOWN_MS,
  }),
});

/** Peran pesan pada permintaan yang dinormalisasi. */
export type MessageRole = 'system' | 'user' | 'assistant' | 'tool';

export interface NormalizedToolCall {
  readonly id: string;
  readonly name: string;
  /** Argumen JSON mentah dari provider. */
  readonly arguments: string;
}

export interface NormalizedMessage {
  readonly role: MessageRole;
  readonly content: string;
  /** Wajib untuk pesan `tool`: ID tool call yang dijawab. */
  readonly toolCallId?: string;
  readonly toolCalls?: readonly NormalizedToolCall[];
}

export interface NormalizedTool {
  readonly name: string;
  readonly description: string;
  readonly inputSchema: Readonly<Record<string, unknown>>;
}

export interface NormalizedRequest {
  readonly model: string;
  readonly system?: string;
  readonly messages: readonly NormalizedMessage[];
  readonly tools?: readonly NormalizedTool[];
  readonly maxTokens?: number;
  readonly temperature?: number;
  /** Default `true`; `false` memakai respons JSON tunggal. */
  readonly stream?: boolean;
}

export type StopReason = 'stop' | 'length' | 'tool_calls' | 'content_filter' | 'unknown';

/** Event internal yang seragam untuk semua provider. */
export type NormalizedEvent =
  | { readonly type: 'message_start'; readonly model: string }
  | { readonly type: 'text_delta'; readonly text: string }
  | { readonly type: 'tool_call_start'; readonly id: string; readonly name: string }
  | {
      readonly type: 'tool_call_delta';
      readonly id: string;
      readonly argumentsDelta: string;
    }
  | {
      readonly type: 'tool_call_end';
      readonly id: string;
      readonly name: string;
      readonly arguments: string;
      /** `null` bila argumen bukan JSON valid; runtime wajib menolak eksekusi. */
      readonly parsedArguments: Readonly<Record<string, unknown>> | null;
    }
  | {
      readonly type: 'usage';
      readonly inputTokens?: number;
      readonly outputTokens?: number;
    }
  | { readonly type: 'message_end'; readonly stopReason: StopReason }
  | {
      readonly type: 'provider_error';
      readonly category: string;
      readonly message: string;
      readonly retryable: boolean;
    };

/** Konteks pemanggilan adapter (secret sudah di-resolve, tidak disimpan). */
export interface AdapterContext {
  readonly config: ProviderConfig;
  readonly apiKey: string;
  readonly signal?: AbortSignal;
  /** Hook resolusi DNS untuk pengujian; default `dns.lookup(host, { all: true })`. */
  readonly lookup?: (
    hostname: string,
  ) => Promise<readonly { readonly address: string; readonly family: number }[]>;
  readonly maxResponseBytes?: number;
}

/** Kontrak adapter provider. */
export interface ProviderAdapter {
  readonly protocol: Protocol;
  stream(
    request: NormalizedRequest,
    context: AdapterContext,
  ): AsyncGenerator<NormalizedEvent, void, unknown>;
  listModels(context: AdapterContext): Promise<readonly ModelConfig[] | undefined>;
}
