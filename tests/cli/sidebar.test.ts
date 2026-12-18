// © 2026 Velanawa · Dibuat oleh Xavier · MIT License · VLNW-XVR-20261214

import { describe, expect, it } from 'vitest';

import { SUBAGENT_PROFILES } from '../../src/agent/subagent.js';
import {
  AGENT_ROLES,
  SIDEBAR_PAGES,
  delegatedProfiles,
  delegationHint,
  describeAgent,
  isReadOnlyAgent,
  listAgents,
  parseAgentRole,
  parseSidebarPage,
  renderSidebar,
} from '../../src/cli/ui/sidebar.js';

const settings = { mode: 'build', effort: 'medium', model: 'lokal/model-a', workspace: '/tmp/p' };

describe('parseAgentRole', () => {
  it('mengenali semua peran', () => {
    for (const role of AGENT_ROLES) {
      expect(parseAgentRole(role.toUpperCase())).toBe(role);
    }
  });

  it('menolak nama tak dikenal', () => {
    expect(parseAgentRole('turbo')).toBeNull();
  });
});

describe('parseSidebarPage', () => {
  it('hanya menerima dua halaman', () => {
    expect(SIDEBAR_PAGES).toEqual(['sessions', 'agents']);
    expect(parseSidebarPage(' agents ')).toBe('agents');
    expect(parseSidebarPage('ketiga')).toBeNull();
  });
});

describe('delegasi agent', () => {
  it('setiap profil delegasi benar-benar dikenal subagent', () => {
    for (const profile of delegatedProfiles()) {
      expect(SUBAGENT_PROFILES).toContain(profile);
    }
  });

  it('plan, explorer, dan reviewer tidak boleh menulis', () => {
    expect(isReadOnlyAgent('plan')).toBe(true);
    expect(isReadOnlyAgent('explorer')).toBe(true);
    expect(isReadOnlyAgent('reviewer')).toBe(true);
    expect(isReadOnlyAgent('build')).toBe(false);
    expect(isReadOnlyAgent('editor')).toBe(false);
    expect(describeAgent('lead').profile).toBe('editor');
  });

  it('hanya lead yang mendapat instruksi delegasi', () => {
    expect(delegationHint('lead')).toContain('subagent_run');
    expect(delegationHint('build')).toBeNull();
    expect(delegationHint('plan')).toBeNull();
  });
});

describe('renderSidebar', () => {
  it('halaman sesi memuat setting dan daftar sesi', () => {
    const lines = renderSidebar({
      page: 'sessions',
      sessions: [
        { id: 'abc', createdAt: '2026-12-18', eventCount: 3, active: true },
        { id: 'def', createdAt: '2026-12-17', eventCount: 1, active: false },
      ],
      settings,
      activeAgent: 'build',
      width: 40,
    }).join('\n');

    expect(lines).toContain('[sesi]');
    expect(lines).toContain('model   lokal/model-a');
    expect(lines).toContain('> abc');
    expect(lines).toContain('3 event');
  });

  it('halaman agent menandai agent aktif dan tidak melebihi lebar', () => {
    const rows = renderSidebar({
      page: 'agents',
      sessions: [],
      settings,
      activeAgent: 'reviewer',
      width: 22,
    });

    const text = rows.join('\n');
    expect(text).toContain('[agent]');
    expect(text).toContain('agent aktif: reviewer');
    expect(text).toContain('> reviewer');
    for (const row of rows) {
      expect(row.replace(/…$/, '').length).toBeLessThanOrEqual(22);
    }
  });

  it('daftar sesi kosong tidak menampilkan baris palsu', () => {
    const text = renderSidebar({
      page: 'sessions',
      sessions: [],
      settings,
      activeAgent: 'build',
      width: 30,
    }).join('\n');

    expect(text).toContain('belum ada');
    expect(text).not.toContain('> ');
  });

  it('setiap agent muncul di sidebar', () => {
    const text = renderSidebar({
      page: 'agents',
      sessions: [],
      settings,
      activeAgent: 'build',
      width: 34,
    }).join('\n');

    for (const agent of listAgents()) {
      expect(text).toContain(agent.label);
    }
  });

  it('menandai agent yang sedang memegang tugas', () => {
    const text = renderSidebar({
      page: 'agents',
      sessions: [],
      settings,
      activeAgent: 'lead',
      width: 40,
      tasks: [{ agent: 'explorer', objective: 'cari konteks repo' }],
    }).join('\n');

    expect(text).toContain('◐');
    expect(text).toContain('→ cari konteks repo');
  });

  it('tanpa tugas tidak ada penanda kerja', () => {
    const text = renderSidebar({
      page: 'agents',
      sessions: [],
      settings,
      activeAgent: 'lead',
      width: 40,
    }).join('\n');

    expect(text).not.toContain('◐');
  });
});
