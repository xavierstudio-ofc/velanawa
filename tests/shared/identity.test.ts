// © 2026 Velanawa · Dibuat oleh Xavier · All Rights Reserved · VLNW-XVR-20261214

import { describe, expect, it } from 'vitest';

import {
  COPYRIGHT_NOTICE,
  EXECUTABLE_NAME,
  LICENSE_ID,
  OWNER_NAME,
  PRODUCT_NAME,
  sourceHeader,
  versionBanner,
  versionLine,
} from '../../src/shared/identity.js';
import { VERSION } from '../../src/shared/version.js';

describe('identitas produk', () => {
  it('memakai nama produk dan executable yang benar', () => {
    expect(PRODUCT_NAME).toBe('Velanawa');
    expect(EXECUTABLE_NAME).toBe('velanawa');
  });

  it('mencantumkan pemilik dan ID lisensi pada notice kepemilikan', () => {
    expect(OWNER_NAME).toBe('Xavier');
    expect(LICENSE_ID).toBe('VLNW-XVR-20261214');
    expect(COPYRIGHT_NOTICE).toBe(
      '© 2026 Velanawa · Dibuat oleh Xavier · All Rights Reserved · VLNW-XVR-20261214',
    );
  });

  it('menyusun header source dengan notice kepemilikan', () => {
    expect(sourceHeader()).toBe(`// ${COPYRIGHT_NOTICE}`);
    expect(sourceHeader('#')).toBe(`# ${COPYRIGHT_NOTICE}`);
  });

  it('menyusun baris versi dan banner --version', () => {
    expect(versionLine()).toBe(`Velanawa ${VERSION}`);
    expect(versionBanner()).toBe(`Velanawa ${VERSION} · ${COPYRIGHT_NOTICE}`);
    expect(versionBanner()).toContain('Xavier');
  });
});
