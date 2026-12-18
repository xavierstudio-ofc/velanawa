// © 2026 Velanawa · Dibuat oleh Xavier · MIT License · VLNW-XVR-20261214

import { describe, expect, it } from 'vitest';

import { ToolRegistry } from '../../src/agent/tools.js';
import {
  DEFAULT_BROWSER_LIMITS,
  registerBrowserTools,
  stripHtml,
} from '../../src/tools/browser.js';

const context = {
  workspace: process.cwd(),
  signal: new AbortController().signal,
  budget: {} as never,
};

describe('stripHtml', () => {
  it('membuang tag, script, dan style', () => {
    const html =
      '<html><head><style>p{color:red}</style></head>' +
      '<body><script>alert(1)</script><p>Halo&nbsp;dunia</p></body></html>';
    expect(stripHtml(html)).toBe('Halo dunia');
  });

  it('mendekode entitas umum', () => {
    expect(stripHtml('<p>a &amp; b &lt;c&gt; &quot;d&quot; &#39;e&#39;</p>')).toBe(
      'a & b <c> "d" \'e\'',
    );
  });
});

describe('registerBrowserTools', () => {
  it('mendaftarkan fetch_url sebagai permission network', () => {
    const registry = new ToolRegistry();
    registerBrowserTools(registry);

    const tool = registry.get('fetch_url');
    expect(tool?.permission).toBe('network');
    expect(tool?.description).toContain('HTTPS');
    expect(DEFAULT_BROWSER_LIMITS.maxBytes).toBeGreaterThan(0);
  });

  it('menolak URL kosong dan URL tidak valid tanpa menyentuh jaringan', async () => {
    const registry = new ToolRegistry();
    registerBrowserTools(registry);
    const tool = registry.get('fetch_url');
    if (tool === undefined) {
      throw new Error('fetch_url tidak terdaftar');
    }

    expect(await tool.execute({}, context)).toEqual({
      output: 'Field "url" wajib diisi.',
      isError: true,
    });

    const bad = await tool.execute({ url: 'bukan url' }, context);
    expect(bad.isError).toBe(true);
    expect(bad.output).toContain('URL tidak valid');
  });
});
