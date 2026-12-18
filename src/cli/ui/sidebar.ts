// © 2026 Velanawa · Dibuat oleh Xavier · MIT License · VLNW-XVR-20261214

import { SUBAGENT_PROFILES, type SubagentProfile } from '../../agent/subagent.js';

/**
 * Agent yang muncul di sidebar.
 *
 * Tiga profil subagent yang sudah ada dipetakan ke peran yang terlihat
 * pengguna, ditambah dua peran orkestrasi. `lead` memerintahkan agent lain
 * lewat `subagent_run`; `build` dan `plan` adalah mode kerja utama.
 */
export const AGENT_ROLES = ['build', 'plan', 'lead', 'explorer', 'reviewer', 'editor'] as const;

export type AgentRole = (typeof AGENT_ROLES)[number];

export interface AgentDescriptor {
  readonly role: AgentRole;
  readonly label: string;
  readonly description: string;
  /** Profil subagent yang dipakai saat peran ini mendelegasikan tugas. */
  readonly profile: SubagentProfile | null;
}

const AGENTS: Readonly<Record<AgentRole, AgentDescriptor>> = Object.freeze({
  build: {
    role: 'build',
    label: 'build',
    description: 'menulis dan mengubah file',
    profile: null,
  },
  plan: {
    role: 'plan',
    label: 'plan',
    description: 'membaca dan menganalisis tanpa menulis',
    profile: null,
  },
  lead: {
    role: 'lead',
    label: 'lead',
    description: 'memecah tugas dan memerintahkan agent lain',
    profile: 'editor',
  },
  explorer: {
    role: 'explorer',
    label: 'explorer',
    description: 'menelusuri file dan mencari konteks',
    profile: 'explorer',
  },
  reviewer: {
    role: 'reviewer',
    label: 'reviewer',
    description: 'meninjau diff dan riwayat git',
    profile: 'reviewer',
  },
  editor: {
    role: 'editor',
    label: 'editor',
    description: 'menerapkan patch yang sudah disetujui',
    profile: 'editor',
  },
});

export function describeAgent(role: AgentRole): AgentDescriptor {
  return AGENTS[role];
}

export function listAgents(): readonly AgentDescriptor[] {
  return AGENT_ROLES.map((role) => AGENTS[role]);
}

/** Nama peran; `null` bila tidak dikenal. */
export function parseAgentRole(input: string): AgentRole | null {
  const value = input.trim().toLowerCase();
  return (AGENT_ROLES as readonly string[]).includes(value) ? (value as AgentRole) : null;
}

/** Agent yang hanya membaca; dipakai untuk memaksa mode plan. */
export function isReadOnlyAgent(role: AgentRole): boolean {
  return role === 'plan' || role === 'explorer' || role === 'reviewer';
}

/**
 * Instruksi delegasi untuk agent aktif; `null` bila agent bekerja sendiri.
 *
 * `lead` adalah satu-satunya peran yang diminta memecah tugas ke agent lain,
 * karena `subagent_run` sudah tersedia sebagai tool biasa.
 */
export function delegationHint(role: AgentRole): string | null {
  if (role !== 'lead') {
    return null;
  }

  return (
    'Pecah tugas menjadi langkah kecil dan delegasikan lewat subagent_run: ' +
    'profil explorer untuk mencari konteks, reviewer untuk meninjau, ' +
    'editor untuk menerapkan perubahan. Jalankan maksimal tiga subagent sekaligus ' +
    'dan pastikan tidak ada dua yang menulis file yang sama.\n'
  );
}

/** Dua halaman sidebar; halaman 1 default karena berisi sesi dan setting. */
export const SIDEBAR_PAGES = ['sessions', 'agents'] as const;

export type SidebarPage = (typeof SIDEBAR_PAGES)[number];

export function parseSidebarPage(input: string): SidebarPage | null {
  const value = input.trim().toLowerCase();
  return (SIDEBAR_PAGES as readonly string[]).includes(value) ? (value as SidebarPage) : null;
}

export interface SidebarSession {
  readonly id: string;
  readonly createdAt: string;
  readonly eventCount: number;
  readonly active: boolean;
}

export interface SidebarSettings {
  readonly mode: string;
  readonly effort: string;
  readonly model: string | null;
  readonly workspace: string;
}

/** Tugas yang sedang dipegang agent; opsional agar sidebar tetap bisa dipakai tanpa state. */
export interface SidebarTask {
  readonly agent: string;
  readonly objective: string;
}

/**
 * Merender sidebar sebagai teks.
 *
 * Lebar dibatasi agar tidak menabrak isi chat: sidebar adalah panel samping,
 * bukan pengganti kolom utama.
 */
export function renderSidebar(input: {
  readonly page: SidebarPage;
  readonly sessions: readonly SidebarSession[];
  readonly settings: SidebarSettings;
  readonly activeAgent: AgentRole;
  readonly width: number;
  /** Tugas berjalan; kosong berarti semua agent menganggur. */
  readonly tasks?: readonly SidebarTask[] | undefined;
}): readonly string[] {
  const width = Math.max(20, Math.min(input.width, 34));
  const rule = '─'.repeat(width);
  const lines: string[] = [];

  const tab = (page: SidebarPage, label: string): string =>
    page === input.page ? `[${label}]` : ` ${label} `;

  lines.push(`${tab('sessions', 'sesi')} ${tab('agents', 'agent')}`.slice(0, width));
  lines.push(rule);

  if (input.page === 'sessions') {
    const { settings } = input;
    lines.push(`mode    ${settings.mode}`);
    lines.push(`effort  ${settings.effort}`);
    lines.push(`model   ${settings.model ?? '-'}`);
    lines.push(rule);
    lines.push(`sesi (${String(input.sessions.length)})`);

    if (input.sessions.length === 0) {
      lines.push('  belum ada');
    }

    for (const session of input.sessions.slice(0, 8)) {
      const marker = session.active ? '>' : ' ';
      lines.push(` ${marker} ${session.id}`);
      lines.push(`   ${String(session.eventCount)} event`);
    }

    if (input.sessions.length > 8) {
      lines.push(`  +${String(input.sessions.length - 8)} lain`);
    }
  } else {
    lines.push(`agent aktif: ${input.activeAgent}`);
    lines.push(rule);

    const tasks = input.tasks ?? [];
    for (const agent of listAgents()) {
      const task = tasks.find((entry) => entry.agent === agent.role);
      // Ikon animasi diganti penanda statis di sidebar: sidebar dicetak
      // sekaligus, jadi tidak ada baris yang bisa digambar ulang.
      const marker = agent.role === input.activeAgent ? '>' : ' ';
      lines.push(task === undefined ? ` ${marker} ${agent.label}` : ` ${marker}◐ ${agent.label}`);
      lines.push(`   ${agent.description}`);

      if (task !== undefined) {
        const short =
          task.objective.length > width - 6
            ? `${task.objective.slice(0, width - 9)}...`
            : task.objective;
        lines.push(`   → ${short}`);
      }
    }
  }

  return lines.map((line) => (line.length > width ? `${line.slice(0, width - 1)}…` : line));
}

/** Daftar profil yang benar-benar dipakai delegasi; dipakai test kontrak. */
export function delegatedProfiles(): readonly SubagentProfile[] {
  return listAgents()
    .map((agent) => agent.profile)
    .filter((profile): profile is SubagentProfile => profile !== null)
    .filter((profile, index, all) => all.indexOf(profile) === index)
    .filter((profile) => SUBAGENT_PROFILES.includes(profile));
}
