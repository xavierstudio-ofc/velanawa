// © 2026 Velanawa · Dibuat oleh Xavier · All Rights Reserved · VLNW-XVR-20261214

import { afterAll, beforeAll, beforeEach, describe, expect, it } from 'vitest';

import { ProviderError } from '../../src/provider/errors.js';
import { readLimitedText, requestHttp } from '../../src/provider/http.js';
import { MockServer, sendJson } from '../support/mock-server.js';

const SECRET = 'Bearer super-secret-token-123456';

let primary: MockServer;
let secondary: MockServer;

function options(url: string) {
  return {
    url: new URL(url),
    method: 'POST' as const,
    headers: { authorization: SECRET, 'content-type': 'application/json' },
    body: '{"ok":true}',
    timeoutMs: 5_000,
    allowInsecureHttp: true,
    allowPrivateNetwork: true,
    maxRedirects: 2,
  };
}

beforeAll(async () => {
  primary = await MockServer.start();
  secondary = await MockServer.start();
});

afterAll(async () => {
  await primary.close();
  await secondary.close();
});

beforeEach(() => {
  primary.requests.length = 0;
  secondary.requests.length = 0;
});

describe('requestHttp — redirect', () => {
  it('menolak redirect lintas origin tanpa menghubungi target', async () => {
    primary.handler = (_request, response) => {
      response.writeHead(302, { location: `${secondary.baseUrl}/target` });
      response.end();
    };
    secondary.handler = (_request, response) => {
      sendJson(response, 200, { ok: true });
    };

    await expect(requestHttp(options(`${primary.baseUrl}/start`))).rejects.toMatchObject({
      code: 'ERR_PROVIDER_REDIRECT_REJECTED',
    });

    expect(primary.lastRequest?.headers.authorization).toBe(SECRET);
    expect(secondary.requests).toEqual([]);
  });

  it('mempertahankan header otorisasi pada redirect origin yang sama', async () => {
    let first = true;
    primary.handler = (_request, response) => {
      if (first) {
        first = false;
        response.writeHead(307, { location: `${primary.baseUrl}/final` });
        response.end();
        return;
      }

      sendJson(response, 200, { ok: true });
    };

    const response = await requestHttp(options(`${primary.baseUrl}/start`));
    expect(response.status).toBe(200);
    await readLimitedText(response);
    response.dispose();

    expect(primary.requests).toHaveLength(2);
    expect(primary.requests[1]?.headers.authorization).toBe(SECRET);
  });

  it('berhenti setelah batas redirect', async () => {
    primary.handler = (_request, response) => {
      response.writeHead(302, { location: `${primary.baseUrl}/loop` });
      response.end();
    };

    try {
      await requestHttp(options(`${primary.baseUrl}/start`));
      throw new Error('seharusnya gagal');
    } catch (error) {
      expect(error).toBeInstanceOf(ProviderError);
      expect((error as ProviderError).code).toBe('ERR_PROVIDER_REDIRECT_REJECTED');
    }
  });

  it('menolak redirect ke alamat metadata cloud', async () => {
    primary.handler = (_request, response) => {
      response.writeHead(302, { location: 'http://169.254.169.254/latest/meta-data' });
      response.end();
    };

    await expect(requestHttp(options(`${primary.baseUrl}/start`))).rejects.toMatchObject({
      code: 'ERR_PROVIDER_REDIRECT_REJECTED',
    });
  });
});

describe('requestHttp — SSRF', () => {
  it('menolak hostname yang resolve ke loopback sebelum koneksi (DNS rebinding)', async () => {
    let lookups = 0;

    await expect(
      requestHttp({
        ...options('https://evil.example.com/v1'),
        allowInsecureHttp: false,
        allowPrivateNetwork: false,
        lookup: () => {
          lookups += 1;
          return Promise.resolve([{ address: '127.0.0.1', family: 4 }]);
        },
      }),
    ).rejects.toMatchObject({ code: 'ERR_PROVIDER_PRIVATE_NETWORK_BLOCKED' });

    expect(lookups).toBe(1);
  });

  it('menolak metadata cloud walau allowPrivateNetwork aktif', async () => {
    await expect(
      requestHttp({
        ...options('https://metadata.example.com/latest'),
        allowPrivateNetwork: true,
        lookup: () => Promise.resolve([{ address: '169.254.169.254', family: 4 }]),
      }),
    ).rejects.toMatchObject({ code: 'ERR_PROVIDER_METADATA_BLOCKED' });
  });
});

describe('requestHttp — timeout dan cancellation', () => {
  it('membatalkan permintaan lewat AbortSignal', async () => {
    primary.handler = () => {
      // sengaja tidak menjawab
    };

    const controller = new AbortController();
    const pending = requestHttp({
      ...options(`${primary.baseUrl}/lambat`),
      signal: controller.signal,
    });
    controller.abort();

    await expect(pending).rejects.toMatchObject({ category: 'cancelled' });
  });

  it('timeout bila endpoint tidak menjawab', async () => {
    primary.handler = () => {
      // sengaja tidak menjawab
    };

    await expect(
      requestHttp({ ...options(`${primary.baseUrl}/lambat`), timeoutMs: 300 }),
    ).rejects.toMatchObject({ category: 'timeout' });
  });
});
