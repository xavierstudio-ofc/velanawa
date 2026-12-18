// © 2026 Velanawa · Dibuat oleh Xavier · All Rights Reserved · VLNW-XVR-20261214

import { ProviderError } from '../errors.js';
import { readLimitedText, requestHttp, streamFailure, type HttpResponse } from '../http.js';
import { Redactor } from '../redact.js';
import { parseSse } from '../sse.js';
import type {
  AdapterContext,
  ModelConfig,
  NormalizedEvent,
  NormalizedRequest,
  ProviderAdapter,
  StopReason,
} from '../types.js';
import { joinEndpoint } from '../url-policy.js';
import {
  asArray,
  asNumber,
  asRecord,
  asString,
  ensureResponseOk,
  isEventStream,
  isRecord,
  mapStopReason,
  parseJson,
  parseToolArguments,
} from './util.js';

const MAX_BYTES = 5 * 1024 * 1024;

interface ToolCallAccumulator {
  id: string;
  name: string;
  arguments: string;
}

function buildHeaders(context: AdapterContext): Record<string, string> {
  return {
    'content-type': 'application/json',
    accept: 'application/json',
    ...(context.apiKey.length === 0 ? {} : { authorization: `Bearer ${context.apiKey}` }),
    ...context.config.headers,
  };
}

function buildBody(request: NormalizedRequest, stream: boolean): Record<string, unknown> {
  const messages: unknown[] = [];

  if (request.system !== undefined && request.system.trim().length > 0) {
    messages.push({ role: 'system', content: request.system });
  }

  for (const message of request.messages) {
    if (message.role === 'tool') {
      messages.push({
        role: 'tool',
        tool_call_id: message.toolCallId ?? '',
        content: message.content,
      });
      continue;
    }

    if (message.role === 'assistant' && (message.toolCalls?.length ?? 0) > 0) {
      messages.push({
        role: 'assistant',
        content: message.content,
        tool_calls: (message.toolCalls ?? []).map((call) => ({
          id: call.id,
          type: 'function',
          function: { name: call.name, arguments: call.arguments },
        })),
      });
      continue;
    }

    messages.push({ role: message.role, content: message.content });
  }

  const body: Record<string, unknown> = { model: request.model, messages, stream };
  if (stream) {
    body.stream_options = { include_usage: true };
  }

  if ((request.tools?.length ?? 0) > 0) {
    body.tools = (request.tools ?? []).map((tool) => ({
      type: 'function',
      function: {
        name: tool.name,
        description: tool.description,
        parameters: tool.inputSchema,
      },
    }));
  }

  if (request.maxTokens !== undefined) body.max_tokens = request.maxTokens;
  if (request.temperature !== undefined) body.temperature = request.temperature;

  return body;
}

function httpOptions(context: AdapterContext) {
  return {
    timeoutMs: context.config.timeoutMs,
    maxResponseBytes: context.maxResponseBytes ?? MAX_BYTES,
    allowInsecureHttp: context.config.allowInsecureHttp,
    allowPrivateNetwork: context.config.allowPrivateNetwork,
    ...(context.signal === undefined ? {} : { signal: context.signal }),
    ...(context.lookup === undefined ? {} : { lookup: context.lookup }),
  };
}

/** Adapter OpenAI-compatible Chat Completions. */
export class OpenAiChatAdapter implements ProviderAdapter {
  readonly protocol = 'openai-chat' as const;

  async *stream(
    request: NormalizedRequest,
    context: AdapterContext,
  ): AsyncGenerator<NormalizedEvent, void, unknown> {
    const redactor = new Redactor().addSecret(context.apiKey);
    const wantsStream = request.stream !== false;
    const response = await requestHttp({
      url: joinEndpoint(context.config.baseUrl, 'chat/completions'),
      method: 'POST',
      headers: buildHeaders(context),
      body: JSON.stringify(buildBody(request, wantsStream)),
      ...httpOptions(context),
    });

    try {
      await ensureResponseOk(response, redactor);

      const maxBytes = context.maxResponseBytes ?? MAX_BYTES;

      if (wantsStream && isEventStream(response.headers.get('content-type'))) {
        yield* this.streamSse(response, request, maxBytes);
        return;
      }

      yield* this.streamSingle(response, request, maxBytes);
    } finally {
      response.dispose();
    }
  }

  private async *streamSingle(
    response: HttpResponse,
    request: NormalizedRequest,
    maxBytes: number,
  ): AsyncGenerator<NormalizedEvent, void, unknown> {
    const text = await readLimitedText(response, maxBytes);
    const payload = parseJson(text, 'chat.completions');
    if (!isRecord(payload)) {
      throw new ProviderError('Respons Chat Completions tidak berbentuk objek.', {
        category: 'malformed_response',
        code: 'ERR_PROVIDER_MALFORMED_RESPONSE',
      });
    }

    const model = asString(payload.model) ?? request.model;
    yield { type: 'message_start', model };

    const choice = asRecord(asArray(payload.choices)?.[0]);
    const message = asRecord(choice?.message);
    const content = asString(message?.content);
    if (content !== undefined && content.length > 0) {
      yield { type: 'text_delta', text: content };
    }

    const toolCalls = asArray(message?.tool_calls) ?? [];
    for (const [index, raw] of toolCalls.entries()) {
      const call = asRecord(raw);
      if (call === undefined) continue;
      const rawFunction = asRecord(call.function);
      const id = asString(call.id) ?? `tool_${index}`;
      const name = asString(rawFunction?.name) ?? 'unknown';
      const args = asString(rawFunction?.arguments) ?? '';
      yield { type: 'tool_call_start', id, name };
      yield { type: 'tool_call_end', ...toolCallEnd(id, name, args) };
    }

    yield* usageEvents(payload.usage);
    yield { type: 'message_end', stopReason: mapStopReason(asString(choice?.finish_reason)) };
  }

  private async *streamSse(
    response: HttpResponse,
    request: NormalizedRequest,
    maxBytes: number,
  ): AsyncGenerator<NormalizedEvent, void, unknown> {
    const accumulators = new Map<number, ToolCallAccumulator>();
    let stopReason: StopReason | undefined;
    let finished = false;

    yield { type: 'message_start', model: request.model };

    try {
      for await (const event of parseSse(response.body, { maxBytes })) {
        if (event.data === '[DONE]') {
          finished = true;
          break;
        }

        const payload = parseJson(event.data, 'chat.completions chunk');
        if (!isRecord(payload)) {
          continue;
        }

        const choice = asRecord(asArray(payload.choices)?.[0]);
        const delta = asRecord(choice?.delta);

        const content = asString(delta?.content);
        if (content !== undefined && content.length > 0) {
          yield { type: 'text_delta', text: content };
        }

        for (const rawCall of asArray(delta?.tool_calls) ?? []) {
          const call = asRecord(rawCall);
          if (call === undefined) continue;
          const index = asNumber(call.index) ?? 0;
          const rawFunction = asRecord(call.function);
          const deltaArguments = asString(rawFunction?.arguments) ?? '';

          let accumulator = accumulators.get(index);
          if (accumulator === undefined) {
            accumulator = {
              id: asString(call.id) ?? `tool_${index}`,
              name: asString(rawFunction?.name) ?? 'unknown',
              arguments: '',
            };
            accumulators.set(index, accumulator);
            yield { type: 'tool_call_start', id: accumulator.id, name: accumulator.name };
          }

          if (deltaArguments.length > 0) {
            accumulator.arguments += deltaArguments;
            yield {
              type: 'tool_call_delta',
              id: accumulator.id,
              argumentsDelta: deltaArguments,
            };
          }
        }

        const finish = asString(choice?.finish_reason);
        if (finish !== undefined) {
          stopReason = mapStopReason(finish);
          finished = true;
        }

        yield* usageEvents(payload.usage);
      }
    } catch (error) {
      throw streamFailure(error, response);
    }

    if (!finished) {
      throw new ProviderError('Stream berakhir tanpa penanda selesai.', {
        category: 'stream_interrupted',
        code: 'ERR_PROVIDER_STREAM_INTERRUPTED',
      });
    }

    for (const accumulator of accumulators.values()) {
      yield {
        type: 'tool_call_end',
        ...toolCallEnd(accumulator.id, accumulator.name, accumulator.arguments),
      };
      if (parseToolArguments(accumulator.arguments) === null) {
        yield {
          type: 'provider_error',
          category: 'malformed_tool_call',
          message: `Argumen tool ${accumulator.name} bukan JSON valid dan tidak boleh dijalankan.`,
          retryable: false,
        };
      }
    }

    yield {
      type: 'message_end',
      stopReason: stopReason ?? (accumulators.size > 0 ? 'tool_calls' : 'stop'),
    };
  }

  async listModels(context: AdapterContext): Promise<readonly ModelConfig[] | undefined> {
    const redactor = new Redactor().addSecret(context.apiKey);
    const response = await requestHttp({
      url: joinEndpoint(context.config.baseUrl, 'models'),
      method: 'GET',
      headers: { ...buildHeaders(context), accept: 'application/json' },
      ...httpOptions(context),
    });

    try {
      if ([404, 405, 501].includes(response.status)) {
        return undefined;
      }

      await ensureResponseOk(response, redactor);
      const text = await readLimitedText(response, MAX_BYTES);
      const payload = parseJson(text, 'models');
      const data = asArray(isRecord(payload) ? payload.data : undefined) ?? [];

      const models: ModelConfig[] = [];
      for (const entry of data) {
        if (!isRecord(entry)) continue;
        const id = asString(entry.id);
        if (id === undefined || id.length === 0) continue;
        const label = asString(entry.display_name);
        models.push(label === undefined ? { id } : { id, label });
      }

      return models;
    } finally {
      response.dispose();
    }
  }
}

function toolCallEnd(
  id: string,
  name: string,
  rawArguments: string,
): {
  id: string;
  name: string;
  arguments: string;
  parsedArguments: Record<string, unknown> | null;
} {
  return { id, name, arguments: rawArguments, parsedArguments: parseToolArguments(rawArguments) };
}

function* usageEvents(usage: unknown): Generator<NormalizedEvent, void, unknown> {
  if (!isRecord(usage)) {
    return;
  }

  const inputTokens = asNumber(usage.prompt_tokens) ?? asNumber(usage.input_tokens);
  const outputTokens = asNumber(usage.completion_tokens) ?? asNumber(usage.output_tokens);

  if (inputTokens === undefined && outputTokens === undefined) {
    return;
  }

  yield {
    type: 'usage',
    ...(inputTokens === undefined ? {} : { inputTokens }),
    ...(outputTokens === undefined ? {} : { outputTokens }),
  };
}
