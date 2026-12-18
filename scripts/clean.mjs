// © 2026 Velanawa · Dibuat oleh Xavier · All Rights Reserved · VLNW-XVR-20261214

import { rmSync } from 'node:fs';

const targets = ['../dist', '../coverage'];

for (const target of targets) {
  rmSync(new URL(target, import.meta.url), { recursive: true, force: true });
}
