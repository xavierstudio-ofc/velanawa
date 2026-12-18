// © 2026 Velanawa · Dibuat oleh Xavier · All Rights Reserved · VLNW-XVR-20261214

import type { ToolRegistry } from '../agent/tools.js';
import type { ToolDefinition } from '../agent/types.js';
import { redact, truncate } from '../provider/redact.js';

/**
 * Planner dan verification workflow Rilis stabil (spesifikasi runtime).
 *
 * Aturan yang ditegakkan:
 * - task memiliki status `pending`, `in_progress`, `completed`, `blocked`;
 * - task TIDAK boleh menjadi `completed` tanpa bukti (file, command, atau test);
 * - task `blocked` wajib punya catatan alasan;
 * - verifikasi dicatat apa adanya (command, exit code, ringkasan) dan
 *   di-redaksi sebelum disimpan;
 * - final report merangkum status task, bukti, dan hasil verifikasi, serta
 *   memberi peringatan jujur bila ada task selesai tanpa verifikasi tercatat.
 *
 * State disimpan di memori proses (satu instance Planner per sesi CLI) dan
 * tidak menulis file; persistence session sudah ditangani SessionStore.
 */

export const TASK_STATUSES = ['pending', 'in_progress', 'completed', 'blocked'] as const;
export type TaskStatus = (typeof TASK_STATUSES)[number];

export interface PlanTask {
  readonly id: string;
  readonly title: string;
  readonly status: TaskStatus;
  readonly note?: string | undefined;
  readonly evidence?: string | undefined;
  readonly updatedAt: string;
}

export interface VerificationRecord {
  readonly id: string;
  readonly taskId?: string | undefined;
  readonly command: string;
  readonly exitCode: number | null;
  readonly ok: boolean;
  readonly summary: string;
  readonly at: string;
}

export interface Plan {
  readonly goal: string;
  readonly tasks: readonly PlanTask[];
  readonly verifications: readonly VerificationRecord[];
  readonly createdAt: string;
  readonly updatedAt: string;
}

export interface PlannerLimits {
  readonly maxGoalChars: number;
  readonly maxTasks: number;
  readonly maxTitleChars: number;
  readonly maxNoteChars: number;
  readonly maxEvidenceChars: number;
  readonly maxCommandChars: number;
  readonly maxSummaryChars: number;
}

export const DEFAULT_PLANNER_LIMITS: PlannerLimits = Object.freeze({
  maxGoalChars: 1_000,
  maxTasks: 50,
  maxTitleChars: 200,
  maxNoteChars: 1_000,
  maxEvidenceChars: 2_000,
  maxCommandChars: 1_000,
  maxSummaryChars: 2_000,
});

export class PlannerError extends Error {
  readonly code: string;

  constructor(message: string, code: string) {
    super(message);
    this.name = 'PlannerError';
    this.code = code;
  }
}

function isTaskStatus(value: unknown): value is TaskStatus {
  return typeof value === 'string' && (TASK_STATUSES as readonly string[]).includes(value);
}

function cleanText(value: string, maxChars: number): string {
  return truncate(redact(value.trim()), maxChars);
}

export interface CreatePlanInput {
  readonly goal: string;
  readonly tasks: readonly (
    string | { readonly id?: string | undefined; readonly title: string }
  )[];
  /** `true` mengganti rencana lama secara eksplisit (mis. task baru dari pengguna). */
  readonly replace?: boolean | undefined;
}

export interface UpdateTaskInput {
  readonly id: string;
  readonly status: TaskStatus;
  readonly note?: string | undefined;
  readonly evidence?: string | undefined;
}

export interface RecordVerificationInput {
  readonly taskId?: string | undefined;
  readonly command: string;
  readonly exitCode: number | null;
  readonly ok: boolean;
  readonly summary?: string | undefined;
}

/**
 * State planner satu proses.
 *
 * Semua method memvalidasi input dan melempar {@link PlannerError} dengan kode
 * stabil; tools membungkusnya menjadi `isError: true` agar model bisa pulih.
 */
export class Planner {
  readonly #limits: PlannerLimits;
  readonly #now: () => Date;
  #plan: Plan | undefined;
  #verificationSeq = 0;

  constructor(
    options: { readonly now?: () => Date; readonly limits?: Partial<PlannerLimits> } = {},
  ) {
    this.#limits = { ...DEFAULT_PLANNER_LIMITS, ...options.limits };
    this.#now = options.now ?? (() => new Date());
  }

  get plan(): Plan | undefined {
    return this.#plan;
  }

  create(input: CreatePlanInput): Plan {
    if (this.#plan !== undefined && input.replace !== true) {
      throw new PlannerError(
        'Rencana sudah ada; gunakan plan_update/plan_list, atau plan_create dengan replace:true untuk memulai rencana baru.',
        'ERR_PLAN_EXISTS',
      );
    }

    const goal = cleanText(input.goal, this.#limits.maxGoalChars);
    if (goal.length === 0) {
      throw new PlannerError('Tujuan rencana tidak boleh kosong.', 'ERR_PLAN_INVALID');
    }

    if (input.tasks.length === 0) {
      throw new PlannerError('Rencana memerlukan minimal satu task.', 'ERR_PLAN_INVALID');
    }

    if (input.tasks.length > this.#limits.maxTasks) {
      throw new PlannerError(
        `Jumlah task melebihi batas ${this.#limits.maxTasks}.`,
        'ERR_PLAN_INVALID',
      );
    }

    const seen = new Set<string>();
    const timestamp = this.#now().toISOString();
    const tasks: PlanTask[] = [];

    for (const [index, raw] of input.tasks.entries()) {
      if (typeof raw !== 'string' && (typeof raw !== 'object' || raw === null)) {
        throw new PlannerError(
          `Task ke-${index + 1} harus berupa string atau objek {title, id?}.`,
          'ERR_PLAN_INVALID',
        );
      }

      const entry = typeof raw === 'string' ? { title: raw } : raw;
      const rawId = entry.id;
      if (rawId !== undefined && typeof rawId !== 'string') {
        throw new PlannerError(`ID task ke-${index + 1} harus berupa string.`, 'ERR_PLAN_INVALID');
      }

      const id = rawId ?? `t${index + 1}`;
      if (!/^[a-z0-9_-]{1,32}$/.test(id) || seen.has(id)) {
        throw new PlannerError(
          `ID task "${id}" tidak valid atau duplikat (pakai [a-z0-9_-], maks 32).`,
          'ERR_PLAN_INVALID',
        );
      }

      const title = cleanText(entry.title, this.#limits.maxTitleChars);
      if (title.length === 0) {
        throw new PlannerError(`Task "${id}" harus memiliki judul.`, 'ERR_PLAN_INVALID');
      }

      seen.add(id);
      tasks.push({ id, title, status: 'pending', updatedAt: timestamp });
    }

    this.#verificationSeq = 0;
    this.#plan = {
      goal,
      tasks,
      verifications: [],
      createdAt: timestamp,
      updatedAt: timestamp,
    };

    return this.#plan;
  }

  update(input: UpdateTaskInput): Plan {
    const plan = this.#requirePlan();
    if (!isTaskStatus(input.status)) {
      throw new PlannerError(
        `Status "${String(input.status)}" tidak dikenal; pakai ${TASK_STATUSES.join('|')}.`,
        'ERR_PLAN_INVALID',
      );
    }

    const index = plan.tasks.findIndex((task) => task.id === input.id);
    if (index < 0) {
      throw new PlannerError(`Task "${input.id}" tidak ditemukan.`, 'ERR_PLAN_TASK_NOT_FOUND');
    }

    const current = plan.tasks[index]!;
    const note =
      input.note === undefined ? current.note : cleanText(input.note, this.#limits.maxNoteChars);
    const evidence =
      input.evidence === undefined
        ? current.evidence
        : cleanText(input.evidence, this.#limits.maxEvidenceChars);

    if (input.status === 'completed' && (evidence === undefined || evidence.length === 0)) {
      throw new PlannerError(
        'Task tidak boleh dinyatakan completed tanpa bukti (field evidence: file, command, atau test yang benar-benar dijalankan).',
        'ERR_PLAN_EVIDENCE_REQUIRED',
      );
    }

    if (input.status === 'blocked' && (note === undefined || note.length === 0)) {
      throw new PlannerError(
        'Task blocked wajib menyertakan catatan alasan (field note).',
        'ERR_PLAN_NOTE_REQUIRED',
      );
    }

    const updated: PlanTask = {
      ...current,
      status: input.status,
      ...(note === undefined ? {} : { note }),
      ...(evidence === undefined ? {} : { evidence }),
      updatedAt: this.#now().toISOString(),
    };

    this.#plan = {
      ...plan,
      tasks: plan.tasks.map((task, position) => (position === index ? updated : task)),
      updatedAt: updated.updatedAt,
    };

    return this.#plan;
  }

  recordVerification(input: RecordVerificationInput): VerificationRecord {
    const plan = this.#requirePlan();
    if (input.taskId !== undefined && !plan.tasks.some((task) => task.id === input.taskId)) {
      throw new PlannerError(`Task "${input.taskId}" tidak ditemukan.`, 'ERR_PLAN_TASK_NOT_FOUND');
    }

    if (
      input.exitCode !== null &&
      (typeof input.exitCode !== 'number' || !Number.isInteger(input.exitCode))
    ) {
      throw new PlannerError(
        'exitCode verifikasi harus berupa integer atau null.',
        'ERR_PLAN_INVALID',
      );
    }

    const command = cleanText(input.command, this.#limits.maxCommandChars);
    if (command.length === 0) {
      throw new PlannerError('Command verifikasi tidak boleh kosong.', 'ERR_PLAN_INVALID');
    }

    this.#verificationSeq += 1;
    const record: VerificationRecord = {
      id: `v${this.#verificationSeq}`,
      ...(input.taskId === undefined ? {} : { taskId: input.taskId }),
      command,
      exitCode: input.exitCode,
      ok: input.ok,
      summary: cleanText(input.summary ?? '', this.#limits.maxSummaryChars),
      at: this.#now().toISOString(),
    };

    this.#plan = {
      ...plan,
      verifications: [...plan.verifications, record],
      updatedAt: record.at,
    };

    return record;
  }

  /** Render ringkasan rencana untuk model/pengguna. */
  render(plan: Plan = this.#requirePlan()): string {
    const counts = countStatuses(plan.tasks);
    const lines = [
      `# Rencana: ${plan.goal}`,
      `Status: ${counts.completed}/${plan.tasks.length} selesai` +
        (counts.blocked > 0 ? `, ${counts.blocked} blocked` : '') +
        (counts.in_progress > 0 ? `, ${counts.in_progress} dikerjakan` : '') +
        (counts.pending > 0 ? `, ${counts.pending} pending` : ''),
      '',
      '## Task',
    ];

    for (const task of plan.tasks) {
      const marker =
        task.status === 'completed'
          ? 'x'
          : task.status === 'in_progress'
            ? '~'
            : task.status === 'blocked'
              ? '!'
              : ' ';
      let line = `- [${marker}] ${task.id} (${task.status}): ${task.title}`;
      if (task.evidence !== undefined && task.evidence.length > 0) {
        line += ` — bukti: ${task.evidence}`;
      }
      if (task.note !== undefined && task.note.length > 0) {
        line += ` — catatan: ${task.note}`;
      }
      lines.push(line);
    }

    if (plan.verifications.length > 0) {
      lines.push('', '## Verifikasi');
      for (const record of plan.verifications) {
        const target = record.taskId === undefined ? '' : ` [${record.taskId}]`;
        lines.push(
          `- ${record.id}${target} \`${record.command}\` → exit ${record.exitCode ?? 'null'} (${
            record.ok ? 'ok' : 'gagal'
          })${record.summary.length > 0 ? ` — ${record.summary}` : ''}`,
        );
      }
    }

    return lines.join('\n');
  }

  /**
   * Laporan akhir jujur: status task, bukti, verifikasi, dan peringatan.
   *
   * Tidak pernah menyatakan verifikasi yang tidak tercatat.
   */
  finalReport(summary?: string): string {
    const plan = this.#requirePlan();
    const counts = countStatuses(plan.tasks);
    const lines = ['# Laporan akhir', `Tujuan: ${plan.goal}`, ''];

    if (summary !== undefined && summary.trim().length > 0) {
      lines.push(cleanText(summary, 2_000), '');
    }

    lines.push(`Status task: ${counts.completed}/${plan.tasks.length} selesai.`, '', '## Task');

    for (const task of plan.tasks) {
      lines.push(
        `- [${task.status}] ${task.title}${task.evidence === undefined ? '' : ` — bukti: ${task.evidence}`}${
          task.note === undefined ? '' : ` — catatan: ${task.note}`
        }`,
      );
    }

    lines.push('', '## Verifikasi');
    if (plan.verifications.length === 0) {
      lines.push('- Belum ada verifikasi yang tercatat (verify_record belum dipanggil).');
    } else {
      for (const record of plan.verifications) {
        lines.push(
          `- \`${record.command}\` → exit ${record.exitCode ?? 'null'} (${record.ok ? 'ok' : 'gagal'})${
            record.summary.length > 0 ? ` — ${record.summary}` : ''
          }`,
        );
      }
    }

    const warnings: string[] = [];
    if (counts.completed > 0 && !plan.verifications.some((record) => record.ok)) {
      warnings.push(
        'Ada task selesai tetapi belum ada verifikasi sukses tercatat; jalankan test/command dan catat lewat verify_record.',
      );
    }
    if (counts.completed < plan.tasks.length) {
      warnings.push(
        `${plan.tasks.length - counts.completed} task belum selesai; jangan klaim seluruh pekerjaan selesai.`,
      );
    }

    if (warnings.length > 0) {
      lines.push('', '## Peringatan');
      for (const warning of warnings) {
        lines.push(`- ${warning}`);
      }
    }

    return lines.join('\n');
  }

  #requirePlan(): Plan {
    if (this.#plan === undefined) {
      throw new PlannerError(
        'Belum ada rencana; panggil plan_create terlebih dahulu.',
        'ERR_PLAN_MISSING',
      );
    }

    return this.#plan;
  }
}

function countStatuses(tasks: readonly PlanTask[]): Record<TaskStatus, number> {
  const counts: Record<TaskStatus, number> = {
    pending: 0,
    in_progress: 0,
    completed: 0,
    blocked: 0,
  };

  for (const task of tasks) {
    counts[task.status] += 1;
  }

  return counts;
}

function inputString(
  input: Readonly<Record<string, unknown>>,
  name: string,
  required: true,
): string;
function inputString(
  input: Readonly<Record<string, unknown>>,
  name: string,
  required: false,
): string | undefined;
function inputString(
  input: Readonly<Record<string, unknown>>,
  name: string,
  required: boolean,
): string | undefined {
  const value = input[name];
  if (value === undefined) {
    if (required) {
      throw new PlannerError(`Field "${name}" wajib diisi.`, 'ERR_TOOL_INPUT_INVALID');
    }

    return undefined;
  }

  if (typeof value !== 'string') {
    throw new PlannerError(`Field "${name}" harus berupa string.`, 'ERR_TOOL_INPUT_INVALID');
  }

  return value;
}

function parseTasks(
  input: Readonly<Record<string, unknown>>,
): readonly { readonly id?: string | undefined; readonly title: string }[] {
  const value = input.tasks;
  if (!Array.isArray(value)) {
    throw new PlannerError('Field "tasks" harus berupa array.', 'ERR_TOOL_INPUT_INVALID');
  }

  return value.map((entry, index) => {
    if (typeof entry === 'string') {
      return { title: entry };
    }

    if (typeof entry !== 'object' || entry === null || Array.isArray(entry)) {
      throw new PlannerError(
        `Task ke-${index + 1} harus berupa string atau objek {title, id?}.`,
        'ERR_TOOL_INPUT_INVALID',
      );
    }

    const record = entry as Record<string, unknown>;
    const title = record.title;
    if (typeof title !== 'string') {
      throw new PlannerError(
        `Task ke-${index + 1}: field "title" harus string.`,
        'ERR_TOOL_INPUT_INVALID',
      );
    }

    const id = record.id;
    if (id !== undefined && typeof id !== 'string') {
      throw new PlannerError(
        `Task ke-${index + 1}: field "id" harus string.`,
        'ERR_TOOL_INPUT_INVALID',
      );
    }

    return { ...(id === undefined ? {} : { id }), title };
  });
}

function plannerFailure(error: unknown, label: string): { output: string; isError: true } {
  if (error instanceof PlannerError) {
    return { output: error.message, isError: true };
  }

  const message = error instanceof Error ? error.message : String(error);
  return { output: truncate(`${label} gagal: ${message}`, 400), isError: true };
}

export interface PlannerToolOptions {
  /** Instance planner yang dipakai bersama; default instance baru. */
  readonly planner?: Planner | undefined;
  readonly now?: (() => Date) | undefined;
}

/**
 * Membuat tool planner/verification.
 *
 * Permission `read` dipakai karena tool tidak menyentuh filesystem/jaringan;
 * state hanya di memori proses. Efek samping nyata (mengubah file, menjalankan
 * shell) tetap lewat tool lain yang permission-nya diatur policy.
 */
export function createPlannerTools(options: PlannerToolOptions = {}): readonly ToolDefinition[] {
  const planner =
    options.planner ?? new Planner(options.now === undefined ? {} : { now: options.now });

  const planCreate: ToolDefinition = {
    name: 'plan_create',
    description:
      'Membuat rencana tugas berstatus (pending/in_progress/completed/blocked). Untuk tugas sederhana tidak wajib.',
    permission: 'read',
    inputSchema: {
      type: 'object',
      properties: {
        goal: { type: 'string', minLength: 1, maxLength: 1_000 },
        tasks: {
          type: 'array',
          minItems: 1,
          maxItems: 50,
          items: {
            type: ['string', 'object'],
            properties: {
              id: { type: 'string', minLength: 1, maxLength: 32 },
              title: { type: 'string', minLength: 1, maxLength: 200 },
            },
            required: ['title'],
            additionalProperties: false,
          },
        },
        replace: { type: 'boolean' },
      },
      required: ['goal', 'tasks'],
      additionalProperties: false,
    },
    execute(input) {
      try {
        if (input.replace !== undefined && typeof input.replace !== 'boolean') {
          throw new PlannerError('Field "replace" harus berupa boolean.', 'ERR_TOOL_INPUT_INVALID');
        }

        const plan = planner.create({
          goal: inputString(input, 'goal', true),
          tasks: parseTasks(input),
          ...(input.replace === undefined ? {} : { replace: input.replace }),
        });
        return Promise.resolve({ output: planner.render(plan) });
      } catch (error) {
        return Promise.resolve(plannerFailure(error, 'plan_create'));
      }
    },
  };

  const planUpdate: ToolDefinition = {
    name: 'plan_update',
    description:
      'Mengubah status task. Status completed WAJIB menyertakan evidence (file/command/test nyata); blocked WAJIB menyertakan note.',
    permission: 'read',
    inputSchema: {
      type: 'object',
      properties: {
        id: { type: 'string', minLength: 1, maxLength: 32 },
        status: { type: 'string', enum: [...TASK_STATUSES] },
        note: { type: 'string', maxLength: 1_000 },
        evidence: { type: 'string', maxLength: 2_000 },
      },
      required: ['id', 'status'],
      additionalProperties: false,
    },
    execute(input) {
      try {
        const status = input.status;
        if (!isTaskStatus(status)) {
          throw new PlannerError('Status task tidak valid.', 'ERR_TOOL_INPUT_INVALID');
        }

        const note = inputString(input, 'note', false);
        const evidence = inputString(input, 'evidence', false);
        const plan = planner.update({
          id: inputString(input, 'id', true),
          status,
          ...(note === undefined ? {} : { note }),
          ...(evidence === undefined ? {} : { evidence }),
        });

        return Promise.resolve({ output: planner.render(plan) });
      } catch (error) {
        return Promise.resolve(plannerFailure(error, 'plan_update'));
      }
    },
  };

  const planList: ToolDefinition = {
    name: 'plan_list',
    description: 'Menampilkan rencana saat ini beserta status task dan catatan verifikasi.',
    permission: 'read',
    inputSchema: {
      type: 'object',
      properties: {},
      additionalProperties: false,
    },
    execute() {
      try {
        return Promise.resolve({ output: planner.render() });
      } catch (error) {
        return Promise.resolve(plannerFailure(error, 'plan_list'));
      }
    },
  };

  const verifyRecord: ToolDefinition = {
    name: 'verify_record',
    description:
      'Mencatat hasil verifikasi nyata (command, exit code, ringkasan output). Panggil setelah menjalankan test/command.',
    permission: 'read',
    inputSchema: {
      type: 'object',
      properties: {
        taskId: { type: 'string', minLength: 1, maxLength: 32 },
        command: { type: 'string', minLength: 1, maxLength: 1_000 },
        exitCode: { type: ['integer', 'null'] },
        ok: { type: 'boolean' },
        summary: { type: 'string', maxLength: 2_000 },
      },
      required: ['command', 'ok'],
      additionalProperties: false,
    },
    execute(input) {
      try {
        const taskId = inputString(input, 'taskId', false);
        const exitCode = input.exitCode;
        if (exitCode !== undefined && exitCode !== null && typeof exitCode !== 'number') {
          throw new PlannerError(
            'Field "exitCode" harus integer atau null.',
            'ERR_TOOL_INPUT_INVALID',
          );
        }

        if (typeof input.ok !== 'boolean') {
          throw new PlannerError('Field "ok" harus boolean.', 'ERR_TOOL_INPUT_INVALID');
        }

        const record = planner.recordVerification({
          ...(taskId === undefined ? {} : { taskId }),
          command: inputString(input, 'command', true),
          exitCode: exitCode ?? null,
          ok: input.ok,
          ...(input.summary === undefined ? {} : { summary: inputString(input, 'summary', false) }),
        });

        return Promise.resolve({
          output:
            `Verifikasi ${record.id} dicatat: \`${record.command}\` exit ${record.exitCode ?? 'null'} (${record.ok ? 'ok' : 'gagal'}).\n` +
            planner.render(),
        });
      } catch (error) {
        return Promise.resolve(plannerFailure(error, 'verify_record'));
      }
    },
  };

  const finalReport: ToolDefinition = {
    name: 'final_report',
    description:
      'Menyusun laporan akhir dari rencana dan verifikasi tercatat, termasuk peringatan bila ada yang belum terbukti.',
    permission: 'read',
    inputSchema: {
      type: 'object',
      properties: {
        summary: { type: 'string', maxLength: 2_000 },
      },
      additionalProperties: false,
    },
    execute(input) {
      try {
        const summary = inputString(input, 'summary', false);
        return Promise.resolve({
          output: planner.finalReport(summary),
        });
      } catch (error) {
        return Promise.resolve(plannerFailure(error, 'final_report'));
      }
    },
  };

  return [planCreate, planUpdate, planList, verifyRecord, finalReport];
}

/** Mendaftarkan seluruh tool planner ke registry; duplikat ditolak registry. */
export function registerPlannerTools(
  registry: ToolRegistry,
  options: PlannerToolOptions = {},
): void {
  registry.registerAll(createPlannerTools(options));
}
