// © 2026 Velanawa · Dibuat oleh Xavier · All Rights Reserved · VLNW-XVR-20261214

import { ProviderError } from './errors.js';

/** Awalan referensi secret yang didukung. */
export const SECRET_REF_PREFIX = 'env:';

/** Referensi secret: nama variabel environment, atau tanpa auth sama sekali. */
export type SecretReference =
  { readonly kind: 'env'; readonly name: string } | { readonly kind: 'none' };

const ENV_NAME = /^[A-Za-z_][A-Za-z0-9_]*$/;

/**
 * Mem-parse referensi secret tanpa pernah memegang nilainya.
 *
 * Format yang didukung: `env:NAMA_VARIABEL`, atau string kosong untuk endpoint
 * tanpa autentikasi (Ollama, LM Studio, gateway lokal). Nilai key tidak pernah
 * ditulis ke config, session, atau log.
 */
export function parseSecretRef(ref: string): SecretReference {
  if (ref.trim().length === 0) {
    return { kind: 'none' };
  }

  if (!ref.startsWith(SECRET_REF_PREFIX)) {
    throw new ProviderError(`Referensi secret harus berformat ${SECRET_REF_PREFIX}NAMA_VARIABEL.`, {
      category: 'invalid_configuration',
      code: 'ERR_PROVIDER_SECRET_REF_INVALID',
    });
  }

  const name = ref.slice(SECRET_REF_PREFIX.length);
  if (!ENV_NAME.test(name)) {
    throw new ProviderError(
      `Nama variabel pada referensi secret tidak valid: ${name || '(kosong)'}.`,
      { category: 'invalid_configuration', code: 'ERR_PROVIDER_SECRET_REF_INVALID' },
    );
  }

  return { kind: 'env', name };
}

/** Mengambil nilai secret dari environment pada saat dipakai. */
export function resolveSecret(
  ref: string,
  env: Readonly<Record<string, string | undefined>>,
): string {
  const parsed = parseSecretRef(ref);
  if (parsed.kind === 'none') {
    return '';
  }

  const value = env[parsed.name]?.trim();

  if (value === undefined || value.length === 0) {
    throw new ProviderError(`Secret tidak tersedia: variabel ${parsed.name} belum diset.`, {
      category: 'secret_unavailable',
      code: 'ERR_PROVIDER_SECRET_MISSING',
      details: { variable: parsed.name },
    });
  }

  // Secret dipakai langsung sebagai header; CRLF akan menjadi header injection.
  if (/[\r\n]/.test(value)) {
    throw new ProviderError(`Nilai secret ${parsed.name} mengandung baris baru dan ditolak.`, {
      category: 'invalid_configuration',
      code: 'ERR_PROVIDER_SECRET_INVALID',
      details: { variable: parsed.name },
    });
  }

  return value;
}

/** Membuat referensi secret untuk nama variabel yang sudah valid. */
export function envSecretRef(name: string): string {
  if (!ENV_NAME.test(name)) {
    throw new ProviderError(`Nama variabel lingkungan tidak valid: ${name}`, {
      category: 'invalid_configuration',
      code: 'ERR_PROVIDER_SECRET_NAME_INVALID',
    });
  }

  return `${SECRET_REF_PREFIX}${name}`;
}
