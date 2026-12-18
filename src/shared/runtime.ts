// © 2026 Velanawa · Dibuat oleh Xavier · All Rights Reserved · VLNW-XVR-20261214

/** Versi Node.js minimum yang didukung (lihat `package.json` → `engines`). */
export const MIN_NODE_MAJOR = 22;

/** Mengambil major version dari string versi Node (`v22.14.0` atau `22.14.0`). */
export function parseNodeMajor(version: string): number | undefined {
  const match = /^v?(\d+)\.\d+\.\d+/.exec(version.trim());
  const major = match?.[1];
  if (major === undefined) {
    return undefined;
  }

  return Number.parseInt(major, 10);
}

/** Memeriksa apakah versi Node memenuhi batas minimum Velanawa. */
export function isNodeVersionSupported(version: string): boolean {
  const major = parseNodeMajor(version);
  return major !== undefined && major >= MIN_NODE_MAJOR;
}
