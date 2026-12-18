// © 2026 Velanawa · Dibuat oleh Xavier · All Rights Reserved · VLNW-XVR-20261214

import { describe, expect, it } from 'vitest';

import {
  isNodeVersionSupported,
  MIN_NODE_MAJOR,
  parseNodeMajor,
} from '../../src/shared/runtime.js';

describe('parseNodeMajor', () => {
  it('membaca versi dengan dan tanpa awalan v', () => {
    expect(parseNodeMajor('v22.14.0')).toBe(22);
    expect(parseNodeMajor('26.13.1')).toBe(26);
  });

  it('menolak string yang bukan versi', () => {
    expect(parseNodeMajor('22')).toBeUndefined();
    expect(parseNodeMajor('node')).toBeUndefined();
    expect(parseNodeMajor('')).toBeUndefined();
  });
});

describe('isNodeVersionSupported', () => {
  it('menerima versi minimum dan yang lebih baru', () => {
    expect(isNodeVersionSupported(`v${MIN_NODE_MAJOR}.0.0`)).toBe(true);
    expect(isNodeVersionSupported('v26.13.1')).toBe(true);
  });

  it('menolak versi di bawah minimum', () => {
    expect(isNodeVersionSupported(`v${MIN_NODE_MAJOR - 1}.9.0`)).toBe(false);
    expect(isNodeVersionSupported('tidak-valid')).toBe(false);
  });
});
