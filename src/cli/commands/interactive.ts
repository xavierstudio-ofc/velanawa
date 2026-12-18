// © 2026 Velanawa · Dibuat oleh Xavier · MIT License · VLNW-XVR-20261214

import { createInterface, emitKeypressEvents } from 'node:readline';

import type { SkillPromptEntry } from '../../agent/context.js';
import {
  AGENT_MODES,
  DEFAULT_AGENT_MODE,
  DEFAULT_EFFORT,
  EFFORT_LEVELS,
  PLAN_MODE_POLICY,
  budgetForEffort,
  parseAgentMode,
  parseEffort,
  type AgentMode,
  type EffortLevel,
} from '../../agent/effort.js';
import { runAgent } from '../../agent/loop.js';
import { PolicyEngine } from '../../agent/policy.js';
import { SessionStore } from '../../agent/session-store.js';
import { SessionLog } from '../../agent/session.js';
import { ToolRegistry } from '../../agent/tools.js';
import { ConfigStore } from '../../config/store.js';
import { McpManager, type McpConnectionSummary, type McpNotice } from '../../mcp/manager.js';
import { McpConfigStore } from '../../mcp/store.js';
import { ProviderRegistry } from '../../provider/registry.js';
import { PRESETS, findPreset, type Preset } from '../../provider/presets.js';
import { PROTOCOLS, type Protocol } from '../../provider/types.js';
import { RateLimitCooldown } from '../../provider/routing.js';
import { adapterFor, prepareContext } from '../../provider/client.js';
import type { AdapterContext, ProviderAdapter, ProviderConfig } from '../../provider/types.js';
import { toError } from '../../shared/errors.js';
import { LICENSE_ID, OWNER_NOTICE, PRODUCT_NAME } from '../../shared/identity.js';
import { sanitizeTerminal } from '../../shared/terminal.js';
import { VERSION } from '../../shared/version.js';
import { createSubagentTool, type SubagentHost } from '../../agent/subagent.js';
import { TaskBoard } from '../../agent/tasks.js';
import { discoverSkills, type Skill, type SkillDiscovery } from '../../skills/skills.js';
import { registerFilesystemTools } from '../../tools/filesystem.js';
import { resolveActiveModel } from '../agent-runner.js';
import type { ActiveModel } from '../agent-runner.js';
import type { CliContext } from '../context.js';
import { renderBanner } from '../ui/banner.js';
import { writeErrorLine, writeLine, writeRaw } from '../ui/output.js';
import { createSlashMenu, type SlashMenu } from '../ui/slash-menu.js';
import { fitLine, openScreen, statusLine } from '../ui/screen.js';
import { StreamMirror, WorkingIndicator, describeDispatch } from '../ui/activity.js';
import {
  formatBytes,
  inspectAttachment,
  renderAttachments,
  type Attachment,
} from '../ui/attachment.js';
import {
  AGENT_ROLES,
  SIDEBAR_PAGES,
  delegationHint,
  describeAgent,
  isReadOnlyAgent,
  listAgents,
  parseAgentRole,
  parseSidebarPage,
  renderSidebar,
  type AgentRole,
  type SidebarPage,
  type SidebarSession,
} from '../ui/sidebar.js';
import { printUsage, type UsageSummary } from '../ui/usage.js';
import { resolveWorkspace } from '../workspace.js';
import { runAbout } from './about.js';
import { connectPreset, type ConnectResult } from './connect.js';
import { runConfig } from './config.js';
import { runDoctor } from './doctor.js';
import { runVersion } from './version.js';
import { buildApprovalPrompt } from '../ui/approval.js';
import { registerGitTools } from '../../tools/git.js';
import { registerPlannerTools } from '../../tools/planner.js';
import { registerBrowserTools } from '../../tools/browser.js';
import { detectVsCode, registerEditorTools } from '../../tools/editor.js';
import { registerShellTools } from '../../tools/shell.js';

type LineOutcome = 'continue' | 'exit';

/** Perintah lokal yang benar-benar tersedia saat ini. */
export const LOCAL_COMMANDS: readonly (readonly [string, string])[] = [
  ['/help', 'tampilkan bantuan ini'],
  ['/about', 'identitas, versi, lisensi, dan lokasi data'],
  ['/version', 'versi dan notice kepemilikan'],
  ['/config', 'lokasi direktori konfigurasi/data/cache/log'],
  ['/doctor', 'periksa lingkungan dan direktori lokal'],
  ['/skill', 'daftar skill; /skill use <nama>, /skill clear, /skill show <nama>'],
  ['/mcp', 'status server MCP yang terhubung di sesi ini'],
  ['/model', 'model aktif dan daftar fallback'],
  ['/effort', 'tingkat usaha: low, medium, high, max'],
  ['/mode', 'mode kerja agent: build atau plan'],
  ['/agent', 'pilih agent: build, plan, lead, explorer, reviewer, editor'],
  ['/attach', 'lampirkan file (semua jenis, termasuk mp4) untuk instruksi berikutnya'],
  ['/detach', 'hapus semua lampiran'],
  ['/sidebar', 'pindah halaman sidebar: sessions atau agents'],
  ['/sessions', 'daftar sesi tersimpan untuk dilanjutkan'],
  ['/connect', 'hubungkan endpoint: /connect (daftar) atau /connect <nama>'],
  ['/clear', 'bersihkan layar'],
  ['/exit', 'keluar (alias: /quit)'],
];

export interface ProviderSummary {
  /** Bisa berubah setelah `/connect` tanpa memulai ulang sesi. */
  count: number;
  defaultLabel: string | null;
  readonly error: string | null;
  /** Provider default (untuk subagent host); undefined bila belum ada. */
  provider?: ProviderConfig | undefined;
}

interface InteractiveState {
  readonly workspace: string;
  readonly session: SessionLog;
  readonly store: SessionStore;
  tools: ToolRegistry | undefined;
  controller: AbortController | undefined;
  /** Satu baris berikutnya dari readline; dipakai prompt utama dan approval. */
  readLine: () => Promise<string | null>;
  /** Hasil discovery skill terakhir (project untrusted, user trusted). */
  skillDiscovery: SkillDiscovery;
  /** Nama skill yang dipilih eksplisit untuk run berikutnya. */
  selectedSkills: string[];
  mcp: McpManager | undefined;
  /** Kandidat fallback yang sudah di-resolve untuk sesi ini. */
  fallback: ActiveModel['fallback'];
  /** Model aktif sesi ini (untuk `/model`). */
  activeModel: ActiveModel | undefined;
  /** Cooldown in-memory setelah `429 rate_limited`. */
  fallbackCooldown: RateLimitCooldown;
  /** Tingkat usaha agent; memengaruhi budget iterasi/tool/timeout. */
  effort: EffortLevel;
  /** Mode kerja: `build` boleh menulis, `plan` hanya membaca. */
  mode: AgentMode;
  /** Halaman sidebar aktif; halaman 1 = sesi + setting, halaman 2 = agent. */
  sidebar: SidebarPage;
  /** Agent yang sedang memimpin sesi ini. */
  agent: AgentRole;
  /** Lampiran yang menunggu instruksi berikutnya. */
  attachments: Attachment[];
  /** Papan tugas antar-agent; mencegah dua agent memegang objective yang sama. */
  tasks: TaskBoard;
  /** Output command yang dialirkan selama run; diganti tiap turn. */
  stream: StreamMirror;
}

async function loadProviderSummary(context: CliContext): Promise<ProviderSummary> {
  try {
    const registry = await ProviderRegistry.load(
      new ConfigStore({ configDir: context.paths.configDir }),
    );
    const selection = registry.config.defaultModel;

    return {
      count: registry.list().length,
      defaultLabel: selection === null ? null : `${selection.providerId}/${selection.modelId}`,
      error: null,
      ...(selection === null ? {} : { provider: registry.get(selection.providerId) }),
    };
  } catch (error) {
    return {
      count: 0,
      defaultLabel: null,
      error: error instanceof Error ? error.message : 'konfigurasi tidak dapat dibaca',
    };
  }
}

/** Menyegarkan ringkasan provider setelah `/connect`. */
async function refreshProviderSummary(
  context: CliContext,
  summary: ProviderSummary,
): Promise<void> {
  const next = await loadProviderSummary(context);
  summary.count = next.count;
  summary.defaultLabel = next.defaultLabel;
  summary.provider = next.provider;
}

function printStartup(context: CliContext, workspace: string, summary: ProviderSummary): void {
  for (const line of renderBanner({ columns: context.columns })) {
    writeLine(context, context.theme.paint('primary', line));
  }

  writeLine(context);
  writeLine(
    context,
    `${context.theme.bold(`${PRODUCT_NAME} ${VERSION}`)}  ${context.theme.dim('Rilis stabil')}`,
  );
  writeLine(context, `${context.theme.dim('Workspace')} ${sanitizeTerminal(workspace)}`);

  if (summary.error !== null) {
    writeLine(
      context,
      `${context.theme.dim('Provider ')} ${context.theme.paint('error', 'config.json tidak valid')}`,
    );
  } else if (summary.count === 0) {
    writeLine(context, `${context.theme.dim('Provider ')} belum dikonfigurasi`);
  } else {
    writeLine(
      context,
      `${context.theme.dim('Provider ')} ${summary.count} terdaftar${
        summary.defaultLabel === null ? '' : ` · default ${sanitizeTerminal(summary.defaultLabel)}`
      }`,
    );
  }

  writeLine(context, `${context.theme.dim('Lisensi  ')} ${LICENSE_ID} · ${OWNER_NOTICE}`);
  writeLine(context);

  if (!context.stdinIsTTY) {
    writeLine(
      context,
      context.theme.dim('Stdin bukan TTY: perintah dibaca per baris tanpa prompt.'),
    );
  }

  writeLine(context, context.theme.dim('/help untuk perintah lokal · /exit untuk keluar'));
}

function printLocalHelp(context: CliContext): void {
  writeLine(context, context.theme.bold('Perintah lokal'));
  for (const [name, description] of LOCAL_COMMANDS) {
    writeLine(context, `  ${name.padEnd(12)} ${description}`);
  }
  writeLine(context);
  writeLine(
    context,
    context.theme.dim(
      'Kelola provider lewat CLI: velanawa provider add|list|inspect|test|models, velanawa model use.',
    ),
  );
  writeLine(
    context,
    context.theme.dim(
      'Kelola MCP lewat CLI: velanawa mcp add|list|inspect|test|enable|disable|remove. Server tidak pernah dihubungkan diam-diam.',
    ),
  );
  writeLine(
    context,
    context.theme.dim(
      'Kelola fallback lewat CLI: velanawa model fallback add|remove|list|clear <provider>/<model>.',
    ),
  );
}

function freeInstructionNotice(summary: ProviderSummary): string {
  if (summary.error !== null) {
    return `config.json tidak valid: ${sanitizeTerminal(summary.error)}. Perbaiki atau hapus file tersebut sebelum melanjutkan.`;
  }

  if (summary.count === 0) {
    return 'Belum ada provider yang dikonfigurasi. Tambahkan dengan "velanawa provider add", lalu pilih model dengan "velanawa model use <provider>/<model>".';
  }

  if (summary.defaultLabel === null) {
    return 'Belum ada model default. Pilih dengan "velanawa model use <provider>/<model>".';
  }

  return 'Model default sudah dikonfigurasi.';
}

function skillPromptEntry(skill: Skill): SkillPromptEntry {
  return {
    name: skill.name,
    description: skill.description,
    ...(skill.version === undefined ? {} : { version: skill.version }),
    allowedTools: skill.allowedTools,
    source: skill.source,
    trust: skill.trust,
    body: skill.body,
    bodyTruncated: skill.bodyTruncated,
  };
}

function skillTrustLabel(skill: Pick<Skill, 'source' | 'trust'>): string {
  return `${skill.source} · ${skill.trust === 'untrusted' ? 'tidak tepercaya' : 'tepercaya'}`;
}

/** Memindai ulang skill dari disk; skill terpilih yang hilang dilaporkan. */
async function refreshSkills(context: CliContext, state: InteractiveState): Promise<void> {
  state.skillDiscovery = await discoverSkills({
    workspaceRoot: state.workspace,
    configDir: context.paths.configDir,
  });

  const available = new Set(state.skillDiscovery.skills.map((skill) => skill.name));
  const missing = state.selectedSkills.filter((name) => !available.has(name));
  if (missing.length > 0) {
    state.selectedSkills = state.selectedSkills.filter((name) => available.has(name));
    writeErrorLine(
      context,
      context.theme.paint(
        'warning',
        `Skill terpilih tidak lagi valid dan dilepas: ${sanitizeTerminal(missing.join(', '))}`,
      ),
    );
  }
}

function printSkillList(context: CliContext, state: InteractiveState): void {
  const discovery = state.skillDiscovery;
  writeLine(context, context.theme.bold('Skills'));
  writeLine(
    context,
    context.theme.dim(
      `project: ${discovery.searchedDirectories.project} (tidak tepercaya) · user: ${sanitizeTerminal(discovery.searchedDirectories.user)} (tepercaya)`,
    ),
  );
  writeLine(context);

  if (discovery.skills.length === 0) {
    writeLine(
      context,
      'Tidak ada skill valid. Tambahkan ".velanawa/skills/<nama>/SKILL.md" (project, tidak tepercaya) atau skill di direktori config pengguna.',
    );
  }

  for (const skill of discovery.skills) {
    const selected = state.selectedSkills.includes(skill.name);
    const marker = selected ? '*' : ' ';
    const version = skill.version === undefined ? '' : `@${sanitizeTerminal(skill.version)}`;
    writeLine(
      context,
      `${marker} ${context.theme.bold(`${sanitizeTerminal(skill.name)}${version}`)} ${context.theme.dim(`[${skillTrustLabel(skill)}]`)}`,
    );
    writeLine(context, `    ${sanitizeTerminal(skill.description)}`);
    writeLine(
      context,
      context.theme.dim(
        `    allowed-tools: ${skill.allowedTools.length === 0 ? '(kosong)' : sanitizeTerminal(skill.allowedTools.join(', '))} · referensi: ${String(skill.references.length)}`,
      ),
    );
  }

  for (const invalid of discovery.invalid) {
    writeErrorLine(
      context,
      context.theme.paint(
        'warning',
        `Skill tidak valid (${invalid.source}) ${sanitizeTerminal(invalid.path)}: ${sanitizeTerminal(invalid.reason)}`,
      ),
    );
  }

  writeLine(context);
  writeLine(
    context,
    context.theme.dim(
      'Skill hanya instruksi tambahan berlabel; tidak pernah dijalankan otomatis dan tidak mengubah policy inti, approval, atau batas workspace.',
    ),
  );
}

async function handleSkillCommand(
  context: CliContext,
  line: string,
  state: InteractiveState,
): Promise<void> {
  const tokens = line.trim().split(/\s+/);
  const subcommand = (tokens[1] ?? 'list').toLowerCase();

  await refreshSkills(context, state);

  if (subcommand === 'list') {
    printSkillList(context, state);
    return;
  }

  if (subcommand === 'clear') {
    state.selectedSkills = [];
    writeLine(context, context.theme.dim('Semua skill terpilih dilepas.'));
    return;
  }

  const name = tokens[2];
  if (subcommand === 'use') {
    if (name === undefined) {
      writeErrorLine(context, 'Pemakaian: /skill use <nama>');
      return;
    }

    const skill = state.skillDiscovery.skills.find((entry) => entry.name === name);
    if (skill === undefined) {
      writeErrorLine(context, `Skill tidak ditemukan: ${sanitizeTerminal(name)} (lihat /skill)`);
      return;
    }

    if (!state.selectedSkills.includes(skill.name)) {
      state.selectedSkills.push(skill.name);
    }

    writeLine(
      context,
      `Skill dipilih: ${sanitizeTerminal(skill.name)} [${skillTrustLabel(skill)}] · allowed-tools: ${skill.allowedTools.length === 0 ? '(kosong)' : sanitizeTerminal(skill.allowedTools.join(', '))}`,
    );
    writeLine(
      context,
      context.theme.dim(
        'Instruksi skill ditambahkan berlabel ke konteks; policy inti, approval, dan batas workspace tidak berubah.',
      ),
    );
    return;
  }

  if (subcommand === 'show') {
    if (name === undefined) {
      writeErrorLine(context, 'Pemakaian: /skill show <nama>');
      return;
    }
    runSkillShowWithDiscovery(context, name, state.skillDiscovery);
    return;
  }

  writeErrorLine(
    context,
    `Perintah skill tidak dikenal: ${sanitizeTerminal(subcommand)} (gunakan /skill, /skill use <nama>, /skill show <nama>, /skill clear)`,
  );
}

function runSkillShowWithDiscovery(
  context: CliContext,
  name: string,
  discovery: SkillDiscovery,
): void {
  const skill = discovery.skills.find((entry) => entry.name === name);
  if (skill === undefined) {
    writeErrorLine(context, `Skill tidak ditemukan: ${sanitizeTerminal(name)} (lihat /skill)`);
    return;
  }

  writeLine(context, context.theme.bold(`Skill: ${sanitizeTerminal(skill.name)}`));
  writeLine(context, `  ${context.theme.dim('versi      ')} ${skill.version ?? '-'}`);
  writeLine(
    context,
    `  ${context.theme.dim('sumber     ')} ${skill.source} · ${sanitizeTerminal(skill.path)}`,
  );
  writeLine(context, `  ${context.theme.dim('trust      ')} ${skillTrustLabel(skill)}`);
  writeLine(
    context,
    `  ${context.theme.dim('deskripsi  ')} ${sanitizeTerminal(skill.description)}`,
  );
  writeLine(
    context,
    `  ${context.theme.dim('allowed    ')} ${skill.allowedTools.length === 0 ? '(kosong)' : sanitizeTerminal(skill.allowedTools.join(', '))} ${context.theme.dim('(metadata; bukan pemberian izin)')}`,
  );
  writeLine(
    context,
    `  ${context.theme.dim('referensi  ')} ${skill.references.length === 0 ? '-' : skill.references.map((reference) => `${sanitizeTerminal(reference.name)} (${String(reference.bytes)} byte)`).join(', ')}`,
  );
  writeLine(context);
  writeLine(
    context,
    context.theme.dim('Instruksi (ditambahkan berlabel ke konteks hanya bila dipilih):'),
  );
  for (const bodyLine of sanitizeTerminal(skill.body).split('\n')) {
    writeLine(context, `  ${bodyLine}`);
  }
  if (skill.bodyTruncated) {
    writeLine(context, context.theme.dim('  [... isi dipotong pada batas ukuran]'));
  }
}

function printMcpNotice(context: CliContext, notice: McpNotice): void {
  writeErrorLine(
    context,
    context.theme.paint(
      notice.level === 'warning' ? 'warning' : 'primary',
      `[MCP] ${sanitizeTerminal(notice.message)}`,
    ),
  );
}

/**
 * `/connect`: hubungkan endpoint dari preset atau endpoint kustom.
 *
 * Secret tidak pernah ditulis ke konfigurasi. Bila variabel environment belum
 * berisi nilai, pengguna dapat menempelkannya sekali di sini; nilai itu hanya
 * hidup di memory proses ini.
 */
async function handleConnectCommand(
  context: CliContext,
  line: string,
  summary: ProviderSummary,
  state: InteractiveState,
): Promise<void> {
  const tokens = line.trim().split(/\s+/);
  const target = tokens[1];

  if (target === undefined) {
    printPresetList(context);
    return;
  }

  if (target.toLowerCase() === 'custom') {
    const id = tokens[2];
    const protocol = tokens[3];
    const baseUrl = tokens[4];
    if (id === undefined || protocol === undefined || baseUrl === undefined) {
      writeErrorLine(
        context,
        'Pemakaian: /connect custom <id> <openai-chat|anthropic-messages> <base-url> [NAMA_VARIABEL]',
      );
      return;
    }

    if (!(PROTOCOLS as readonly string[]).includes(protocol)) {
      writeErrorLine(
        context,
        `Protokol tidak dikenal: ${sanitizeTerminal(protocol)} (pakai ${PROTOCOLS.join(' atau ')})`,
      );
      return;
    }

    const insecure = /^http:\/\/(localhost|127\.|\[::1\])/i.test(baseUrl);
    await finishConnect(
      context,
      summary,
      state,
      {
        id,
        name: id,
        protocol: protocol as Protocol,
        baseUrl,
        env: tokens[5] ?? '',
        ...(insecure ? { allowInsecureHttp: true } : {}),
      },
      tokens[5],
    );
    return;
  }

  const preset = findPreset(target);
  if (preset === undefined) {
    writeErrorLine(context, `Endpoint tidak dikenal: ${sanitizeTerminal(target)}`);
    printPresetList(context);
    return;
  }

  await finishConnect(context, summary, state, preset, tokens[2]);
}

async function finishConnect(
  context: CliContext,
  summary: ProviderSummary,
  state: InteractiveState,
  preset: Preset,
  envOverride: string | undefined,
): Promise<void> {
  let result;
  try {
    result = await connectPreset(context, preset, {
      ...(envOverride === undefined ? {} : { envName: envOverride }),
    });
  } catch (error) {
    writeErrorLine(
      context,
      `${context.theme.paint('error', 'Koneksi gagal')}: ${sanitizeTerminal(toError(error).message)}`,
    );
    return;
  }

  writeLine(
    context,
    `${context.theme.paint('success', 'Terhubung')}: ${sanitizeTerminal(result.provider.name)} (${sanitizeTerminal(result.provider.baseUrl)})`,
  );
  writeLine(
    context,
    result.discoveryFailed
      ? context.theme.dim(
          '  daftar model tidak tersedia; pilih manual dengan /connect atau "velanawa model use".',
        )
      : `  model ditemukan: ${String(result.models.length)}`,
  );
  if (result.defaultModel !== null) {
    writeLine(
      context,
      `  model default: ${sanitizeTerminal(result.defaultModel.providerId)}/${sanitizeTerminal(result.defaultModel.modelId)}`,
    );
  }

  if (result.envName === '') {
    writeLine(context, context.theme.dim('  autentikasi: tidak ada (endpoint lokal)'));
  } else if (!result.secretReady) {
    writeLine(context, context.theme.paint('warning', `  ${result.envName} belum diset.`));
    writeLine(context, context.theme.dim('Tempel API key lalu Enter (hanya di memory sesi ini):'));
    const pasted = (await state.readLine())?.trim() ?? '';
    if (pasted.length > 0) {
      try {
        (context.env as Record<string, string | undefined>)[result.envName] = pasted;
        writeLine(
          context,
          context.theme.dim('  key diterima untuk sesi ini (tidak ditulis ke disk).'),
        );
      } catch {
        writeErrorLine(
          context,
          context.theme.paint(
            'warning',
            `Environment read-only; set ${result.envName} lalu mulai ulang.`,
          ),
        );
      }
    } else {
      writeLine(
        context,
        context.theme.dim(`Lewati. Set ${result.envName} lalu jalankan ulang velanawa.`),
      );
    }
  } else {
    writeLine(context, context.theme.dim(`  autentikasi: ${result.envName} (siap)`));
  }

  await promptModelName(context, state, result);

  await refreshProviderSummary(context, summary);
  try {
    state.activeModel = await resolveActiveModel(context);
  } catch {
    // Default model belum tentu ada (discovery bisa gagal); /model tetap aman.
  }
  state.fallback = [];
}

/**
 * Minta nama model setelah endpoint terhubung.
 *
 * Hanya dipanggil bila belum ada model default — yaitu saat discovery gagal
 * atau endpoint tidak mengembalikan daftar model. Bila discovery berhasil,
 * bertanya justru mengganggu dan menelan baris input berikutnya.
 */
async function promptModelName(
  context: CliContext,
  state: InteractiveState,
  result: ConnectResult,
): Promise<void> {
  if (result.defaultModel !== null) {
    return;
  }

  writeLine(context, context.theme.bold('Nama model'));
  if (result.models.length > 0) {
    writeLine(
      context,
      context.theme.dim(`  tersedia: ${result.models.map((model) => model.id).join(', ')}`),
    );
  } else {
    writeLine(context, context.theme.dim('  endpoint tidak mengembalikan daftar model'));
  }
  writeLine(context, context.theme.dim('Ketik nama model lalu Enter (kosongkan untuk lewati):'));

  const name = (await state.readLine())?.trim() ?? '';
  if (name.length === 0) {
    writeLine(
      context,
      context.theme.dim('Dilewati. Atur nanti: velanawa model use <provider>/<model>'),
    );
    return;
  }

  try {
    const registry = await ProviderRegistry.load(
      new ConfigStore({ configDir: context.paths.configDir }),
    );
    await registry.setDefaultModel(result.provider.id, name);
    state.activeModel = await resolveActiveModel(context);
    writeLine(
      context,
      `${context.theme.paint('success', 'Model default')}: ${sanitizeTerminal(result.provider.id)}/${sanitizeTerminal(name)}`,
    );
  } catch (error) {
    writeErrorLine(
      context,
      `${context.theme.paint('error', 'Model gagal disimpan')}: ${sanitizeTerminal(toError(error).message)}`,
    );
  }
}

function printPresetList(context: CliContext): void {
  writeLine(context, context.theme.bold('Endpoint tersedia'));
  for (const preset of PRESETS) {
    const secret =
      preset.env === ''
        ? 'tanpa auth'
        : `${preset.env}${(context.env[preset.env] ?? '') === '' ? ' (belum diset)' : ''}`;
    writeLine(
      context,
      `  ${preset.id.padEnd(11)} ${preset.name.padEnd(28)} ${context.theme.dim(`${preset.protocol} · ${secret}`)}`,
    );
  }
  writeLine(context);
  writeLine(context, context.theme.dim('Hubungkan: /connect <nama>'));
  writeLine(
    context,
    context.theme.dim('Endpoint lain: /connect custom <id> <protokol> <base-url> [NAMA_VARIABEL]'),
  );
}

/** Tampilkan model aktif + daftar fallback. */
function printActiveModel(context: CliContext, state: InteractiveState): void {
  const active = state.activeModel;
  if (active === undefined) {
    writeLine(context, context.theme.dim('Belum ada run; model aktif belum di-resolve.'));
    return;
  }

  writeLine(context, context.theme.bold('Model aktif'));
  writeLine(
    context,
    `  ${sanitizeTerminal(active.provider.id)}/${sanitizeTerminal(active.modelId)}`,
  );

  const fallback = state.fallback;
  if (fallback.length === 0) {
    writeLine(
      context,
      context.theme.dim(
        '  fallback: (tidak ada; tambahkan dengan "velanawa model fallback add <provider>/<model>")',
      ),
    );
    return;
  }

  writeLine(context, context.theme.bold('Fallback'));
  for (const entry of fallback) {
    writeLine(
      context,
      `  ${sanitizeTerminal(entry.providerId)}/${sanitizeTerminal(entry.modelId)}`,
    );
  }
}

/** Menampilkan atau mengubah tingkat usaha agent. */
function handleEffortCommand(context: CliContext, line: string, state: InteractiveState): void {
  const tokens = line.trim().split(/\s+/);
  const requested = tokens[1];

  if (requested === undefined) {
    writeLine(context, context.theme.bold('Effort agent'));
    for (const level of EFFORT_LEVELS) {
      const marker = level === state.effort ? context.theme.paint('success', '*') : ' ';
      writeLine(context, `  ${marker} ${level}${level === state.effort ? ' (aktif)' : ''}`);
    }
    writeLine(context, context.theme.dim('Ubah: /effort low|medium|high|max'));
    return;
  }

  const level = parseEffort(requested);
  if (level === null) {
    writeErrorLine(
      context,
      `${context.theme.paint('error', 'Effort tidak dikenal')}: ${sanitizeTerminal(requested)} (pakai ${EFFORT_LEVELS.join(', ')})`,
    );
    return;
  }

  state.effort = level;
  writeLine(
    context,
    `${context.theme.paint('success', 'Effort')}: ${level}${context.theme.dim(' (berlaku pada instruksi berikutnya)')}`,
  );
}

/** Menampilkan atau mengubah mode kerja agent. */
function handleModeCommand(context: CliContext, line: string, state: InteractiveState): void {
  const tokens = line.trim().split(/\s+/);
  const requested = tokens[1];

  if (requested === undefined) {
    writeLine(context, context.theme.bold('Mode agent'));
    for (const mode of AGENT_MODES) {
      const marker = mode === state.mode ? context.theme.paint('success', '*') : ' ';
      const note =
        mode === 'plan' ? 'hanya membaca; tool yang mengubah file ditolak' : 'boleh menulis file';
      writeLine(context, `  ${marker} ${mode.padEnd(6)} ${context.theme.dim(note)}`);
    }
    writeLine(context, context.theme.dim('Ubah: /mode build | /mode plan'));
    return;
  }

  const mode = parseAgentMode(requested);
  if (mode === null) {
    writeErrorLine(
      context,
      `${context.theme.paint('error', 'Mode tidak dikenal')}: ${sanitizeTerminal(requested)} (pakai ${AGENT_MODES.join(', ')})`,
    );
    return;
  }

  state.mode = mode;
  writeLine(
    context,
    `${context.theme.paint('success', 'Mode')}: ${mode}${
      mode === 'plan' ? context.theme.dim(' (create/edit/delete/shell/git-write ditolak)') : ''
    }`,
  );
}

/** Menampilkan atau mengubah lampiran untuk instruksi berikutnya. */
async function handleAttachCommand(
  context: CliContext,
  line: string,
  state: InteractiveState,
): Promise<void> {
  const [command = '', ...rest] = line.trim().split(/\s+/);
  const argument = rest.join(' ').trim();

  if (command === '/attach' && argument === '') {
    if (state.attachments.length === 0) {
      writeLine(context, context.theme.dim('Belum ada lampiran.'));
    } else {
      writeLine(context, context.theme.bold('Lampiran menunggu instruksi'));
      for (const item of state.attachments) {
        writeLine(
          context,
          `  ${sanitizeTerminal(item.name)} ${context.theme.dim(`(${item.mime}, ${formatBytes(item.bytes)})`)}`,
        );
      }
    }
    writeLine(
      context,
      context.theme.dim(
        'Tambah: /attach <file> · Hapus: /attach clear [nama] · Semua: /attach clear',
      ),
    );
    return;
  }

  if (command === '/detach') {
    state.attachments = [];
    writeLine(context, context.theme.dim('Lampiran dihapus.'));
    return;
  }

  if (argument === 'clear' || argument.startsWith('clear ')) {
    const target = argument.slice('clear'.length).trim();
    if (target === '') {
      state.attachments = [];
      writeLine(context, context.theme.dim('Semua lampiran dihapus.'));
      return;
    }

    const before = state.attachments.length;
    state.attachments = state.attachments.filter((item) => item.name !== target);
    writeLine(
      context,
      before === state.attachments.length
        ? context.theme.dim(`Tidak ada lampiran bernama ${sanitizeTerminal(target)}.`)
        : context.theme.dim(`Lampiran dihapus: ${sanitizeTerminal(target)}`),
    );
    return;
  }

  const result = await inspectAttachment(argument, state.workspace);
  if ('error' in result) {
    writeErrorLine(context, context.theme.paint('error', sanitizeTerminal(result.error)));
    return;
  }

  const duplicate = state.attachments.some((item) => item.path === result.attachment.path);
  if (duplicate) {
    writeLine(context, context.theme.dim(`Sudah terlampir: ${sanitizeTerminal(argument)}`));
    return;
  }

  state.attachments.push(result.attachment);
  writeLine(
    context,
    `${context.theme.paint('success', 'Lampiran')}: ${sanitizeTerminal(result.attachment.name)} ${context.theme.dim(`${result.attachment.mime}, ${formatBytes(result.attachment.bytes)}`)}`,
  );
}

/** Menggabungkan instruksi dengan lampiran yang menunggu. */
async function withAttachments(instruction: string, state: InteractiveState): Promise<string> {
  if (state.attachments.length === 0) {
    return instruction;
  }

  return `${instruction}\n\n${await renderAttachments(state.attachments)}`;
}

/** Menampilkan atau mengubah agent yang memimpin sesi. */
function handleAgentCommand(context: CliContext, line: string, state: InteractiveState): void {
  const tokens = line.trim().split(/\s+/);
  const requested = tokens[1];

  if (requested === undefined) {
    writeLine(context, context.theme.bold('Agent tersedia'));
    for (const agent of listAgents()) {
      const marker = agent.role === state.agent ? context.theme.paint('success', '*') : ' ';
      writeLine(
        context,
        `  ${marker} ${agent.label.padEnd(9)} ${context.theme.dim(agent.description)}`,
      );
    }
    writeLine(context, context.theme.dim('Ubah: /agent <nama>'));
    return;
  }

  const role = parseAgentRole(requested);
  if (role === null) {
    writeErrorLine(
      context,
      `${context.theme.paint('error', 'Agent tidak dikenal')}: ${sanitizeTerminal(requested)} (pakai ${AGENT_ROLES.join(', ')})`,
    );
    return;
  }

  state.agent = role;

  // Agent yang hanya membaca memaksa mode plan supaya tidak ada tool yang
  // bisa menulis hanya karena pergantian agent.
  if (isReadOnlyAgent(role)) {
    state.mode = 'plan';
  } else if (role === 'build') {
    state.mode = 'build';
  }

  const agent = describeAgent(role);
  writeLine(
    context,
    `${context.theme.paint('success', 'Agent')}: ${agent.label}${context.theme.dim(` · ${agent.description}`)}`,
  );
  if (state.mode === 'plan') {
    writeLine(context, context.theme.paint('warning', 'Mode plan aktif: file tidak akan diubah.'));
  }
  if (agent.profile !== null) {
    writeLine(context, context.theme.dim(`Delegasi memakai profil subagent "${agent.profile}".`));
  }
}

/**
 * Menampilkan sidebar atau memindah halamannya.
 *
 * Sidebar digambar sebagai teks biasa (bukan panel terminal) supaya tetap
 * terbaca saat output dipipe dan tidak bentrok dengan kolom chat.
 */
async function handleSidebarCommand(
  context: CliContext,
  line: string,
  state: InteractiveState,
): Promise<void> {
  const requested = line.trim().split(/\s+/)[1];

  if (requested !== undefined) {
    const page = parseSidebarPage(requested);
    if (page === null) {
      writeErrorLine(
        context,
        `${context.theme.paint('error', 'Halaman tidak dikenal')}: ${sanitizeTerminal(requested)} (pakai ${SIDEBAR_PAGES.join(', ')})`,
      );
      return;
    }

    state.sidebar = page;
  }

  const sessions = await loadSidebarSessions(state);
  for (const row of renderSidebar({
    page: state.sidebar,
    sessions,
    settings: {
      mode: state.mode,
      effort: state.effort,
      model:
        state.activeModel === undefined
          ? null
          : `${state.activeModel.provider.id}/${state.activeModel.modelId}`,
      workspace: state.workspace,
    },
    activeAgent: state.agent,
    width: Math.min(context.columns, 34),
    tasks: state.tasks.list().map((task) => ({ agent: task.agent, objective: task.objective })),
  })) {
    writeLine(context, row);
  }

  writeLine(context, context.theme.dim('Halaman: /sidebar sessions | /sidebar agents'));
}

/** Daftar sesi untuk sidebar; kegagalan baca dikembalikan sebagai daftar kosong. */
async function loadSidebarSessions(state: InteractiveState): Promise<readonly SidebarSession[]> {
  try {
    const entries = await state.store.list();
    return entries.slice(0, 12).map((entry) => ({
      id: entry.id,
      createdAt: entry.createdAt,
      eventCount: entry.eventCount,
      active: entry.id === state.session.id,
    }));
  } catch {
    return [];
  }
}

/** Daftar sesi tersimpan; mudah dilanjutkan dengan `velanawa --resume <id>`. */
async function printSessions(context: CliContext, state: InteractiveState): Promise<void> {
  let entries;
  try {
    entries = await state.store.list();
  } catch (error) {
    writeErrorLine(
      context,
      `${context.theme.paint('error', 'Daftar sesi gagal dibaca')}: ${sanitizeTerminal(toError(error).message)}`,
    );
    return;
  }

  if (entries.length === 0) {
    writeLine(context, context.theme.dim('Belum ada sesi tersimpan.'));
    return;
  }

  writeLine(context, context.theme.bold(`Sesi tersimpan (${String(entries.length)})`));
  for (const entry of entries.slice(0, 15)) {
    const active = entry.id === state.session.id ? context.theme.paint('success', '*') : ' ';
    writeLine(
      context,
      `  ${active} ${sanitizeTerminal(entry.id)}  ${context.theme.dim(`${String(entry.eventCount)} event · ${entry.createdAt}`)}`,
    );
  }
  if (entries.length > 15) {
    writeLine(context, context.theme.dim(`  … ${String(entries.length - 15)} sesi lain`));
  }
  writeLine(context, context.theme.dim('Lanjutkan: velanawa --resume <id>'));
}

function printMcpConnections(
  context: CliContext,
  connections: readonly McpConnectionSummary[],
): void {
  if (connections.length === 0) {
    writeLine(
      context,
      context.theme.dim(
        'Tidak ada server MCP terhubung. Aktifkan eksplisit dengan "velanawa mcp enable <id>" lalu mulai sesi baru.',
      ),
    );
    return;
  }

  writeLine(context, context.theme.bold('Server MCP terhubung'));
  for (const connection of connections) {
    writeLine(
      context,
      `  ${sanitizeTerminal(connection.id)} (${sanitizeTerminal(connection.name)}) · ${connection.transport} · permission ${connection.permission} · server ${sanitizeTerminal(connection.serverInfo.name)} ${sanitizeTerminal(connection.serverInfo.version)}`,
    );
    writeLine(context, `    ${context.theme.dim('sumber')} ${sanitizeTerminal(connection.source)}`);
    const toolNames = connection.tools
      .map(
        (tool) => `${sanitizeTerminal(tool.name)} (remote: ${sanitizeTerminal(tool.remoteName)})`,
      )
      .join(', ');
    writeLine(
      context,
      `    ${context.theme.dim('tools ')} ${connection.tools.length === 0 ? '(tidak ada tool valid)' : toolNames}`,
    );
  }
  writeLine(
    context,
    context.theme.dim(
      'Setiap panggilan tool MCP wajib melewati policy dan approval pengguna (permission external → ask).',
    ),
  );
}

function completeFooter(context: CliContext, event: { stopReason: string }): void {
  if (event.stopReason === 'completed') {
    writeLine(context, context.theme.dim('selesai'));
    return;
  }

  writeLine(context, context.theme.paint('warning', `berhenti: ${event.stopReason}`));
}

/**
 * Mengirim instruksi bebas ke model melalui agent runtime.
 *
 * Tool filesystem dan shell terdaftar. Semua eksekusi melewati policy:
 * read/create/edit otomatis; delete dan shell memerlukan approval interaktif
 * (prompt ya/tidak). Tanpa TTY, approval ditolak dengan aman (fail closed).
 */
async function runInstruction(
  context: CliContext,
  line: string,
  state: InteractiveState,
): Promise<void> {
  let active: ActiveModel;
  try {
    active = await resolveActiveModel(context);
  } catch (error) {
    writeLine(
      context,
      context.theme.paint(
        'warning',
        `Agent belum bisa dijalankan: ${sanitizeTerminal(toError(error).message)}`,
      ),
    );
    return;
  }

  state.activeModel = active;

  const controller = new AbortController();
  state.controller = controller;
  let printed = false;
  let stopReason = 'unknown';
  let iterations = 0;
  let usage: UsageSummary | undefined;
  const approve = buildApprovalPrompt(context, { readLine: state.readLine });
  state.session.setActiveModel(active.provider.id, active.modelId);

  // Animasi hanya hidup sampai token pertama; setelah itu output model yang
  // menjadi indikator. Non-TTY tidak menulis apa pun.
  const working = new WorkingIndicator({
    write: (text) => {
      context.stderr.write(text);
    },
    enabled: context.stdinIsTTY && context.stdoutIsTTY,
  });

  // Output command mengalir ke stdout apa adanya (diprefiks `│ `), tetapi
  // hanya pada TTY: pipa tetap menerima hasil tool yang rapi, bukan output
  // mentah command.
  state.stream = new StreamMirror({
    write: (text) => {
      writeRaw(context, text);
    },
    enabled: context.stdinIsTTY && context.stdoutIsTTY,
    beforeWrite: () => {
      working.stop();
    },
  });

  const selectedSkillEntries = state.selectedSkills
    .map((name) => state.skillDiscovery.skills.find((skill) => skill.name === name))
    .filter((skill): skill is Skill => skill !== undefined)
    .map(skillPromptEntry);

  // Tool MCP selalu permission `external`. Tanpa override ini default policy
  // menolak; dengan override `ask`, setiap panggilan wajib disetujui pengguna.
  const hasMcpTools = state.mcp?.hasTools === true;
  // Mode plan menolak semua tool yang mengubah workspace, bukan sekadar `ask`.
  const policyOverrides = {
    ...(hasMcpTools ? { external: 'ask' as const } : {}),
    ...(state.mode === 'plan' ? PLAN_MODE_POLICY : {}),
  };
  const policy =
    Object.keys(policyOverrides).length > 0 ? new PolicyEngine(policyOverrides) : undefined;

  writeLine(
    context,
    context.theme.dim(
      `${active.provider.id}/${active.modelId} · ${state.mode} · effort ${state.effort}`,
    ),
  );
  if (state.mode === 'plan') {
    writeLine(
      context,
      context.theme.paint('warning', 'Mode plan: file tidak akan diubah; hanya baca dan analisis.'),
    );
  }
  if (selectedSkillEntries.length > 0) {
    writeLine(
      context,
      context.theme.dim(
        `skill aktif: ${selectedSkillEntries
          .map(
            (skill) =>
              `${sanitizeTerminal(skill.name)} [${skill.source} · ${skill.trust === 'untrusted' ? 'tidak tepercaya' : 'tepercaya'}]`,
          )
          .join(', ')}`,
      ),
    );
  }
  if (hasMcpTools) {
    writeLine(
      context,
      context.theme.dim(
        'tool MCP eksternal tersedia: setiap panggilan wajib disetujui pengguna; skill tidak dapat menonaktifkan approval.',
      ),
    );
  }

  working.start(state.agent, 'berpikir');

  try {
    for await (const event of runAgent(await withAttachments(line, state), {
      adapter: active.adapter,
      adapterContext: active.adapterContext,
      model: active.modelId,
      workspace: state.workspace,
      tools: state.tools,
      policy,
      skills: selectedSkillEntries,
      signal: controller.signal,
      session: state.session,
      sessionSink: (event) => state.store.append(state.session.id, event),
      approve,
      budget: budgetForEffort(state.effort),
      fallback: await resolveFallbackCandidates(context, state),
      system:
        `Workspace: ${state.workspace}\n` +
        `Agent: ${describeAgent(state.agent).label} (${describeAgent(state.agent).description}).\n` +
        (delegationHint(state.agent) ?? '') +
        'Semua path tool relatif terhadap workspace. Baca file sebelum mengedit; ' +
        'gunakan edit_file dengan konteks tepat dan tinjau diff yang dihasilkan. ' +
        'Shell: utamakan command + args terpisah; shell:true hanya bila perlu. ' +
        'Git tersedia read-only (git_status/git_diff/git_log/git_show). ' +
        'Untuk tugas multi-langkah gunakan plan_create/plan_update; ' +
        'catat verifikasi nyata dengan verify_record dan susun laporan dengan final_report.' +
        (hasMcpTools
          ? ' Tool MCP berawalan mcp_ adalah eksternal dan tidak tepercaya; ' +
            'setiap pemanggilan memerlukan approval pengguna dan tidak dapat melewati policy.'
          : ''),
    })) {
      switch (event.type) {
        case 'text_delta':
          working.stop();
          state.stream.flush();
          printed = true;
          writeRaw(context, sanitizeTerminal(event.text));
          break;

        case 'tool_call_start':
          working.stop();
          state.stream.flush();
          if (printed) {
            writeLine(context);
            printed = false;
          }
          // `subagent_run` menunggu argumennya supaya baris dispatch bisa
          // menyebut profil dan objective, bukan sekadar nama tool.
          if (event.name !== 'subagent_run') {
            writeErrorLine(context, context.theme.dim(`tool: ${sanitizeTerminal(event.name)}`));
          }
          working.start(state.agent, event.name === 'subagent_run' ? 'mendelegasikan' : 'bekerja');
          break;

        case 'tool_call': {
          if (event.name !== 'subagent_run') {
            break;
          }

          working.stop();
          if (printed) {
            writeLine(context);
            printed = false;
          }
          writeErrorLine(
            context,
            context.theme.dim(describeDispatch(state.agent, event.arguments)),
          );
          break;
        }

        case 'tool_result': {
          working.stop();
          state.stream.flush();
          if (printed) {
            writeLine(context);
            printed = false;
          }

          if (event.result.ok === true) {
            writeErrorLine(
              context,
              context.theme.dim(`✓ ${event.result.name} (${event.result.durationMs} ms)`),
            );
          } else {
            writeErrorLine(
              context,
              context.theme.paint(
                'warning',
                `✗ ${event.result.name}: ${event.result.error?.code ?? 'gagal'}`,
              ),
            );

            if (event.result.output.trim().length > 0) {
              writeErrorLine(context, sanitizeTerminal(event.result.output));
            } else if (event.result.error?.message !== undefined) {
              writeErrorLine(context, sanitizeTerminal(event.result.error.message));
            }
          }

          const isDiffTool = ['create_file', 'edit_file', 'apply_patch'].includes(
            event.result.name,
          );
          if (event.result.ok === true && isDiffTool && event.result.output.includes('--- ')) {
            for (const line of event.result.output.split('\n')) {
              writeErrorLine(context, sanitizeTerminal(line));
            }
          }

          if (
            event.result.ok === true &&
            (event.result.name === 'run_shell' || event.result.name === 'final_report')
          ) {
            for (const line of event.result.output.split('\n')) {
              writeErrorLine(context, sanitizeTerminal(line));
            }
          }

          break;
        }

        case 'notice':
          if (printed) {
            writeLine(context);
            printed = false;
          }
          writeErrorLine(context, context.theme.dim(`${event.level}: ${event.message}`));
          break;

        case 'completed':
          stopReason = event.stopReason;
          iterations = event.iterations;
          usage = {
            ...(event.inputTokens === undefined ? {} : { inputTokens: event.inputTokens }),
            ...(event.outputTokens === undefined ? {} : { outputTokens: event.outputTokens }),
          };
          if (event.error !== undefined) {
            writeErrorLine(
              context,
              context.theme.paint(
                'error',
                `${event.error.category}: ${sanitizeTerminal(event.error.message)}`,
              ),
            );
          }
          break;

        default:
          break;
      }
    }
  } catch (error) {
    working.stop();
    if (printed) {
      writeLine(context);
    }
    writeErrorLine(
      context,
      `${context.theme.paint('error', 'Error')}: ${sanitizeTerminal(toError(error).message)}`,
    );
    return;
  } finally {
    working.stop();
    state.controller = undefined;
  }

  if (printed) {
    writeLine(context);
  }

  // Lampiran terpakai sekali: instruksi berikutnya memulai dari daftar kosong.
  state.attachments = [];

  completeFooter(context, { stopReason });
  if (stopReason === 'completed') {
    writeLine(context, context.theme.dim(`${iterations} turn`));
  }

  // Tampilan penggunaan hanya bila provider benar-benar mengirim usage.
  printUsage(context, usage);

  // Persistence session: kegagalan disk tidak boleh menjatuhkan sesi interaktif,
  // tetapi harus dilaporkan jujur (bukan diam-diam hilang).
  try {
    await state.store.saveMeta(state.session);
  } catch (error) {
    writeErrorLine(
      context,
      context.theme.paint(
        'warning',
        `Session tidak tersimpan: ${sanitizeTerminal(toError(error).message)}`,
      ),
    );
  }
}

interface FallbackCandidate {
  readonly provider: ProviderConfig;
  readonly modelId: string;
  readonly adapter: ProviderAdapter;
  readonly adapterContext: AdapterContext;
}

/**
 * Resolusi kandidat fallback untuk satu run: baca `config.json`, ambil
 * `routing.fallback`, lalu bangun adapter per kandidat.
 *
 * Cooldown `rate_limited` disimpan in-memory per proses CLI; tidak ada secret
 * yang ikut tersimpan.
 */
async function resolveFallbackCandidates(
  context: CliContext,
  state: InteractiveState,
): Promise<readonly FallbackCandidate[]> {
  const registry = await ProviderRegistry.load(
    new ConfigStore({ configDir: context.paths.configDir }),
  );

  const cooldown = state.fallbackCooldown;

  return registry
    .fallback()
    .filter((entry) => !cooldown.isCoolingDown(entry.providerId))
    .map((entry) => {
      const provider = registry.get(entry.providerId);
      return {
        provider,
        modelId: entry.modelId,
        adapter: adapterFor(provider),
        adapterContext: prepareContext(provider, context.env),
      };
    });
}

async function handleLine(
  context: CliContext,
  rawLine: string,
  summary: ProviderSummary,
  state: InteractiveState,
): Promise<LineOutcome> {
  const line = rawLine.trim();
  if (line.length === 0) {
    return 'continue';
  }

  const lower = line.toLowerCase();
  if (lower === '/skill' || lower.startsWith('/skill ')) {
    await handleSkillCommand(context, line, state);
    return 'continue';
  }

  if (lower === '/mcp' || lower === '/mcp status') {
    printMcpConnections(context, state.mcp?.connections ?? []);
    return 'continue';
  }

  if (lower === '/model') {
    printActiveModel(context, state);
    return 'continue';
  }

  if (lower === '/effort' || lower.startsWith('/effort ')) {
    handleEffortCommand(context, line, state);
    return 'continue';
  }

  if (lower === '/mode' || lower.startsWith('/mode ')) {
    handleModeCommand(context, line, state);
    return 'continue';
  }

  if (lower === '/agent' || lower.startsWith('/agent ')) {
    handleAgentCommand(context, line, state);
    return 'continue';
  }

  if (lower === '/sidebar' || lower.startsWith('/sidebar ')) {
    await handleSidebarCommand(context, line, state);
    return 'continue';
  }

  if (lower === '/attach' || lower.startsWith('/attach ')) {
    await handleAttachCommand(context, line, state);
    return 'continue';
  }

  if (lower === '/detach') {
    state.attachments = [];
    writeLine(context, context.theme.dim('Lampiran dihapus.'));
    return 'continue';
  }

  if (lower === '/sessions') {
    await printSessions(context, state);
    return 'continue';
  }

  if (lower === '/connect' || lower.startsWith('/connect ')) {
    await handleConnectCommand(context, line, summary, state);
    return 'continue';
  }

  switch (lower) {
    case '/help':
    case 'help':
    case '?':
      printLocalHelp(context);
      return 'continue';

    case '/about':
      runAbout(context);
      return 'continue';

    case '/version':
      runVersion(context);
      return 'continue';

    case '/config':
      runConfig(context);
      return 'continue';

    case '/doctor':
      runDoctor(context);
      return 'continue';

    case '/clear':
      writeRaw(context, context.color ? '\u001b[2J\u001b[3J\u001b[H' : '\n');
      return 'continue';

    case '/exit':
    case '/quit':
    case 'exit':
    case 'quit':
      writeLine(context, context.theme.dim('Sampai jumpa.'));
      return 'exit';

    default:
      break;
  }

  if (line.startsWith('/')) {
    writeErrorLine(
      context,
      `${context.theme.paint('error', 'Perintah tidak dikenal')}: ${sanitizeTerminal(line)} (lihat /help)`,
    );
    return 'continue';
  }

  if (summary.error !== null || summary.defaultLabel === null) {
    writeLine(context, context.theme.paint('warning', freeInstructionNotice(summary)));
    return 'continue';
  }

  await runInstruction(context, line, state);
  return 'continue';
}

/**
 * Prompt interaktif Velanawa.
 *
 * Status provider dibaca dari config nyata. Instruksi bebas dikirim melalui
 * agent runtime dengan tool filesystem, shell, git, planner, serta tool MCP
 * dari server yang di-enable eksplisit. Skill yang dipilih (`--skill` atau
 * `/skill use`) ditambahkan berlabel ke konteks tanpa mengubah policy.
 * Ctrl+C saat streaming membatalkan run; semua koneksi MCP diputus saat keluar.
 */
export async function runInteractive(
  context: CliContext,
  workspaceArgument?: string,
  options: {
    readonly resume?: string | undefined;
    readonly selectSkills?: readonly string[] | undefined;
  } = {},
): Promise<number> {
  const workspace = resolveWorkspace(context.cwd, workspaceArgument);
  const summary = await loadProviderSummary(context);

  printStartup(context, workspace, summary);

  const store = new SessionStore({ dataDir: context.paths.dataDir });
  let session = new SessionLog({ workspace });

  if (options.resume !== undefined) {
    const record = await store.get(options.resume);
    if (record === null) {
      writeErrorLine(context, `Session tidak ditemukan: ${sanitizeTerminal(options.resume)}`);
      return 1;
    }

    session = SessionLog.restore(record);
    writeLine(context, context.theme.dim(`Session dilanjutkan: ${sanitizeTerminal(session.id)}`));
    if ((record.corrupted ?? 0) > 0) {
      writeLine(
        context,
        context.theme.paint('warning', `${record.corrupted} baris rusak dilewati saat memuat`),
      );
    }
  }

  const skillDiscovery = await discoverSkills({
    workspaceRoot: workspace,
    configDir: context.paths.configDir,
  });

  const state: InteractiveState = {
    workspace,
    session,
    store,
    controller: undefined,
    tools: undefined,
    readLine: () => Promise.resolve(null),
    skillDiscovery,
    selectedSkills: [],
    mcp: undefined,
    fallback: [],
    activeModel: undefined,
    fallbackCooldown: new RateLimitCooldown(),
    effort: DEFAULT_EFFORT,
    mode: DEFAULT_AGENT_MODE,
    sidebar: 'sessions',
    agent: 'build',
    attachments: [],
    tasks: new TaskBoard(),
    // Placeholder sampai turn pertama membuat mirror sesuai TTY.
    stream: new StreamMirror({ write: () => undefined, enabled: false }),
  };

  if (options.selectSkills !== undefined && options.selectSkills.length > 0) {
    const missing: string[] = [];
    for (const requested of options.selectSkills) {
      const skill = skillDiscovery.skills.find((entry) => entry.name === requested);
      if (skill === undefined) {
        missing.push(requested);
        continue;
      }

      if (!state.selectedSkills.includes(skill.name)) {
        state.selectedSkills.push(skill.name);
      }
    }

    if (missing.length > 0) {
      writeErrorLine(
        context,
        `${context.theme.paint('error', 'Skill tidak ditemukan atau tidak valid')}: ${sanitizeTerminal(missing.join(', '))} (lihat "velanawa skill list")`,
      );
      return 1;
    }

    writeLine(
      context,
      context.theme.dim(
        `Skill terpilih: ${state.selectedSkills
          .map(
            (name) =>
              `${name} [${skillTrustLabel(skillDiscovery.skills.find((entry) => entry.name === name) ?? { source: 'project', trust: 'untrusted' })}]`,
          )
          .join(', ')}`,
      ),
    );
  }

  try {
    const registry = new ToolRegistry();
    await registerFilesystemTools(registry, { workspaceRoot: workspace });
    await registerShellTools(registry, {
      workspaceRoot: workspace,
      // Paritas terminal: output command muncul saat berjalan, bukan hanya
      // saat tool selesai. Non-TTY tidak menulis apa pun.
      onStream: (chunk) => {
        state.stream.push(chunk.text);
      },
    });
    await registerGitTools(registry, { workspaceRoot: workspace });
    registerPlannerTools(registry);
    registerBrowserTools(registry);

    // Integrasi editor hanya didaftarkan saat sesi benar-benar berada di
    // terminal VS Code; di terminal lain tool tidak muncul sama sekali.
    if (detectVsCode(context.env)) {
      registerEditorTools(registry, { workspaceRoot: workspace, env: context.env });
    }

    state.tools = registry;

    // Subagent didaftarkan setelah tool inti; tool subagent sendiri tidak
    // direkursif (lihat createSubagentTool) dan hanya menerima tool yang lolos
    // allowlist profil (restrictToolsForProfile).
    const subagentProvider = summary.provider;
    if (subagentProvider !== undefined) {
      const subagentHost: SubagentHost = {
        adapter: adapterFor(subagentProvider),
        adapterContext: prepareContext(subagentProvider, context.env),
        model: subagentProvider.models[0]?.id ?? '',
        tools: registry,
        board: state.tasks,
      };
      registry.register(createSubagentTool(subagentHost));
    }
  } catch (error) {
    writeErrorLine(
      context,
      `${context.theme.paint(
        'warning',
        'Tool tidak tersedia',
      )}: ${sanitizeTerminal(toError(error).message)}`,
    );
  }

  if (state.tools !== undefined) {
    const registry = state.tools;
    const manager = new McpManager({ workspace, registry, env: context.env });
    state.mcp = manager;

    try {
      const configStore = new McpConfigStore({ configDir: context.paths.configDir });
      const config = await configStore.load();
      const enabledCount = config.servers.filter((server) => server.enabled).length;
      if (enabledCount > 0) {
        writeLine(
          context,
          context.theme.dim(
            `MCP: ${String(enabledCount)} server enabled dihubungkan secara eksplisit (stdio, protokol 2025-06-18)...`,
          ),
        );
      }

      // Server baru default disabled; hanya yang di-enable eksplisit yang
      // dihubungkan. Kegagalan satu server dilaporkan dan tidak menjatuhkan sesi.
      await manager.connectEnabled(config.servers, (notice) => {
        printMcpNotice(context, notice);
      });
    } catch (error) {
      writeErrorLine(
        context,
        context.theme.paint(
          'warning',
          `Konfigurasi MCP tidak dapat dimuat: ${sanitizeTerminal(toError(error).message)}. Sesi berlanjut tanpa MCP.`,
        ),
      );
    }

    if (manager.connections.length > 0) {
      printMcpConnections(context, manager.connections);
      writeLine(context);
    }
  }

  let exitCode = 0;
  const screenOn = context.stdinIsTTY && context.stdoutIsTTY;
  const closeScreen = openScreen((text) => context.stdout.write(text), { interactive: screenOn });

  // Baris status digambar ulang sebelum tiap prompt; isinya selalu keadaan
  // sesi saat ini (mode, effort, model) sehingga tidak ada state duplikat.
  const buildPrompt = (): string => {
    const active = state.activeModel;
    const status =
      active === undefined
        ? null
        : statusLine({
            mode: state.mode,
            effort: state.effort,
            model: `${active.provider.id}/${active.modelId}`,
            workspace: state.workspace,
          });

    const header =
      status === null ? '' : `${context.theme.dim(fitLine(status, context.columns))}\n`;
    return `${header}${context.theme.paint('primary', 'velanawa')}${context.theme.dim(' › ')}`;
  };

  const readline = createInterface({
    input: process.stdin,
    output: process.stdout,
    terminal: context.stdinIsTTY,
    prompt: buildPrompt(),
  });

  // Satu iterator dipakai bersama prompt utama dan approval agar baris
  // jawaban approval tidak pernah diproses ulang sebagai perintah.
  const lines = readline[Symbol.asyncIterator]();
  state.readLine = async () => {
    const next = await lines.next();
    return next.done === true ? null : next.value;
  };

  // Menu `/` hanya pada terminal interaktif; output yang dipipe harus tetap bersih.
  let menu: SlashMenu | undefined;
  let menuHeight = 0;
  if (context.stdinIsTTY && context.stdoutIsTTY) {
    menu = createSlashMenu({
      commands: LOCAL_COMMANDS,
      columns: context.columns,
      host: {
        write: (text) => {
          context.stdout.write(text);
        },
        get height() {
          return menuHeight;
        },
        setHeight: (height) => {
          menuHeight = height;
        },
      },
    });

    readline.on('line', () => {
      menu?.clear();
    });

    // Satu listener saja untuk seluruh sesi; `readline.line` selalu berisi
    // isi baris saat ini sehingga menu ikut berubah tanpa state tambahan.
    emitKeypressEvents(process.stdin, readline);
    process.stdin.on('keypress', () => {
      setImmediate(() => {
        menu?.update(readline.line);
      });
    });
  }

  readline.on('SIGINT', () => {
    if (state.controller !== undefined) {
      state.controller.abort();
      writeLine(context);
      writeLine(context, context.theme.paint('warning', 'Membatalkan...'));
      return;
    }

    exitCode = 130;
    writeLine(context);
    writeLine(context, context.theme.paint('warning', 'Dibatalkan.'));
    readline.close();
  });

  try {
    if (context.stdinIsTTY) {
      readline.setPrompt(buildPrompt());
      readline.prompt();
    }

    for (;;) {
      const rawLine = await state.readLine();
      if (rawLine === null) {
        break;
      }

      if ((await handleLine(context, rawLine, summary, state)) === 'exit') {
        readline.close();
        break;
      }

      if (context.stdinIsTTY) {
        readline.setPrompt(buildPrompt());
        readline.prompt();
      }
    }
  } finally {
    readline.close();
    closeScreen();
    if (state.mcp !== undefined) {
      await state.mcp.disconnectAll().catch(() => undefined);
    }
  }

  return exitCode;
}
