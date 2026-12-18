// © 2026 Velanawa · Dibuat oleh Xavier · All Rights Reserved · VLNW-XVR-20261214

import {
  createServer,
  type IncomingHttpHeaders,
  type Server,
  type ServerResponse,
} from 'node:http';
import type { AddressInfo } from 'node:net';

export interface RecordedRequest {
  readonly method: string;
  readonly path: string;
  readonly headers: IncomingHttpHeaders;
  readonly body: string;
}

export type MockHandler = (
  request: RecordedRequest,
  response: ServerResponse,
) => void | Promise<void>;

/**
 * Mock endpoint HTTP lokal untuk menguji adapter tanpa jaringan eksternal.
 *
 * Server selalu mendengarkan di 127.0.0.1 dengan port acak; setiap permintaan
 * direkam agar test dapat memeriksa header dan body aktual.
 */
export class MockServer {
  readonly requests: RecordedRequest[] = [];
  handler: MockHandler = (_request, response) => {
    sendJson(response, 404, { error: 'no handler' });
  };
  port = 0;
  readonly #server: Server;

  private constructor(server: Server) {
    this.#server = server;
  }

  static async start(): Promise<MockServer> {
    const holder: { current?: MockServer } = {};

    const server = createServer((request, response) => {
      const chunks: Buffer[] = [];
      request.on('data', (chunk: Buffer) => chunks.push(chunk));
      request.on('end', () => {
        const recorded: RecordedRequest = {
          method: request.method ?? 'GET',
          path: request.url ?? '/',
          headers: request.headers,
          body: Buffer.concat(chunks).toString('utf8'),
        };

        const mock = holder.current;
        mock?.requests.push(recorded);
        void Promise.resolve(mock?.handler(recorded, response)).catch(() => {
          if (!response.headersSent) {
            response.writeHead(500);
          }
          response.end();
        });
      });
    });

    const mock = new MockServer(server);
    holder.current = mock;
    await new Promise<void>((resolve) => {
      server.listen(0, '127.0.0.1', resolve);
    });
    mock.port = (server.address() as AddressInfo).port;
    return mock;
  }

  get baseUrl(): string {
    return `http://127.0.0.1:${this.port}/v1`;
  }

  get lastRequest(): RecordedRequest | undefined {
    return this.requests.at(-1);
  }

  async close(): Promise<void> {
    this.#server.closeAllConnections();
    await new Promise<void>((resolve, reject) => {
      this.#server.close((error) => (error === undefined ? resolve() : reject(error)));
    });
  }
}

export function sendJson(
  response: ServerResponse,
  status: number,
  payload: unknown,
  headers: Readonly<Record<string, string>> = {},
): void {
  const body = JSON.stringify(payload);
  response.writeHead(status, {
    'content-type': 'application/json',
    'content-length': Buffer.byteLength(body),
    ...headers,
  });
  response.end(body);
}

export interface SseScriptOptions {
  readonly status?: number;
  readonly delayMs?: number;
  /** Putuskan koneksi tanpa penanda selesai (stream terputus). */
  readonly truncate?: boolean;
  readonly headers?: Readonly<Record<string, string>>;
}

export async function sendSse(
  response: ServerResponse,
  chunks: readonly string[],
  options: SseScriptOptions = {},
): Promise<void> {
  response.writeHead(options.status ?? 200, {
    'content-type': 'text/event-stream',
    'cache-control': 'no-cache',
    connection: 'keep-alive',
    ...options.headers,
  });
  response.flushHeaders();

  for (const chunk of chunks) {
    response.write(chunk);
    if (options.delayMs !== undefined && options.delayMs > 0) {
      await new Promise((resolve) => {
        setTimeout(resolve, options.delayMs);
      });
    }
  }

  if (options.truncate === true) {
    // Beri kesempatan klien menerima header + chunk sebelum koneksi diputus,
    // agar yang diuji benar-benar stream terputus, bukan kegagalan koneksi.
    await new Promise((resolve) => {
      setTimeout(resolve, 25);
    });
    response.destroy();
    return;
  }

  response.end();
}

export function sseData(payload: unknown): string {
  return `data: ${JSON.stringify(payload)}\n\n`;
}

export function sseEvent(name: string, payload: unknown): string {
  return `event: ${name}\ndata: ${JSON.stringify(payload)}\n\n`;
}

export const SSE_DONE = 'data: [DONE]\n\n';
