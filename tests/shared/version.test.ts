// © 2026 Velanawa · Dibuat oleh Xavier · All Rights Reserved · VLNW-XVR-20261214

import { readFileSync } from 'node:fs';

import { describe, expect, it } from 'vitest';

import { VERSION } from '../../src/shared/version.js';

interface PackageManifest {
  readonly name: string;
  readonly version: string;
}

const manifest = JSON.parse(
  readFileSync(new URL('../../package.json', import.meta.url), 'utf8'),
) as PackageManifest;

describe('sinkronisasi versi', () => {
  it('VERSION sama dengan version di package.json', () => {
    expect(VERSION).toBe(manifest.version);
  });

  it('nama paket adalah velanawa', () => {
    expect(manifest.name).toBe('velanawa');
  });

  it('versi mengikuti format semver', () => {
    expect(VERSION).toMatch(/^\d+\.\d+\.\d+(?:-[0-9A-Za-z.-]+)?$/);
  });
});
