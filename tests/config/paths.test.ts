// © 2026 Velanawa · Dibuat oleh Xavier · All Rights Reserved · VLNW-XVR-20261214

import { describe, expect, it } from 'vitest';

import { resolveAppPaths } from '../../src/config/paths.js';
import { VelanawaError } from '../../src/shared/errors.js';

describe('resolveAppPaths — Windows', () => {
  it('memakai APPDATA dan LOCALAPPDATA bila tersedia', () => {
    const paths = resolveAppPaths({
      platform: 'win32',
      env: {
        APPDATA: 'C:\\Users\\Xavier\\AppData\\Roaming',
        LOCALAPPDATA: 'C:\\Users\\Xavier\\AppData\\Local',
      },
      homeDir: 'C:\\Users\\Xavier',
    });

    expect(paths.configDir).toBe('C:\\Users\\Xavier\\AppData\\Roaming\\Velanawa');
    expect(paths.dataDir).toBe('C:\\Users\\Xavier\\AppData\\Local\\Velanawa');
    expect(paths.cacheDir).toBe('C:\\Users\\Xavier\\AppData\\Local\\Velanawa\\Cache');
    expect(paths.logDir).toBe('C:\\Users\\Xavier\\AppData\\Local\\Velanawa\\Logs');
  });

  it('jatuh ke folder home bila variabel lingkungan kosong', () => {
    const paths = resolveAppPaths({
      platform: 'win32',
      env: { APPDATA: '   ', LOCALAPPDATA: '' },
      homeDir: 'D:\\home\\xavier',
    });

    expect(paths.configDir).toBe('D:\\home\\xavier\\AppData\\Roaming\\Velanawa');
    expect(paths.dataDir).toBe('D:\\home\\xavier\\AppData\\Local\\Velanawa');
  });
});

describe('resolveAppPaths — macOS', () => {
  it('memakai Application Support, Caches, dan Logs', () => {
    const paths = resolveAppPaths({
      platform: 'darwin',
      env: {},
      homeDir: '/Users/xavier',
    });

    expect(paths.configDir).toBe('/Users/xavier/Library/Application Support/Velanawa');
    expect(paths.dataDir).toBe('/Users/xavier/Library/Application Support/Velanawa');
    expect(paths.cacheDir).toBe('/Users/xavier/Library/Caches/Velanawa');
    expect(paths.logDir).toBe('/Users/xavier/Library/Logs/Velanawa');
  });
});

describe('resolveAppPaths — Linux/XDG', () => {
  it('memakai default XDG bila variabel tidak diset', () => {
    const paths = resolveAppPaths({ platform: 'linux', env: {}, homeDir: '/home/xavier' });

    expect(paths.configDir).toBe('/home/xavier/.config/velanawa');
    expect(paths.dataDir).toBe('/home/xavier/.local/share/velanawa');
    expect(paths.cacheDir).toBe('/home/xavier/.cache/velanawa');
    expect(paths.logDir).toBe('/home/xavier/.local/state/velanawa');
  });

  it('menghormati XDG_* yang diset pengguna', () => {
    const paths = resolveAppPaths({
      platform: 'linux',
      env: {
        XDG_CONFIG_HOME: '/etc/xdg',
        XDG_DATA_HOME: '/srv/data',
        XDG_CACHE_HOME: '/srv/cache',
        XDG_STATE_HOME: '/srv/state',
      },
      homeDir: '/home/xavier',
    });

    expect(paths.configDir).toBe('/etc/xdg/velanawa');
    expect(paths.dataDir).toBe('/srv/data/velanawa');
    expect(paths.cacheDir).toBe('/srv/cache/velanawa');
    expect(paths.logDir).toBe('/srv/state/velanawa');
  });
});

describe('resolveAppPaths — override', () => {
  it('menerima override absolut dan menormalkannya', () => {
    const paths = resolveAppPaths({
      platform: 'linux',
      env: { VELANAWA_CONFIG_DIR: '/custom/velanawa//config/' },
      homeDir: '/home/xavier',
    });

    expect(paths.configDir).toBe('/custom/velanawa/config');
  });

  it('menolak override relatif dengan kode error yang jelas', () => {
    try {
      resolveAppPaths({
        platform: 'linux',
        env: { VELANAWA_CONFIG_DIR: 'relatif/config' },
        homeDir: '/home/xavier',
      });
    } catch (error) {
      expect(error).toBeInstanceOf(VelanawaError);
      expect((error as VelanawaError).code).toBe('ERR_CONFIG_PATH_NOT_ABSOLUTE');
      expect((error as VelanawaError).details).toEqual({
        variable: 'VELANAWA_CONFIG_DIR',
        value: 'relatif/config',
      });
      return;
    }

    throw new Error('resolveAppPaths seharusnya menolak path relatif.');
  });

  it('mengabaikan override kosong', () => {
    const paths = resolveAppPaths({
      platform: 'linux',
      env: { VELANAWA_DATA_DIR: '  ' },
      homeDir: '/home/xavier',
    });

    expect(paths.dataDir).toBe('/home/xavier/.local/share/velanawa');
  });

  it('mengembalikan objek beku', () => {
    const paths = resolveAppPaths({ platform: 'linux', env: {}, homeDir: '/home/xavier' });
    expect(Object.isFrozen(paths)).toBe(true);
  });
});
