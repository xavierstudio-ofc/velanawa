// © 2026 Velanawa · Dibuat oleh Xavier · All Rights Reserved · VLNW-XVR-20261214

import { ConfigStore } from '../../config/store.js';
import { adapterFor, prepareContext } from '../../provider/client.js';
import { describeCategory, ProviderError } from '../../provider/errors.js';
import { ProviderRegistry } from '../../provider/registry.js';
import { truncate } from '../../provider/redact.js';
import { envSecretRef } from '../../provider/secret.js';
import type { ModelConfig, NormalizedRequest, ProviderConfig } from '../../provider/types.js';
import { VelanawaError } from '../../shared/errors.js';
import { sanitizeTerminal } from '../../shared/terminal.js';
import type { CliContext } from '../context.js';
import { printJson, writeErrorLine, writeLine } from '../ui/output.js';

export interface ProviderCliOptions {
  readonly json?: boolean;
}

export interface ProviderAddOptions extends ProviderCliOptions {
  readonly protocol?: string;
  readonly baseUrl?: string;
  readonly apiKeyEnv?: string;
  readonly auth?: boolean;
  readonly name?: string;
  readonly timeout?: string;
  readonly header?: readonly string[];
  readonly model?: readonly string[];
  readonly allowInsecureHttp?: boolean;
  readonly allowPrivateNetwork?: boolean;
}

export interface ProviderTestOptions extends ProviderCliOptions {
  readonly model?: string;
}

export interface ProviderModelsOptions extends ProviderCliOptions {
  readonly save?: boolean;
}

export interface ModelUseOptions extends ProviderCliOptions {
  readonly label?: string;
}

export interface ModelFallbackOptions extends ProviderCliOptions {
  readonly priority?: number;
}

export async function loadRegistry(context: CliContext): Promise<ProviderRegistry> {
  return ProviderRegistry.load(new ConfigStore({ configDir: context.paths.configDir }));
}

function parseHeader(raw: string): readonly [string, string] {
  const separator = raw.indexOf(':');
  if (separator <= 0) {
    throw new VelanawaError(`Header harus berformat "Nama: Nilai": ${raw}`, {
      code: 'ERR_PROVIDER_HEADER_INVALID',
    });
  }

  const name = raw.slice(0, separator).trim();
  const value = raw.slice(separator + 1).trim();
  if (name.length === 0) {
    throw new VelanawaError(`Nama header kosong pada: ${raw}`, {
      code: 'ERR_PROVIDER_HEADER_INVALID',
    });
  }

  return [name, value];
}

function parseTimeout(raw: string | undefined): number {
  if (raw === undefined) {
    return 30_000;
  }

  const value = Number.parseInt(raw, 10);
  if (!Number.isInteger(value)) {
    throw new VelanawaError(`Timeout tidak valid: ${raw}`, {
      code: 'ERR_PROVIDER_TIMEOUT_INVALID',
    });
  }

  return value;
}

/**
 * Menentukan referensi secret dari opsi CLI.
 *
 * Tanpa `--api-key-env` dan dengan `--no-auth`, provider disimpan tanpa auth
 * (Ollama, LM Studio, gateway lokal). Selain itu API key wajib disebutkan.
 */
function secretRef(options: ProviderAddOptions): string {
  if (options.apiKeyEnv !== undefined) {
    return envSecretRef(options.apiKeyEnv);
  }

  if (options.auth === false) {
    return '';
  }

  throw new VelanawaError(
    'provider add membutuhkan --api-key-env <VAR>, atau --no-auth untuk endpoint tanpa API key.',
    { code: 'ERR_PROVIDER_FLAGS_MISSING' },
  );
}

/** `velanawa provider add <id>`. */
export async function runProviderAdd(
  context: CliContext,
  providerId: string,
  options: ProviderAddOptions,
): Promise<number> {
  if (options.protocol === undefined || options.baseUrl === undefined) {
    throw new VelanawaError('provider add membutuhkan --protocol dan --base-url.', {
      code: 'ERR_PROVIDER_FLAGS_MISSING',
    });
  }

  const apiKeyRef = secretRef(options);

  const headers: Record<string, string> = {};
  for (const rawHeader of options.header ?? []) {
    const [name, value] = parseHeader(rawHeader);
    headers[name] = value;
  }

  const registry = await loadRegistry(context);
  const provider = await registry.add({
    id: providerId,
    name: options.name ?? providerId,
    protocol: options.protocol,
    baseUrl: options.baseUrl,
    apiKeyRef,
    headers,
    timeoutMs: parseTimeout(options.timeout),
    models: (options.model ?? []).map((id) => ({ id })),
    enabled: true,
    allowInsecureHttp: options.allowInsecureHttp === true,
    allowPrivateNetwork: options.allowPrivateNetwork === true,
  });

  if (options.json === true) {
    printJson(context, {
      added: provider,
      configFile: new ConfigStore({ configDir: context.paths.configDir }).filePath,
    });
    return 0;
  }

  writeLine(context, context.theme.paint('success', `Provider ditambahkan: ${provider.id}`));
  writeLine(context, `  protokol  ${provider.protocol}`);
  writeLine(context, `  baseUrl   ${sanitizeTerminal(provider.baseUrl)}`);
  writeLine(
    context,
    `  secret    ${provider.apiKeyRef === '' ? '(tanpa auth)' : `${provider.apiKeyRef} (disimpan sebagai referensi)`}`,
  );
  writeLine(context, `  timeout   ${provider.timeoutMs} ms`);
  writeLine(context);
  writeLine(context, context.theme.dim(`Uji koneksi: velanawa provider test ${provider.id}`));
  return 0;
}

/** `velanawa provider list`. */
export async function runProviderList(
  context: CliContext,
  options: ProviderCliOptions = {},
): Promise<number> {
  const registry = await loadRegistry(context);
  const providers = registry.list();
  const defaultSelection = registry.config.defaultModel;

  if (options.json === true) {
    printJson(context, {
      providers,
      defaultModel: defaultSelection,
      configFile: new ConfigStore({ configDir: context.paths.configDir }).filePath,
    });
    return 0;
  }

  if (providers.length === 0) {
    writeLine(context, 'Belum ada provider.');
    writeLine(
      context,
      context.theme.dim(
        'Tambahkan dengan: velanawa provider add <id> --protocol openai-chat --base-url <url> (--api-key-env <VAR> | --no-auth)',
      ),
    );
    return 0;
  }

  writeLine(context, context.theme.bold('Provider'));
  for (const provider of providers) {
    const isDefault = defaultSelection?.providerId === provider.id;
    const status = provider.enabled
      ? context.theme.paint('success', 'aktif')
      : context.theme.paint('muted', 'nonaktif');
    writeLine(
      context,
      `  ${provider.id.padEnd(16)} ${provider.protocol.padEnd(19)} ${status}${
        isDefault ? context.theme.paint('primary', '  default') : ''
      }`,
    );
    writeLine(
      context,
      `  ${' '.repeat(16)} ${context.theme.dim(sanitizeTerminal(provider.baseUrl))}`,
    );
  }

  return 0;
}

/** `velanawa provider inspect <id>`. */
export async function runProviderInspect(
  context: CliContext,
  providerId: string,
  options: ProviderCliOptions = {},
): Promise<number> {
  const registry = await loadRegistry(context);
  const provider = registry.get(providerId);

  if (options.json === true) {
    printJson(context, { provider, defaultModel: registry.config.defaultModel });
    return 0;
  }

  writeLine(context, context.theme.bold(`Provider ${provider.id}`));
  writeLine(context, `  nama        ${sanitizeTerminal(provider.name)}`);
  writeLine(context, `  protokol    ${provider.protocol}`);
  writeLine(context, `  baseUrl     ${sanitizeTerminal(provider.baseUrl)}`);
  writeLine(
    context,
    `  secret ref  ${provider.apiKeyRef === '' ? '(tanpa auth)' : provider.apiKeyRef}`,
  );
  writeLine(context, `  timeout     ${provider.timeoutMs} ms`);
  writeLine(context, `  aktif       ${provider.enabled ? 'ya' : 'tidak'}`);
  writeLine(context, `  http lokal  ${provider.allowInsecureHttp ? 'diizinkan' : 'tidak'}`);
  writeLine(context, `  private net ${provider.allowPrivateNetwork ? 'diizinkan' : 'tidak'}`);

  const headerNames = Object.keys(provider.headers);
  writeLine(
    context,
    `  header      ${headerNames.length === 0 ? '(tidak ada)' : headerNames.join(', ')}`,
  );

  writeLine(context, '  model');
  if (provider.models.length === 0) {
    writeLine(
      context,
      context.theme.dim('    (belum ada; gunakan velanawa model use <provider>/<model>)'),
    );
  } else {
    for (const model of provider.models) {
      writeLine(
        context,
        `    ${sanitizeTerminal(model.id)}${
          model.label === undefined ? '' : ` - ${sanitizeTerminal(model.label)}`
        }`,
      );
    }
  }

  return 0;
}

/** `velanawa provider remove <id>`. */
export async function runProviderRemove(
  context: CliContext,
  providerId: string,
  options: ProviderCliOptions = {},
): Promise<number> {
  const registry = await loadRegistry(context);
  const provider = registry.get(providerId);
  await registry.remove(providerId);

  if (options.json === true) {
    printJson(context, { removed: provider.id });
    return 0;
  }

  writeLine(context, context.theme.paint('success', `Provider dihapus: ${provider.id}`));
  return 0;
}

function pickModel(
  registry: ProviderRegistry,
  provider: ProviderConfig,
  explicit?: string,
): string {
  if (explicit !== undefined && explicit.length > 0) {
    return explicit;
  }

  const defaultSelection = registry.defaultModel();
  if (defaultSelection?.provider.id === provider.id) {
    return defaultSelection.modelId;
  }

  const first = provider.models[0];
  if (first !== undefined) {
    return first.id;
  }

  throw new VelanawaError(
    `Tidak ada model untuk provider ${provider.id}. Tentukan dengan --model atau jalankan velanawa model use ${provider.id}/<model>.`,
    { code: 'ERR_PROVIDER_NO_MODEL' },
  );
}

interface TestSummary {
  readonly providerId: string;
  readonly model: string;
  readonly ok: boolean;
  readonly category?: string;
  readonly message?: string;
  readonly latencyMs: number;
  readonly text: string;
  readonly stopReason?: string;
  readonly toolCalls: number;
  readonly usage?: { readonly inputTokens?: number; readonly outputTokens?: number };
}

/** `velanawa provider test <id>`: satu permintaan kecil untuk membuktikan koneksi. */
export async function runProviderTest(
  context: CliContext,
  providerId: string,
  options: ProviderTestOptions = {},
): Promise<number> {
  const registry = await loadRegistry(context);
  const provider = registry.get(providerId);
  const modelId = pickModel(registry, provider, options.model);

  const started = performance.now();
  let text = '';
  let stopReason: string | undefined;
  let toolCalls = 0;
  let usage: TestSummary['usage'];
  let failure: ProviderError | undefined;

  try {
    const adapter = adapterFor(provider);
    const adapterContext = prepareContext(provider, context.env);

    const request: NormalizedRequest = {
      model: modelId,
      messages: [{ role: 'user', content: 'Balas dengan satu kata: ok' }],
      maxTokens: 32,
      stream: true,
    };

    for await (const event of adapter.stream(request, adapterContext)) {
      switch (event.type) {
        case 'text_delta':
          text += event.text;
          break;
        case 'tool_call_end':
          toolCalls += 1;
          break;
        case 'usage':
          usage = {
            ...(event.inputTokens === undefined ? {} : { inputTokens: event.inputTokens }),
            ...(event.outputTokens === undefined ? {} : { outputTokens: event.outputTokens }),
          };
          break;
        case 'message_end':
          stopReason = event.stopReason;
          break;
        default:
          break;
      }
    }
  } catch (error) {
    if (error instanceof ProviderError) {
      failure = error;
    } else {
      throw error;
    }
  }

  const latencyMs = Math.round(performance.now() - started);
  const summary: TestSummary = {
    providerId: provider.id,
    model: modelId,
    ok: failure === undefined,
    ...(failure === undefined ? {} : { category: failure.category, message: failure.message }),
    latencyMs,
    text: truncate(text.trim(), 200),
    ...(stopReason === undefined ? {} : { stopReason }),
    toolCalls,
    ...(usage === undefined ? {} : { usage }),
  };

  if (options.json === true) {
    printJson(context, summary);
    return failure === undefined ? 0 : 1;
  }

  if (failure !== undefined) {
    writeErrorLine(
      context,
      `${context.theme.paint('error', 'GAGAL')} ${failure.category}: ${sanitizeTerminal(failure.message)}`,
    );
    writeErrorLine(context, context.theme.dim(`  ${describeCategory(failure.category)}`));
    return 1;
  }

  writeLine(context, context.theme.paint('success', `OK ${provider.id} (${modelId})`));
  writeLine(context, `  latensi   ${latencyMs} ms`);
  writeLine(
    context,
    `  balasan   ${summary.text.length === 0 ? '(kosong)' : sanitizeTerminal(summary.text)}`,
  );
  if (summary.usage !== undefined) {
    writeLine(
      context,
      `  usage     ${summary.usage.inputTokens ?? '?'} masuk / ${summary.usage.outputTokens ?? '?'} keluar`,
    );
  }
  writeLine(context, `  berhenti  ${summary.stopReason ?? 'tidak diketahui'}`);
  return 0;
}

/** `velanawa provider models <id>`: discovery model dari endpoint. */
export async function runProviderModels(
  context: CliContext,
  providerId: string,
  options: ProviderModelsOptions = {},
): Promise<number> {
  const registry = await loadRegistry(context);
  const provider = registry.get(providerId);
  const adapter = adapterFor(provider);
  const adapterContext = prepareContext(provider, context.env);

  let models: readonly ModelConfig[] | undefined;
  try {
    models = await adapter.listModels(adapterContext);
  } catch (error) {
    if (error instanceof ProviderError) {
      writeErrorLine(
        context,
        `${context.theme.paint('error', 'GAGAL')} ${error.category}: ${sanitizeTerminal(error.message)}`,
      );
      return 1;
    }
    throw error;
  }

  if (models === undefined) {
    if (options.json === true) {
      printJson(context, { providerId: provider.id, models: [], supported: false });
    } else {
      writeLine(context, `Endpoint ${provider.id} tidak menyediakan daftar model.`);
      writeLine(
        context,
        context.theme.dim(`Gunakan model id manual: velanawa model use ${provider.id}/<model>`),
      );
    }
    return 0;
  }

  if (options.save === true) {
    for (const model of models) {
      await registry.addModel(provider.id, model);
    }
  }

  if (options.json === true) {
    printJson(context, {
      providerId: provider.id,
      models,
      supported: true,
      saved: options.save === true,
    });
    return 0;
  }

  if (models.length === 0) {
    writeLine(context, 'Endpoint tidak mengembalikan model.');
    return 0;
  }

  writeLine(context, context.theme.bold(`Model ${provider.id} (${models.length})`));
  for (const model of models) {
    writeLine(
      context,
      `  ${sanitizeTerminal(model.id)}${
        model.label === undefined ? '' : `  ${context.theme.dim(sanitizeTerminal(model.label))}`
      }`,
    );
  }

  if (options.save === true) {
    writeLine(context, context.theme.paint('success', 'Model disimpan ke konfigurasi.'));
  } else {
    writeLine(context, context.theme.dim('Simpan ke konfigurasi dengan --save.'));
  }

  return 0;
}

/** `velanawa model use <provider>/<model>`. */
export async function runModelUse(
  context: CliContext,
  selector: string,
  options: ModelUseOptions = {},
): Promise<number> {
  const separator = selector.indexOf('/');
  if (separator <= 0 || separator === selector.length - 1) {
    throw new VelanawaError('Format model harus <provider>/<model>.', {
      code: 'ERR_MODEL_SELECTOR_INVALID',
    });
  }

  const providerId = selector.slice(0, separator);
  const modelId = selector.slice(separator + 1);

  const registry = await loadRegistry(context);
  const provider = registry.get(providerId);
  await registry.addModel(providerId, {
    id: modelId,
    ...(options.label === undefined ? {} : { label: options.label }),
  });
  await registry.setDefaultModel(providerId, modelId);

  if (options.json === true) {
    printJson(context, { defaultModel: { providerId, modelId }, provider });
    return 0;
  }

  writeLine(context, context.theme.paint('success', `Model default: ${provider.id}/${modelId}`));
  return 0;
}

/** `velanawa model fallback add <provider>/<model>`. */
export async function runModelFallbackAdd(
  context: CliContext,
  selector: string,
  options: ModelFallbackOptions = {},
): Promise<number> {
  const { providerId, modelId } = parseSelector(selector);
  const registry = await loadRegistry(context);
  const current = registry.fallback();
  const priority = options.priority ?? current.length + 1;

  const entries = await registry.setFallback([
    ...current.filter((entry) => entry.providerId !== providerId || entry.modelId !== modelId),
    { providerId, modelId, priority },
  ]);

  if (options.json === true) {
    printJson(context, { fallback: entries });
    return 0;
  }

  writeLine(
    context,
    context.theme.paint(
      'success',
      `Fallback ditambahkan: ${providerId}/${modelId} (prioritas ${priority})`,
    ),
  );
  return 0;
}

/** `velanawa model fallback list`. */
export async function runModelFallbackList(
  context: CliContext,
  options: ProviderCliOptions = {},
): Promise<number> {
  const registry = await loadRegistry(context);
  const entries = registry.fallback();

  if (options.json === true) {
    printJson(context, { fallback: entries });
    return 0;
  }

  if (entries.length === 0) {
    writeLine(context, 'Belum ada fallback.');
    writeLine(
      context,
      context.theme.dim('Tambahkan: velanawa model fallback add <provider>/<model>'),
    );
    return 0;
  }

  writeLine(context, context.theme.bold('Fallback'));
  for (const entry of entries) {
    writeLine(
      context,
      `  ${entry.priority ?? 1}. ${sanitizeTerminal(entry.providerId)}/${sanitizeTerminal(entry.modelId)}`,
    );
  }

  return 0;
}

/** `velanawa model fallback remove <provider>/<model>`. */
export async function runModelFallbackRemove(
  context: CliContext,
  selector: string,
  options: ProviderCliOptions = {},
): Promise<number> {
  const { providerId, modelId } = parseSelector(selector);
  const registry = await loadRegistry(context);
  const remaining = registry
    .fallback()
    .filter((entry) => entry.providerId !== providerId || entry.modelId !== modelId)
    .map((entry, index) => ({ ...entry, priority: index + 1 }));

  await registry.setFallback(remaining);

  if (options.json === true) {
    printJson(context, { removed: `${providerId}/${modelId}`, fallback: remaining });
    return 0;
  }

  writeLine(context, context.theme.paint('success', `Fallback dihapus: ${providerId}/${modelId}`));
  return 0;
}

/** `velanawa model fallback clear`. */
export async function runModelFallbackClear(
  context: CliContext,
  options: ProviderCliOptions = {},
): Promise<number> {
  const registry = await loadRegistry(context);
  await registry.setFallback([]);

  if (options.json === true) {
    printJson(context, { cleared: true });
    return 0;
  }

  writeLine(context, context.theme.paint('success', 'Semua fallback dihapus.'));
  return 0;
}

/** Pecah selector `<provider>/<model>` menjadi pasangan id. */
export function parseSelector(selector: string): { providerId: string; modelId: string } {
  const separator = selector.indexOf('/');
  if (separator <= 0 || separator === selector.length - 1) {
    throw new VelanawaError('Format model harus <provider>/<model>.', {
      code: 'ERR_MODEL_SELECTOR_INVALID',
    });
  }

  return {
    providerId: selector.slice(0, separator),
    modelId: selector.slice(separator + 1),
  };
}

/** `velanawa model list [--provider <id>]`. */
export async function runModelList(
  context: CliContext,
  options: ProviderCliOptions & { readonly provider?: string } = {},
): Promise<number> {
  const registry = await loadRegistry(context);
  const defaultSelection = registry.config.defaultModel;

  const providers =
    options.provider === undefined ? registry.list() : [registry.get(options.provider)];

  if (options.json === true) {
    printJson(context, {
      defaultModel: defaultSelection,
      providers: providers.map((provider) => ({
        providerId: provider.id,
        models: provider.models,
      })),
    });
    return 0;
  }

  if (providers.length === 0) {
    writeLine(context, 'Belum ada provider.');
    return 0;
  }

  for (const provider of providers) {
    writeLine(context, context.theme.bold(`Model ${provider.id}`));
    if (provider.models.length === 0) {
      writeLine(context, context.theme.dim('  (belum ada model)'));
      continue;
    }

    for (const model of provider.models) {
      const isDefault =
        defaultSelection?.providerId === provider.id && defaultSelection.modelId === model.id;
      writeLine(
        context,
        `  ${sanitizeTerminal(model.id)}${isDefault ? context.theme.paint('primary', '  default') : ''}`,
      );
    }
  }

  return 0;
}
