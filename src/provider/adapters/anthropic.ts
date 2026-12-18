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
const DEFAULT_ANTHROPIC_VERSION = '2023-06-01';

interface BlockState {
  readonly kind: 'text' | 'tool';
  readonly id: string;
  readonly name: string;
  arguments: string;
}

interface AnthropicMessage {
  readonly role: 'user' | 'assistant';
  readonly content: unknown[];
}

function buildHeaders(context: AdapterContext): Record<string, string> {
  return {
    'content-type': 'application/json',
    accept: 'application/json',
    'anthropic-version': DEFAULT_ANTHROPIC_VERSION,
    ...context.config.headers,
    // Secret selalu diambil dari referensi, tidak bisa ditimpa header custom.
    // Endpoint tanpa auth (gateway lokal) tidak mengirim header key sama sekali.
    ...(context.apiKey.length === 0 ? {} : { 'x-api-key': context.apiKey }),
  };
}

function buildMessages(request: NormalizedRequest): AnthropicMessage[] {
  const messages: AnthropicMessage[] = [];
  let mergeToolResult = false;

  for (const message of request.messages) {
    if (message.role === 'system') {
      continue;
    }

    if (message.role === 'tool') {
      const block = {
        type: 'tool_result',
        tool_use_id: message.toolCallId ?? '',
        content: message.content,
      };

      if (mergeToolResult) {
        messages[messages.length - 1]?.content.push(block);
      } else {
        messages.push({ role: 'user', content: [block] });
        mergeToolResult = true;
      }

      continue;
    }

    mergeToolResult = false;

    if (message.role === 'assistant') {
      const blocks: unknown[] = [];
      if (message.content.length > 0) {
        blocks.push({ type: 'text', text: message.content });
      }

      for (const call of message.toolCalls ?? []) {
        blocks.push({
          type: 'tool_use',
          id: call.id,
          name: call.name,
          input: parseToolArguments(call.arguments) ?? {},
        });
      }

      if (blocks.length > 0) {
        messages.push({ role: 'assistant', content: blocks });
      }

      continue;
    }

    messages.push({ role: 'user', content: [{ type: 'text', text: message.content }] });
  }

  return messages;
}

function buildBody(request: NormalizedRequest, stream: boolean): Record<string, unknown> {
  const body: Record<string, unknown> = {
    model: request.model,
    max_tokens: request.maxTokens ?? 1024,
    messages: buildMessages(request),
    stream,
  };

  if (request.system !== undefined && request.system.trim().length > 0) {
    body.system = request.system;
  }

  if (request.temperature !== undefined) {
    body.temperature = request.temperature;
  }

  if ((request.tools?.length ?? 0) > 0) {
    body.tools = (request.tools ?? []).map((tool) => ({
      name: tool.name,
      description: tool.description,
      input_schema: tool.inputSchema,
    }));
  }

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

function usageEvents(usage: unknown): readonly NormalizedEvent[] {
  const record = asRecord(usage);
  if (record === undefined) {
    return [];
  }

  const inputTokens = asNumber(record.input_tokens);
  const outputTokens = asNumber(record.output_tokens);

  if (inputTokens === undefined && outputTokens === undefined) {
    return [];
  }

  return [
    {
      type: 'usage',
      ...(inputTokens === undefined ? {} : { inputTokens }),
      ...(outputTokens === undefined ? {} : { outputTokens }),
    },
  ];
}

function toolCallEndEvents(id: string, name: string, rawArguments: string): NormalizedEvent[] {
  const parsed = parseToolArguments(rawArguments);
  const events: NormalizedEvent[] = [
    {
      type: 'tool_call_end',
      id,
      name,
      arguments: rawArguments,
      parsedArguments: parsed,
    },
  ];

  if (parsed === null) {
    events.push({
      type: 'provider_error',
      category: 'malformed_tool_call',
      message: `Argumen tool ${name} bukan JSON valid dan tidak boleh dijalankan.`,
      retryable: false,
    });
  }

  return events;
}

function anthropicError(type: string | undefined, message: string | undefined): ProviderError {
  const detail = message === undefined ? '' : `: ${message}`;

  switch (type) {
    case 'authentication_error':
      return new ProviderError(`Autentikasi gagal${detail}`, { category: 'authentication' });
    case 'permission_error':
      return new ProviderError(`Akses ditolak${detail}`, { category: 'forbidden' });
    case 'not_found_error':
      return new ProviderError(`Tidak ditemukan${detail}`, { category: 'not_found' });
    case 'rate_limit_error':
      return new ProviderError(`Rate limit tercapai${detail}`, { category: 'rate_limited' });
    case 'request_too_large':
      return new ProviderError(`Payload terlalu besar${detail}`, { category: 'payload_too_large' });
    case 'invalid_request_error':
      return new ProviderError(`Permintaan tidak valid${detail}`, { category: 'bad_request' });
    case 'overloaded_error':
    case 'api_error':
      return new ProviderError(`Endpoint mengalami error${detail}`, { category: 'server_error' });
    default:
      return new ProviderError(`Error provider${detail}`, { category: 'malformed_response' });
  }
}

/** Adapter Anthropic Messages. */
export class AnthropicMessagesAdapter implements ProviderAdapter {
  readonly protocol = 'anthropic-messages' as const;

  async *stream(
    request: NormalizedRequest,
    context: AdapterContext,
  ): AsyncGenerator<NormalizedEvent, void, unknown> {
    const redactor = new Redactor().addSecret(context.apiKey);
    const wantsStream = request.stream !== false;
    const response = await requestHttp({
      url: joinEndpoint(context.config.baseUrl, 'messages'),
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
    const payload = parseJson(text, 'anthropic messages');
    if (!isRecord(payload)) {
      throw new ProviderError('Respons Messages tidak berbentuk objek.', {
        category: 'malformed_response',
        code: 'ERR_PROVIDER_MALFORMED_RESPONSE',
      });
    }

    yield { type: 'message_start', model: asString(payload.model) ?? request.model };

    for (const rawBlock of asArray(payload.content) ?? []) {
      const block = asRecord(rawBlock);
      const blockType = asString(block?.type);

      if (blockType === 'text') {
        const content = asString(block?.text) ?? '';
        if (content.length > 0) {
          yield { type: 'text_delta', text: content };
        }
        continue;
      }

      if (blockType === 'tool_use') {
        const id = asString(block?.id) ?? 'tool_0';
        const name = asString(block?.name) ?? 'unknown';
        const rawArguments = JSON.stringify(block?.input ?? {});
        yield { type: 'tool_call_start', id, name };
        yield* toolCallEndEvents(id, name, rawArguments);
      }
    }

    for (const event of usageEvents(payload.usage)) {
      yield event;
    }

    yield { type: 'message_end', stopReason: mapStopReason(asString(payload.stop_reason)) };
  }

  private async *streamSse(
    response: HttpResponse,
    request: NormalizedRequest,
    maxBytes: number,
  ): AsyncGenerator<NormalizedEvent, void, unknown> {
    const blocks = new Map<number, BlockState>();
    let stopReason: StopReason | undefined;
    let finished = false;

    yield { type: 'message_start', model: request.model };

    try {
      for await (const sseEvent of parseSse(response.body, { maxBytes })) {
        const payload = parseJson(sseEvent.data, `anthropic ${sseEvent.event ?? 'event'}`);
        if (!isRecord(payload)) {
          continue;
        }

        const type = asString(payload.type) ?? sseEvent.event;

        switch (type) {
          case 'message_start': {
            const message = asRecord(payload.message);
            const model = asString(message?.model);
            if (model !== undefined) {
              yield { type: 'message_start', model };
            }
            for (const event of usageEvents(message?.usage)) {
              yield event;
            }
            break;
          }

          case 'content_block_start': {
            const index = asNumber(payload.index) ?? 0;
            const block = asRecord(payload.content_block);
            if (asString(block?.type) === 'tool_use') {
              const id = asString(block?.id) ?? `tool_${index}`;
              const name = asString(block?.name) ?? 'unknown';
              blocks.set(index, { kind: 'tool', id, name, arguments: '' });
              yield { type: 'tool_call_start', id, name };
            } else {
              blocks.set(index, { kind: 'text', id: '', name: '', arguments: '' });
            }
            break;
          }

          case 'content_block_delta': {
            const index = asNumber(payload.index) ?? 0;
            const delta = asRecord(payload.delta);
            const deltaType = asString(delta?.type);
            const block = blocks.get(index);

            if (deltaType === 'text_delta') {
              const text = asString(delta?.text) ?? '';
              if (text.length > 0) {
                yield { type: 'text_delta', text };
              }
            } else if (deltaType === 'input_json_delta' && block?.kind === 'tool') {
              const partial = asString(delta?.partial_json) ?? '';
              if (partial.length > 0) {
                block.arguments += partial;
                yield {
                  type: 'tool_call_delta',
                  id: block.id,
                  argumentsDelta: partial,
                };
              }
            }
            break;
          }

          case 'content_block_stop': {
            const index = asNumber(payload.index) ?? 0;
            const block = blocks.get(index);
            if (block?.kind === 'tool') {
              yield* toolCallEndEvents(block.id, block.name, block.arguments);
            }
            break;
          }

          case 'message_delta': {
            const delta = asRecord(payload.delta);
            const reason = asString(delta?.stop_reason);
            if (reason !== undefined) {
              stopReason = mapStopReason(reason);
            }
            for (const event of usageEvents(payload.usage)) {
              yield event;
            }
            finished = true;
            break;
          }

          case 'message_stop':
            finished = true;
            break;

          case 'ping':
            break;

          case 'error': {
            const error = asRecord(payload.error);
            throw anthropicError(asString(error?.type), asString(error?.message));
          }

          default:
            break;
        }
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

    yield { type: 'message_end', stopReason: stopReason ?? 'stop' };
  }

  async listModels(context: AdapterContext): Promise<readonly ModelConfig[] | undefined> {
    const redactor = new Redactor().addSecret(context.apiKey);
    const response = await requestHttp({
      url: joinEndpoint(context.config.baseUrl, 'models'),
      method: 'GET',
      headers: buildHeaders(context),
      ...httpOptions(context),
    });

    try {
      if ([404, 405, 501].includes(response.status)) {
        return undefined;
      }

      await ensureResponseOk(response, redactor);
      const text = await readLimitedText(response, MAX_BYTES);
      const payload = parseJson(text, 'anthropic models');
      const data = asArray(isRecord(payload) ? payload.data : undefined) ?? [];

      const models: ModelConfig[] = [];
      for (const entry of data) {
        const record = asRecord(entry);
        const id = asString(record?.id);
        if (id === undefined || id.length === 0) continue;
        const label = asString(record?.display_name);
        models.push(label === undefined ? { id } : { id, label });
      }

      return models;
    } finally {
      response.dispose();
    }
  }
}
