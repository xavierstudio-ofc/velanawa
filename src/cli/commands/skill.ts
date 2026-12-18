// © 2026 Velanawa · Dibuat oleh Xavier · All Rights Reserved · VLNW-XVR-20261214

import { discoverSkills, type Skill, type SkillDiscovery } from '../../skills/skills.js';
import { sanitizeTerminal } from '../../shared/terminal.js';
import type { CliContext } from '../context.js';
import { printJson, writeErrorLine, writeLine } from '../ui/output.js';
import { resolveWorkspace } from '../workspace.js';

export interface SkillCliOptions {
  readonly json?: boolean;
}

function trustLabel(skill: Pick<Skill, 'source' | 'trust'>): string {
  if (skill.trust === 'untrusted') {
    return `tidak tepercaya (${skill.source})`;
  }

  return `tepercaya (${skill.source})`;
}

function oneLine(text: string, max = 110): string {
  const single = sanitizeTerminal(text).replace(/\s+/g, ' ').trim();
  return single.length <= max ? single : `${single.slice(0, max - 1)}…`;
}

async function discover(context: CliContext, workspaceArgument?: string): Promise<SkillDiscovery> {
  const workspace = resolveWorkspace(context.cwd, workspaceArgument);
  return discoverSkills({
    workspaceRoot: workspace,
    configDir: context.paths.configDir,
  });
}

/** `velanawa skill list [workspace]`: discovery + validasi + tampilan sumber/trust. */
export async function runSkillList(
  context: CliContext,
  workspaceArgument?: string,
  options: SkillCliOptions = {},
): Promise<number> {
  const discovery = await discover(context, workspaceArgument);

  if (options.json === true) {
    printJson(context, {
      searchedDirectories: discovery.searchedDirectories,
      skills: discovery.skills.map((skill) => ({
        name: skill.name,
        description: skill.description,
        ...(skill.version === undefined ? {} : { version: skill.version }),
        allowedTools: skill.allowedTools,
        source: skill.source,
        trust: skill.trust,
        path: skill.path,
        bodyTruncated: skill.bodyTruncated,
        references: skill.references,
      })),
      invalid: discovery.invalid,
    });
    return 0;
  }

  writeLine(context, context.theme.bold('Skills'));
  writeLine(
    context,
    context.theme.dim(
      `project: ${discovery.searchedDirectories.project} · user: ${sanitizeTerminal(discovery.searchedDirectories.user)}`,
    ),
  );
  writeLine(context);

  if (discovery.skills.length === 0) {
    writeLine(context, 'Tidak ada skill valid.');
  } else {
    for (const skill of discovery.skills) {
      const version = skill.version === undefined ? '' : `@${sanitizeTerminal(skill.version)}`;
      writeLine(
        context,
        `${context.theme.bold(`${sanitizeTerminal(skill.name)}${version}`)}  ${context.theme.dim(`[${trustLabel(skill)}]`)}`,
      );
      writeLine(context, `  ${context.theme.dim('deskripsi')} ${oneLine(skill.description)}`);
      writeLine(
        context,
        `  ${context.theme.dim('sumber   ')} ${sanitizeTerminal(skill.path)} · allowed-tools: ${skill.allowedTools.length === 0 ? '(kosong)' : sanitizeTerminal(skill.allowedTools.join(', '))}`,
      );
      if (skill.references.length > 0) {
        writeLine(
          context,
          `  ${context.theme.dim('referensi')} ${skill.references.map((reference) => `${sanitizeTerminal(reference.name)} (${String(reference.bytes)} byte)`).join(', ')}`,
        );
      }
    }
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
      `${String(discovery.skills.length)} skill valid · ${String(discovery.invalid.length)} tidak valid · skill hanya instruksi, tidak pernah dijalankan otomatis.`,
    ),
  );
  return 0;
}

/** `velanawa skill show <nama> [workspace]`: detail skill termasuk isi instruksi. */
export async function runSkillShow(
  context: CliContext,
  name: string,
  workspaceArgument?: string,
  options: SkillCliOptions = {},
): Promise<number> {
  const discovery = await discover(context, workspaceArgument);
  const skill = discovery.skills.find((entry) => entry.name === name);

  if (skill === undefined) {
    writeErrorLine(
      context,
      context.theme.paint('error', `Skill tidak ditemukan: ${sanitizeTerminal(name)}`),
    );
    return 1;
  }

  if (options.json === true) {
    printJson(context, {
      name: skill.name,
      description: skill.description,
      ...(skill.version === undefined ? {} : { version: skill.version }),
      allowedTools: skill.allowedTools,
      source: skill.source,
      trust: skill.trust,
      path: skill.path,
      body: skill.body,
      bodyTruncated: skill.bodyTruncated,
      references: skill.references,
    });
    return 0;
  }

  writeLine(context, context.theme.bold(`Skill: ${sanitizeTerminal(skill.name)}`));
  writeLine(context, `  ${context.theme.dim('versi      ')} ${skill.version ?? '-'}`);
  writeLine(
    context,
    `  ${context.theme.dim('sumber     ')} ${skill.source} · ${sanitizeTerminal(skill.path)}`,
  );
  writeLine(context, `  ${context.theme.dim('trust      ')} ${trustLabel(skill)}`);
  writeLine(context, `  ${context.theme.dim('deskripsi  ')} ${oneLine(skill.description, 300)}`);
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
  for (const line of sanitizeTerminal(skill.body).split('\n')) {
    writeLine(context, `  ${line}`);
  }
  if (skill.bodyTruncated) {
    writeLine(context, context.theme.dim('  [... isi dipotong pada batas ukuran]'));
  }
  writeLine(context);
  writeLine(
    context,
    context.theme.dim(
      'Skill tidak dapat mengubah policy inti, menonaktifkan approval, atau membuka akses di luar workspace.',
    ),
  );
  return 0;
}
