// © 2026 Velanawa · Dibuat oleh Xavier · MIT License · VLNW-XVR-20261214

import type { ToolRegistry } from '../agent/tools.js';
import type { ToolDefinition } from '../agent/types.js';
import { readLimitedText, requestHttp } from '../provider/http.js';
import { truncate } from '../provider/redact.js';
import { sanitizeTerminal } from '../shared/terminal.js';

/**
 * Browser internal Velanawa: satu tool `fetch_url`.
 *
 * Bukan browser grafis. Tujuannya membaca halaman/endpoint seperti yang
 * dilakukan `curl`, lalu menyerahkan teksnya ke agent. Permission `network`
 * (default `ask`) sehingga setiap kunjungan butuh persetujuan pengguna.
 *
 * Keamanan mengikuti policy URL provider: hanya HTTPS, HTTP hanya untuk
 * loopback, IP privat/metadata ditolak, redirect lintas origin ditolak, dan
 * anti-SSRF lain di `url-policy.ts`.
 *
 * ponytail: tanpa render JavaScript dan tanpa cookie. Tambahkan saat ada
 * halaman yang memang butuh keduanya.
 */

export interface BrowserLimits {
  readonly maxBytes: number;
  readonly defaultTimeoutMs: number;
  readonly maxTimeoutMs: number;
}

export const DEFAULT_BROWSER_LIMITS: BrowserLimits = Object.freeze({
  maxBytes: 512 * 1024,
  defaultTimeoutMs: 20_000,
  maxTimeoutMs: 60_000,
});

export function stripHtml(html: string): string {
  return html
    .replace(/<script\b[^>]*>[\s\S]*?<\/script>/gi, ' ')
    .replace(/<style\b[^>]*>[\s\S]*?<\/style>/gi, ' ')
    .replace(/<[^>]+>/g, ' ')
    .replace(/&nbsp;/g, ' ')
    .replace(/&amp;/g, '&')
    .replace(/&lt;/g, '<')
    .replace(/&gt;/g, '>')
    .replace(/&quot;/g, '"')
    .replace(/&#39;/g, "'")
    .replace(/[ \t]+/g, ' ')
    .replace(/\n{3,}/g, '\n\n')
    .trim();
}

function toText(contentType: string, body: string): string {
  return /html|xml/i.test(contentType) ? stripHtml(body) : body;
}

export function registerBrowserTools(
  registry: ToolRegistry,
  options: { readonly limits?: Partial<BrowserLimits> | undefined } = {},
): void {
  const limits = { ...DEFAULT_BROWSER_LIMITS, ...options.limits };

  const fetchTool: ToolDefinition = {
    name: 'fetch_url',
    description:
      'Mengambil halaman atau endpoint HTTPS dan mengembalikan teksnya (HTML diubah jadi teks). ' +
      'Permission network; setiap panggilan memerlukan persetujuan pengguna. Hanya HTTPS.',
    permission: 'network',
    timeoutMs: limits.maxTimeoutMs,
    inputSchema: {
      type: 'object',
      properties: {
        url: { type: 'string', description: 'URL absolut yang akan dibuka (https://...).' },
        timeoutMs: {
          type: 'integer',
          minimum: 1_000,
          maximum: limits.maxTimeoutMs,
          description: `Batas waktu dalam milidetik (default ${String(limits.defaultTimeoutMs)}).`,
        },
      },
      required: ['url'],
      additionalProperties: false,
    },
    async execute(input, context) {
      const urlText = input['url'];
      if (typeof urlText !== 'string' || urlText.trim().length === 0) {
        return { output: 'Field "url" wajib diisi.', isError: true };
      }

      let url: URL;
      try {
        url = new URL(urlText.trim());
      } catch {
        return {
          output: `URL tidak valid: ${truncate(sanitizeTerminal(urlText), 120)}`,
          isError: true,
        };
      }

      const rawTimeout = input['timeoutMs'];
      const timeoutMs =
        typeof rawTimeout === 'number' && Number.isFinite(rawTimeout)
          ? Math.min(limits.maxTimeoutMs, Math.max(1_000, Math.trunc(rawTimeout)))
          : limits.defaultTimeoutMs;

      let response;
      try {
        response = await requestHttp({
          url,
          method: 'GET',
          headers: {
            accept: 'text/html,text/plain,application/json;q=0.9,*/*;q=0.5',
            'accept-encoding': 'identity',
            'user-agent': 'Velanawa/fetch_url',
          },
          timeoutMs,
          maxResponseBytes: limits.maxBytes,
          signal: context.signal,
        });
      } catch (error) {
        return { output: toErrorText(error, url), isError: true };
      }

      try {
        const body = await readLimitedText(response, limits.maxBytes);
        const text = toText(response.headers.get('content-type') ?? '', body);
        const header = `${String(response.status)} ${url.toString()}`;
        return { output: truncate(`${header}\n\n${sanitizeTerminal(text)}`, limits.maxBytes) };
      } catch (error) {
        return { output: toErrorText(error, url), isError: true };
      } finally {
        response.dispose();
      }
    },
  };

  registry.register(fetchTool);
}

function toErrorText(error: unknown, url: URL): string {
  if (error instanceof Error) {
    return `Gagal membuka ${url.toString()}: ${sanitizeTerminal(error.message)}`;
  }

  return `Gagal membuka ${url.toString()}: kesalahan tidak dikenal`;
}
