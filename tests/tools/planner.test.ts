// © 2026 Velanawa · Dibuat oleh Xavier · All Rights Reserved · VLNW-XVR-20261214

import { describe, expect, it } from 'vitest';

import { DEFAULT_AGENT_BUDGET, type ToolDefinition } from '../../src/agent/types.js';
import { createPlannerTools, Planner, PlannerError } from '../../src/tools/planner.js';

const now = (): Date => new Date(Date.UTC(2026, 0, 1, 12, 0, 0));
const SIGNAL = new AbortController().signal;

function planner(): Planner {
  return new Planner({ now });
}

function toolsFor(instance: Planner = planner()): readonly ToolDefinition[] {
  return createPlannerTools({ planner: instance });
}

function byName(tools: readonly ToolDefinition[], name: string): ToolDefinition {
  const tool = tools.find((entry) => entry.name === name);
  if (tool === undefined) {
    throw new Error(`Tool ${name} tidak terdaftar.`);
  }

  return tool;
}

async function run(
  tools: readonly ToolDefinition[],
  name: string,
  input: Readonly<Record<string, unknown>> = {},
): Promise<{ ok: boolean; output: string }> {
  const outcome = await byName(tools, name).execute(input, {
    workspace: process.cwd(),
    signal: SIGNAL,
    budget: DEFAULT_AGENT_BUDGET,
  });

  return { ok: outcome.isError !== true, output: outcome.output };
}

describe('Planner', () => {
  it('membuat rencana dengan task pending dan ID berurutan', () => {
    const instance = planner();
    const plan = instance.create({
      goal: 'perbaiki kalkulator',
      tasks: ['baca kode', 'tulis test'],
    });

    expect(plan.tasks.map((task) => task.id)).toEqual(['t1', 't2']);
    expect(plan.tasks.every((task) => task.status === 'pending')).toBe(true);
    expect(instance.render(plan)).toContain('0/2 selesai');
  });

  it('menolak rencana kedua dan rencana tanpa task', () => {
    const instance = planner();
    instance.create({ goal: 'tugas', tasks: ['satu'] });

    expect(() => instance.create({ goal: 'lagi', tasks: ['dua'] })).toThrow(PlannerError);
    expect(() => planner().create({ goal: 'kosong', tasks: [] })).toThrow(/minimal satu task/i);
  });

  it('mengganti rencana lama hanya dengan replace:true eksplisit', () => {
    const instance = planner();
    instance.create({ goal: 'tugas lama', tasks: ['satu'] });
    instance.update({ id: 't1', status: 'completed', evidence: 'bukti lama' });

    const replaced = instance.create({ goal: 'tugas baru', tasks: ['dua'], replace: true });
    expect(replaced.goal).toBe('tugas baru');
    expect(replaced.tasks.map((task) => task.title)).toEqual(['dua']);
    expect(replaced.verifications).toEqual([]);
  });

  it('menolak ID task tidak valid atau duplikat', () => {
    expect(() =>
      planner().create({ goal: 'x', tasks: [{ id: 'ID BURUK', title: 'satu' }] }),
    ).toThrow(/tidak valid/i);

    expect(() =>
      planner().create({
        goal: 'x',
        tasks: [
          { id: 't1', title: 'satu' },
          { id: 't1', title: 'dua' },
        ],
      }),
    ).toThrow(/duplikat/i);
  });

  it('menolak status completed tanpa bukti', () => {
    const instance = planner();
    instance.create({ goal: 'x', tasks: ['satu'] });

    expect(() => instance.update({ id: 't1', status: 'completed' })).toThrow(
      /tanpa bukti|evidence/i,
    );

    expect(() => instance.update({ id: 't1', status: 'completed', evidence: '  ' })).toThrow(
      /evidence/i,
    );
  });

  it('menerima completed bila ada bukti nyata', () => {
    const instance = planner();
    instance.create({ goal: 'x', tasks: ['satu'] });

    const plan = instance.update({
      id: 't1',
      status: 'completed',
      evidence: 'npm test → 12 lulus',
    });

    expect(plan.tasks[0]?.status).toBe('completed');
    expect(plan.tasks[0]?.evidence).toContain('npm test');
  });

  it('menolak blocked tanpa catatan dan menerima dengan catatan', () => {
    const instance = planner();
    instance.create({ goal: 'x', tasks: ['satu'] });

    expect(() => instance.update({ id: 't1', status: 'blocked' })).toThrow(/catatan|note/i);

    const plan = instance.update({
      id: 't1',
      status: 'blocked',
      note: 'menunggu akses jaringan',
    });
    expect(plan.tasks[0]?.note).toBe('menunggu akses jaringan');
  });

  it('menolak task yang tidak dikenal', () => {
    const instance = planner();
    instance.create({ goal: 'x', tasks: ['satu'] });

    expect(() => instance.update({ id: 't9', status: 'in_progress' })).toThrow(/tidak ditemukan/i);
  });

  it('mencatat verifikasi dan meredaksi secret', () => {
    const instance = planner();
    instance.create({ goal: 'x', tasks: ['satu'] });

    const record = instance.recordVerification({
      taskId: 't1',
      command: 'curl -H "Authorization: Bearer sk-test-RAHASIA12345"',
      exitCode: 0,
      ok: true,
      summary: 'API key sk-test-RAHASIA12345 tidak boleh tersimpan',
    });

    expect(record.command).toContain('[REDACTED]');
    expect(record.command).not.toContain('RAHASIA12345');
    expect(record.summary).not.toContain('RAHASIA12345');
  });

  it('laporan akhir jujur saat task selesai tanpa verifikasi sukses', () => {
    const instance = planner();
    instance.create({ goal: 'x', tasks: ['satu'] });
    instance.update({ id: 't1', status: 'completed', evidence: 'file berubah' });

    const report = instance.finalReport('selesai');
    expect(report).toContain('Tujuan: x');
    expect(report).toContain('bukti: file berubah');
    expect(report).toContain('Belum ada verifikasi yang tercatat');
    expect(report).toContain('belum ada verifikasi sukses tercatat');
  });

  it('laporan akhir memuat verifikasi dan tidak memperingatkan bila semua terbukti', () => {
    const instance = planner();
    instance.create({ goal: 'x', tasks: ['satu'] });
    instance.update({ id: 't1', status: 'completed', evidence: 'npm test lulus' });
    instance.recordVerification({
      taskId: 't1',
      command: 'npm test',
      exitCode: 0,
      ok: true,
      summary: '12 test lulus',
    });

    const report = instance.finalReport();
    expect(report).toContain('`npm test` → exit 0 (ok)');
    expect(report).toContain('1/1 selesai');
    expect(report).not.toContain('Peringatan');
  });

  it('menolak input task runtime yang salah bentuk dan exitCode non-integer', () => {
    expect(() => planner().create({ goal: 'x', tasks: [null as never] })).toThrow(PlannerError);
    expect(() =>
      planner().create({ goal: 'x', tasks: [{ id: 123 as never, title: 'satu' }] }),
    ).toThrow(PlannerError);

    const instance = planner();
    instance.create({ goal: 'x', tasks: ['satu'] });
    expect(() =>
      instance.recordVerification({ command: 'npm test', exitCode: 1.5, ok: false }),
    ).toThrow(/integer/i);
  });

  it('memperingatkan bila masih ada task belum selesai', () => {
    const instance = planner();
    instance.create({ goal: 'x', tasks: ['satu', 'dua'] });
    instance.update({ id: 't1', status: 'completed', evidence: 'bukti' });

    const report = instance.finalReport();
    expect(report).toContain('1 task belum selesai');
  });
});

describe('planner tools', () => {
  it('mendaftarkan lima tool dengan permission read', () => {
    const tools = toolsFor();
    expect(tools.map((tool) => tool.name).sort()).toEqual([
      'final_report',
      'plan_create',
      'plan_list',
      'plan_update',
      'verify_record',
    ]);

    for (const tool of tools) {
      expect(tool.permission).toBe('read');
    }
  });

  it('plan_create lalu plan_list bekerja lewat kontrak tool', async () => {
    const tools = toolsFor();

    const created = await run(tools, 'plan_create', {
      goal: 'perbaiki bug',
      tasks: ['baca kode', { id: 'test', title: 'tulis test' }],
    });
    expect(created.ok).toBe(true);
    expect(created.output).toContain('perbaiki bug');
    expect(created.output).toContain('test (pending)');

    const listed = await run(tools, 'plan_list');
    expect(listed.ok).toBe(true);
    expect(listed.output).toContain('baca kode');
  });

  it('plan_update menegakkan bukti dan catatan lewat tool', async () => {
    const tools = toolsFor();
    await run(tools, 'plan_create', { goal: 'x', tasks: ['satu'] });

    const noEvidence = await run(tools, 'plan_update', { id: 't1', status: 'completed' });
    expect(noEvidence.ok).toBe(false);
    expect(noEvidence.output).toMatch(/evidence|bukti/i);

    const blockedNoNote = await run(tools, 'plan_update', { id: 't1', status: 'blocked' });
    expect(blockedNoNote.ok).toBe(false);

    const completed = await run(tools, 'plan_update', {
      id: 't1',
      status: 'completed',
      evidence: 'npm test',
    });
    expect(completed.ok).toBe(true);
    expect(completed.output).toContain('1/1 selesai');
  });

  it('plan_list sebelum plan_create menghasilkan error jelas', async () => {
    const result = await run(toolsFor(), 'plan_list');
    expect(result.ok).toBe(false);
    expect(result.output).toMatch(/plan_create/i);
  });

  it('verify_record lalu final_report memuat hasil aktual', async () => {
    const tools = toolsFor();
    await run(tools, 'plan_create', { goal: 'x', tasks: ['satu'] });
    await run(tools, 'plan_update', { id: 't1', status: 'completed', evidence: 'file dibuat' });

    const verified = await run(tools, 'verify_record', {
      taskId: 't1',
      command: 'npm test',
      exitCode: 0,
      ok: true,
      summary: '12 test lulus',
    });
    expect(verified.ok).toBe(true);

    const report = await run(tools, 'final_report', { summary: 'pekerjaan selesai' });
    expect(report.ok).toBe(true);
    expect(report.output).toContain('pekerjaan selesai');
    expect(report.output).toContain('`npm test` → exit 0 (ok)');
    expect(report.output).not.toContain('Belum ada verifikasi');
  });

  it('verify_record menolak task yang tidak dikenal', async () => {
    const tools = toolsFor();
    await run(tools, 'plan_create', { goal: 'x', tasks: ['satu'] });

    const result = await run(tools, 'verify_record', {
      taskId: 't9',
      command: 'npm test',
      exitCode: 0,
      ok: true,
    });
    expect(result.ok).toBe(false);
    expect(result.output).toMatch(/tidak ditemukan/i);
  });

  it('menolak input task yang salah bentuk', async () => {
    const tools = toolsFor();
    const result = await run(tools, 'plan_create', { goal: 'x', tasks: [{ id: 't1' }] });
    expect(result.ok).toBe(false);
  });
});
