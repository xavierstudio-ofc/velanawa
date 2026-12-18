// © 2026 Velanawa · Dibuat oleh Xavier · All Rights Reserved · VLNW-XVR-20261214

import { isIP } from 'node:net';

import { ProviderError } from './errors.js';

export interface UrlPolicyOptions {
  /** Mengizinkan HTTP, tetapi hanya untuk loopback. Default false. */
  readonly allowInsecureHttp?: boolean;
  /** Mengizinkan IP private (bukan metadata cloud). Default false. */
  readonly allowPrivateNetwork?: boolean;
}

const LOCALHOST_NAMES = new Set(['localhost', 'localhost.localdomain']);

function stripBrackets(host: string): string {
  return host.replace(/^\[|\]$/g, '').toLowerCase();
}

/** Apakah host menunjuk ke loopback (`localhost`, `127.0.0.0/8`, `::1`). */
export function isLoopbackHost(hostname: string): boolean {
  const host = stripBrackets(hostname);

  if (LOCALHOST_NAMES.has(host) || host.endsWith('.localhost')) {
    return true;
  }

  const family = isIP(host);
  if (family === 4) {
    return host.startsWith('127.');
  }

  if (family === 6) {
    return host === '::1' || host === '0:0:0:0:0:0:0:1';
  }

  return false;
}

function ipv4IsPrivate(address: string): boolean {
  const parts = address.split('.').map((part) => Number.parseInt(part, 10));
  const [first, second, third] = parts;

  if (first === undefined || second === undefined || third === undefined) {
    return false;
  }

  if (first === 0 || first === 10 || first === 127) return true;
  if (first === 169 && second === 254) return true;
  if (first === 172 && second >= 16 && second <= 31) return true;
  if (first === 192 && second === 168) return true;
  if (first === 100 && second >= 64 && second <= 127) return true;
  // Benchmark, dokumentasi, dan reserved: tidak boleh dihubungi.
  if (first === 192 && second === 0 && (third === 0 || third === 2)) return true;
  if (first === 198 && (second === 18 || second === 19)) return true;
  if (first === 198 && second === 51 && third === 100) return true;
  if (first === 203 && second === 0 && third === 113) return true;
  if (first >= 224) return true; // multicast + reserved + broadcast

  return false;
}

function ipv4MappedFromHex(host: string): string | undefined {
  const match = /^::ffff:([0-9a-f]{1,4}):([0-9a-f]{1,4})$/i.exec(host);
  if (match?.[1] === undefined || match[2] === undefined) {
    return undefined;
  }

  const high = Number.parseInt(match[1], 16);
  const low = Number.parseInt(match[2], 16);
  return `${high >> 8}.${high & 0xff}.${low >> 8}.${low & 0xff}`;
}

function ipv6IsPrivate(address: string): boolean {
  const host = stripBrackets(address).split('%')[0] ?? '';

  if (host === '::1' || host === '::' || host === '0:0:0:0:0:0:0:1') return true;

  // IPv4-mapped dalam bentuk desimal (::ffff:10.0.0.1) maupun heksadesimal (::ffff:a00:1).
  const mapped = /^::ffff:(\d+\.\d+\.\d+\.\d+)$/.exec(host);
  if (mapped?.[1] !== undefined) {
    return ipv4IsPrivate(mapped[1]);
  }

  const mappedHex = ipv4MappedFromHex(host);
  if (mappedHex !== undefined) {
    return ipv4IsPrivate(mappedHex);
  }

  if (/^f[cd]/.test(host)) return true; // ULA fc00::/7
  if (/^fe[89ab]/.test(host)) return true; // link-local fe80::/10
  if (/^2001:db8(?::|$)/.test(host)) return true; // dokumentasi
  if (/^64:ff9b:/.test(host)) return true; // NAT64
  if (/^2002:/.test(host)) return true; // 6to4

  return false;
}

/** Alamat private/link-local/metadata yang tidak boleh dihubungi default. */
export function isPrivateAddress(address: string): boolean {
  const host = stripBrackets(address);
  const family = isIP(host);

  if (family === 4) return ipv4IsPrivate(host);
  if (family === 6) return ipv6IsPrivate(host);

  return false;
}

/** Apakah alamat termasuk metadata cloud yang tidak pernah diizinkan. */
export function isMetadataAddress(address: string): boolean {
  const host = stripBrackets(address).toLowerCase();
  return (
    host === '169.254.169.254' ||
    host === '169.254.170.2' ||
    host === '100.100.100.200' ||
    host === 'fd00:ec2::254'
  );
}

function invalid(message: string, details?: Readonly<Record<string, unknown>>): ProviderError {
  return new ProviderError(message, {
    category: 'invalid_configuration',
    code: 'ERR_PROVIDER_URL_INVALID',
    ...(details === undefined ? {} : { details }),
  });
}

function parse(url: string): URL {
  try {
    return new URL(url);
  } catch {
    // Jangan menggemakan URL mentah: bisa saja berisi credential pengguna.
    throw invalid('URL tidak valid.');
  }
}

function hasCredentials(url: URL): boolean {
  return url.username.length > 0 || url.password.length > 0;
}

function enforceTransport(url: URL, options: UrlPolicyOptions): void {
  if (url.protocol === 'https:') {
    return;
  }

  if (url.protocol !== 'http:') {
    throw invalid(`Skema URL harus https (atau http untuk loopback): ${url.protocol}`);
  }

  if (options.allowInsecureHttp !== true) {
    throw invalid('HTTP tidak diizinkan; gunakan HTTPS atau aktifkan allowInsecureHttp.', {
      protocol: url.protocol,
    });
  }

  if (!isLoopbackHost(url.hostname)) {
    throw invalid('HTTP hanya diizinkan untuk localhost/loopback.', {
      host: url.hostname,
    });
  }
}

/**
 * Memeriksa IP literal pada URL. Metadata cloud selalu ditolak, termasuk saat
 * `allowPrivateNetwork` aktif.
 */
export function assertHostAllowed(hostname: string, options: UrlPolicyOptions = {}): void {
  const host = stripBrackets(hostname);

  if (isMetadataAddress(host)) {
    throw new ProviderError('Alamat metadata cloud diblokir.', {
      category: 'invalid_configuration',
      code: 'ERR_PROVIDER_METADATA_BLOCKED',
    });
  }

  if (isIP(host) === 0 || options.allowPrivateNetwork === true) {
    return;
  }

  if (isPrivateAddress(host) && !isLoopbackHost(host)) {
    throw new ProviderError('IP private diblokir; aktifkan allowPrivateNetwork bila disengaja.', {
      category: 'invalid_configuration',
      code: 'ERR_PROVIDER_PRIVATE_NETWORK_BLOCKED',
      details: { host },
    });
  }
}

/**
 * Memvalidasi `baseUrl` provider.
 *
 * Aturan: HTTPS wajib secara default; HTTP hanya loopback dengan opt-in;
 * credential di URL, query, dan fragment ditolak; IP private ditolak kecuali
 * pengguna mengaktifkan `allowPrivateNetwork`.
 */
export function validateBaseUrl(raw: string, options: UrlPolicyOptions = {}): URL {
  const trimmed = raw.trim();
  if (trimmed.length === 0) {
    throw invalid('baseUrl tidak boleh kosong.');
  }

  const url = parse(trimmed);

  if (hasCredentials(url)) {
    throw invalid('baseUrl tidak boleh berisi username/password.');
  }

  if (url.search.length > 0 || url.hash.length > 0) {
    throw invalid('baseUrl tidak boleh berisi query atau fragment.');
  }

  enforceTransport(url, options);
  assertHostAllowed(url.hostname, options);

  url.pathname = url.pathname.replace(/\/+$/, '');
  return url;
}

/** Validasi URL redirect; query boleh, credential tidak. */
export function validateRedirectUrl(raw: string, options: UrlPolicyOptions = {}): URL {
  const url = parse(raw);

  if (hasCredentials(url)) {
    throw new ProviderError('Redirect berisi credential di URL dan ditolak.', {
      category: 'bad_request',
      code: 'ERR_PROVIDER_REDIRECT_REJECTED',
    });
  }

  // Metadata dicek sebelum transport agar tetap ditolak dengan kategori redirect,
  // bukan sekadar "URL tidak valid".
  if (isMetadataAddress(url.hostname)) {
    throw new ProviderError('Redirect ke alamat metadata cloud diblokir.', {
      category: 'bad_request',
      code: 'ERR_PROVIDER_REDIRECT_REJECTED',
    });
  }

  enforceTransport(url, options);

  const host = stripBrackets(url.hostname);
  if (
    isIP(host) !== 0 &&
    isPrivateAddress(host) &&
    !isLoopbackHost(host) &&
    options.allowPrivateNetwork !== true
  ) {
    throw new ProviderError('Redirect ke alamat private ditolak.', {
      category: 'bad_request',
      code: 'ERR_PROVIDER_REDIRECT_REJECTED',
      details: { host },
    });
  }

  return url;
}

/**
 * Memeriksa hasil resolusi DNS agar hostname tidak berujung ke jaringan privat.
 *
 * Metadata cloud diperiksa lebih dulu: `allowPrivateNetwork` tidak boleh
 * membuka akses ke endpoint metadata.
 */
export function assertAddressesAllowed(
  hostname: string,
  addresses: readonly string[],
  options: UrlPolicyOptions = {},
): void {
  for (const address of addresses) {
    if (isMetadataAddress(address)) {
      throw new ProviderError('Host mengarah ke alamat metadata cloud dan diblokir.', {
        category: 'invalid_configuration',
        code: 'ERR_PROVIDER_METADATA_BLOCKED',
        details: { host: hostname },
      });
    }
  }

  if (options.allowPrivateNetwork === true) {
    return;
  }

  if (isLoopbackHost(hostname)) {
    return;
  }

  for (const address of addresses) {
    if (isPrivateAddress(address)) {
      throw new ProviderError(
        `Host ${hostname} mengarah ke alamat private (${address}) dan diblokir.`,
        {
          category: 'invalid_configuration',
          code: 'ERR_PROVIDER_PRIVATE_NETWORK_BLOCKED',
          details: { host: hostname },
        },
      );
    }
  }
}

/** Menggabungkan baseUrl dengan path endpoint. */
export function joinEndpoint(baseUrl: string, path: string): URL {
  const base = baseUrl.replace(/\/+$/, '');
  const suffix = path.replace(/^\/+/, '');
  return new URL(`${base}/${suffix}`);
}
