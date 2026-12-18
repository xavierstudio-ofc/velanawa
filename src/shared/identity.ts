// © 2026 Velanawa · Dibuat oleh Xavier · All Rights Reserved · VLNW-XVR-20261214

import { VERSION } from './version.js';

/** Nama produk yang tampil di UI, help, dokumentasi, dan output CLI. */
export const PRODUCT_NAME = 'Velanawa';

/** Nama executable yang dipasang ke PATH pengguna. */
export const EXECUTABLE_NAME = 'velanawa';

/** Pemilik produk. Tidak boleh diganti. */
export const OWNER_NAME = 'Xavier';

/** ID lisensi produk. */
export const LICENSE_ID = 'VLNW-XVR-20261214';

/** Tahun kepemilikan yang tercantum pada notice. */
export const COPYRIGHT_YEAR = 2026;

/**
 * Notice kepemilikan lengkap.
 *
 * Notice ini wajib tampil di README, `velanawa --version`, `velanawa about`,
 * dan footer dokumentasi. Dilarang dihapus, diubah, atau disamarkan.
 */
export const COPYRIGHT_NOTICE = `© ${COPYRIGHT_YEAR} ${PRODUCT_NAME} · Dibuat oleh ${OWNER_NAME} · All Rights Reserved · ${LICENSE_ID}`;

/** Notice singkat yang wajib tampil di `--version` dan `velanawa about`. */
export const OWNER_NOTICE = `© ${PRODUCT_NAME} · Dibuat oleh ${OWNER_NAME}`;

/** Header komentar untuk source file baru. */
export function sourceHeader(commentPrefix = '//'): string {
  return `${commentPrefix} ${COPYRIGHT_NOTICE}`;
}

/** Baris versi, misalnya `Velanawa 1.0.0`. */
export function versionLine(): string {
  return `${PRODUCT_NAME} ${VERSION}`;
}

/** Baris versi beserta notice kepemilikan untuk `--version`. */
export function versionBanner(): string {
  return `${versionLine()} · ${COPYRIGHT_NOTICE}`;
}
