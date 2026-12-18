// © 2026 Velanawa · Dibuat oleh Xavier · All Rights Reserved · VLNW-XVR-20261214

/**
 * Smoke test artefak build.
 *
 * Memastikan `dist/index.js` dapat diimpor sebagai ESM oleh Node dan
 * mengekspor identitas produk beserta notice kepemilikan.
 */

const artifactUrl = new URL('../dist/index.js', import.meta.url);

function fail(message) {
  process.stderr.write(`SMOKE FAIL: ${message}\n`);
  process.exit(1);
}

let module;
try {
  module = await import(artifactUrl.href);
} catch (error) {
  fail(`dist/index.js tidak dapat diimpor: ${error instanceof Error ? error.message : error}`);
}

const requiredExports = [
  'PRODUCT_NAME',
  'EXECUTABLE_NAME',
  'LICENSE_ID',
  'COPYRIGHT_NOTICE',
  'VERSION',
  'versionBanner',
  'VelanawaError',
];

for (const name of requiredExports) {
  if (!(name in module)) {
    fail(`export "${name}" tidak ditemukan pada dist/index.js`);
  }
}

if (module.PRODUCT_NAME !== 'Velanawa') {
  fail(`PRODUCT_NAME tidak sesuai: ${String(module.PRODUCT_NAME)}`);
}

const banner = module.versionBanner();
if (!banner.includes('VLNW-XVR-20261214') || !banner.includes('Xavier')) {
  fail(`banner kehilangan notice kepemilikan: ${banner}`);
}

const error = new module.VelanawaError('uji', { code: 'ERR_SMOKE' });
if (error.code !== 'ERR_SMOKE' || !(error instanceof Error)) {
  fail('VelanawaError tidak berperilaku sebagai Error berkode');
}

process.stdout.write(`SMOKE OK: ${banner}\n`);
