// © 2026 Velanawa · Dibuat oleh Xavier · All Rights Reserved · VLNW-XVR-20261214

import { ProviderError, describeCategory } from '../../src/provider/errors.js';
import type {
  AdapterContext,
  ModelConfig,
  NormalizedEvent,
  NormalizedRequest,
  ProviderAdapter,
} from '../../src/provider/types.js';

/** Satu respons terprogram untuk model mock. */
export interface ScriptedResponse {
  readonly events?: readonly NormalizedEvent[];
  readonly error?: ProviderError;
  /** Bila true, error dilempar setelah event selesai (stream terputus). */
  readonly errorAfterEvents?: boolean;
  /** Bila true, adapter menunggu abort lalu melempar `cancelled`. */
  readonly holdUntilAbort?: boolean;
}

function waitForAbort(signal: AbortSignal | undefined): Promise<void> {
  if (signal === undefined) {
    return new Promise<void>(() => {
      // Sengaja tidak pernah selesai: test wajib mengirim signal.
    });
  }

  if (signal.aborted) {
    return Promise.resolve();
  }

  return new Promise<void>((resolve) => {
    signal.addEventListener('abort', () => resolve(), { once: true });
  });
}

/**
 * Model mock untuk test runtime.
 *
 * Setiap pemanggilan `stream` mengonsumsi satu respons berurutan, sehingga test
 * bisa memeriksa request kedua (berisi hasil tool) tanpa jaringan.
 */
export class ScriptedAdapter implements ProviderAdapter {
  readonly protocol = 'openai-chat' as const;
  readonly requests: NormalizedRequest[] = [];
  readonly #turns: readonly ScriptedResponse[];
  calls = 0;

  constructor(turns: readonly ScriptedResponse[]) {
    this.#turns = turns;
  }

  async *stream(
    request: NormalizedRequest,
    context: AdapterContext,
  ): AsyncGenerator<NormalizedEvent, void, unknown> {
    this.calls += 1;
    this.requests.push(request);

    const turn = this.#turns[this.calls - 1];
    if (turn === undefined) {
      throw new Error('ScriptedAdapter kehabisan respons terprogram.');
    }

    if (turn.holdUntilAbort === true) {
      await waitForAbort(context.signal);
      throw new ProviderError(describeCategory('cancelled'), { category: 'cancelled' });
    }

    if (turn.error !== undefined && turn.errorAfterEvents !== true) {
      throw turn.error;
    }

    for (const event of turn.events ?? []) {
      if (context.signal?.aborted === true) {
        throw new ProviderError(describeCategory('cancelled'), { category: 'cancelled' });
      }

      yield event;
    }

    if (turn.error !== undefined) {
      throw turn.error;
    }
  }

  listModels(_context: AdapterContext): Promise<readonly ModelConfig[] | undefined> {
    return Promise.resolve(undefined);
  }
}
