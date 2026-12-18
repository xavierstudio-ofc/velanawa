// © 2026 Velanawa · Dibuat oleh Xavier · All Rights Reserved · VLNW-XVR-20261214

/** Placeholder pengganti secret pada output. */
export const REDACTION_PLACEHOLDER = '[REDACTED]';

/**
 * Pola credential umum yang harus hilang dari log/error.
 *
 * Redaksi berbasis pola tetap diperlukan karena nilai secret bisa saja tidak
 * diketahui saat error dibuat (misalnya bocor di body respons server).
 */
const PATTERNS: readonly RegExp[] = [
  /\b(?:sk|pk|rk|sk-ant|sk-proj)-[A-Za-z0-9_-]{8,}\b/g,
  /\b(?:ghp|gho|ghu|ghs|ghr|glpat|npm|pypi|xox[abp])[-_][A-Za-z0-9_-]{8,}\b/g,
  /\b(?:AKIA|ASIA|AIza)[A-Za-z0-9_-]{10,}\b/g,
  /\bBearer\s+[A-Za-z0-9._~+/=-]{4,}/gi,
  /\beyJ[A-Za-z0-9_-]{8,}\.[A-Za-z0-9_-]{4,}\.[A-Za-z0-9_-]{4,}\b/g,
  /-----BEGIN [A-Z ]*PRIVATE KEY-----[\s\S]*?-----END [A-Z ]*PRIVATE KEY-----/g,
  /\b[a-z][a-z0-9+.-]*:\/\/[^/\s:@]+:[^/\s@]+@/gi,
  /("?(?:api[_-]?key|authorization|x-api-key|access[_-]?token|secret)"?\s*[:=]\s*"?)([^"\s,}]+)/gi,
];

/** Menghapus secret yang diketahui maupun yang berbentuk umum dari teks. */
export function redact(text: string, secrets: readonly string[] = []): string {
  let output = text;

  for (const secret of secrets) {
    if (secret.length >= 4) {
      output = output.split(secret).join(REDACTION_PLACEHOLDER);
    }
  }

  for (const pattern of PATTERNS) {
    output = output.replace(pattern, (_match, prefix: unknown, value: unknown) => {
      if (typeof prefix === 'string' && typeof value === 'string') {
        return `${prefix}${REDACTION_PLACEHOLDER}`;
      }

      return REDACTION_PLACEHOLDER;
    });
  }

  return output;
}

/** Redactor dengan daftar secret yang diketahui, dipakai berulang per request. */
export class Redactor {
  readonly #secrets: string[] = [];

  addSecret(secret: string): this {
    if (secret.length >= 4 && !this.#secrets.includes(secret)) {
      this.#secrets.push(secret);
    }

    return this;
  }

  redact(text: string): string {
    return redact(text, this.#secrets);
  }

  /** Apakah teks mengandung salah satu secret yang diketahui. */
  containsSecret(text: string): boolean {
    return this.#secrets.some((secret) => text.includes(secret));
  }
}

/** Memotong teks agar error tidak membawa payload besar. */
export function truncate(text: string, maxLength = 400): string {
  if (text.length <= maxLength) {
    return text;
  }

  return `${text.slice(0, maxLength)}… (dipotong)`;
}
