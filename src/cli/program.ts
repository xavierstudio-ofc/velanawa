// © 2026 Velanawa · Dibuat oleh Xavier · MIT License · VLNW-XVR-20261214

import { Command } from 'commander';

import { COPYRIGHT_NOTICE, EXECUTABLE_NAME, PRODUCT_NAME } from '../shared/identity.js';
import type { CliContext } from './context.js';
import { runAbout } from './commands/about.js';
import { runConfig } from './commands/config.js';
import { runDoctor } from './commands/doctor.js';
import { runInteractive } from './commands/interactive.js';
import { runNewProject } from './commands/new.js';
import {
  runSessionClear,
  runSessionDelete,
  runSessionList,
  runSessionShow,
} from './commands/session.js';
import {
  runModelFallbackAdd,
  runModelFallbackClear,
  runModelFallbackList,
  runModelFallbackRemove,
  runModelList,
  runModelUse,
  runProviderAdd,
  runProviderInspect,
  runProviderList,
  runProviderModels,
  runProviderRemove,
  runProviderTest,
  type ModelFallbackOptions,
  type ModelUseOptions,
  type ProviderAddOptions,
  type ProviderCliOptions,
  type ProviderModelsOptions,
  type ProviderTestOptions,
} from './commands/provider.js';
import { runVersion } from './commands/version.js';
import { runSkillList, runSkillShow } from './commands/skill.js';
import {
  runMcpAdd,
  runMcpInspect,
  runMcpList,
  runMcpRemove,
  runMcpSetEnabled,
  runMcpTest,
  type McpAddOptions,
  type McpCliOptions,
} from './commands/mcp.js';
import { writeErrorLine } from './ui/output.js';

interface JsonOption {
  readonly json?: boolean;
}

interface RootOptions extends JsonOption {
  readonly version?: boolean;
  readonly resume?: string;
  readonly skill?: readonly string[];
}

/**
 * Merangkai command Velanawa.
 *
 * Hanya command yang benar-benar bekerja yang didaftarkan; tidak ada placeholder.
 */
export function buildProgram(context: CliContext): Command {
  const program = new Command();

  program
    .name(EXECUTABLE_NAME)
    .usage('[options] [workspace]')
    .description(`${PRODUCT_NAME} — AI coding agent CLI`)
    .argument('[workspace]', 'direktori workspace (default: direktori saat ini)')
    .option('-V, --version', 'banner, versi, dan notice kepemilikan')
    .option('--json', 'keluaran JSON stabil (bersama --version)')
    .option('--resume <id>', 'lanjutkan session tersimpan')
    .option('--skill <name>', 'pilih skill untuk sesi ini (boleh diulang)', collect, [])
    .helpOption('-h, --help', 'tampilkan bantuan')
    .showHelpAfterError()
    .addHelpText('after', `\n${COPYRIGHT_NOTICE}`)
    .action(async (workspace: string | undefined, options: RootOptions) => {
      if (options.version === true) {
        process.exitCode = runVersion(context, { json: options.json === true });
        return;
      }

      if (options.json === true) {
        writeErrorLine(
          context,
          'Opsi --json hanya berlaku untuk --version, about, config, atau doctor.',
        );
        process.exitCode = 1;
        return;
      }

      process.exitCode = await runInteractive(context, workspace, {
        resume: options.resume,
        selectSkills: options.skill ?? [],
      });
    });

  program
    .command('new <folder>')
    .description('buat folder project baru (wajib) lalu mulai sesi di dalamnya')
    .action(async (folder: string) => {
      process.exitCode = await runNewProject(context, folder);
    });

  program
    .command('about')
    .description('identitas, versi, lisensi, dan lokasi data')
    .option('--json', 'keluaran JSON')
    .action((_options: JsonOption, command: Command) => {
      process.exitCode = runAbout(context, { json: jsonRequested(command) });
    });

  program
    .command('config')
    .description('lokasi direktori konfigurasi, data, cache, dan log')
    .option('--json', 'keluaran JSON')
    .action((_options: JsonOption, command: Command) => {
      process.exitCode = runConfig(context, { json: jsonRequested(command) });
    });

  program
    .command('doctor')
    .description('periksa lingkungan dan direktori lokal')
    .option('--json', 'keluaran JSON')
    .action((_options: JsonOption, command: Command) => {
      process.exitCode = runDoctor(context, { json: jsonRequested(command) });
    });

  const provider = program
    .command('provider')
    .description('kelola endpoint provider (tambah, lihat, uji, discovery model)');

  provider
    .command('add <id>')
    .description('tambahkan provider; API key disimpan sebagai referensi environment')
    .requiredOption('--protocol <protocol>', 'openai-chat atau anthropic-messages')
    .requiredOption('--base-url <url>', 'basis API, mis. https://api.openai.com/v1')
    .option('--api-key-env <name>', 'nama variabel lingkungan berisi API key')
    .option('--no-auth', 'endpoint tanpa API key (Ollama, LM Studio, gateway lokal)')
    .option('--name <label>', 'label tampilan')
    .option('--timeout <ms>', 'timeout permintaan dalam milidetik')
    .option('--header <header>', 'header kustom "Nama: Nilai" (boleh diulang)', collect, [])
    .option('--model <id>', 'model awal (boleh diulang)', collect, [])
    .option('--allow-insecure-http', 'izinkan HTTP hanya untuk loopback (development)')
    .option('--allow-private-network', 'izinkan endpoint di jaringan private')
    .option('--json', 'keluaran JSON')
    .action(async (id: string, options: ProviderAddOptions, command: Command) => {
      process.exitCode = await runProviderAdd(context, id, withJson(options, command));
    });

  provider
    .command('list')
    .description('daftar provider yang tersimpan')
    .option('--json', 'keluaran JSON')
    .action(async (_options: ProviderCliOptions, command: Command) => {
      process.exitCode = await runProviderList(context, { json: jsonRequested(command) });
    });

  provider
    .command('inspect <id>')
    .description('detail konfigurasi satu provider')
    .option('--json', 'keluaran JSON')
    .action(async (id: string, _options: ProviderCliOptions, command: Command) => {
      process.exitCode = await runProviderInspect(context, id, {
        json: jsonRequested(command),
      });
    });

  provider
    .command('test <id>')
    .description('kirim satu permintaan kecil untuk membuktikan koneksi')
    .option('--model <id>', 'model yang dipakai untuk uji')
    .option('--json', 'keluaran JSON')
    .action(async (id: string, options: ProviderTestOptions, command: Command) => {
      process.exitCode = await runProviderTest(context, id, withJson(options, command));
    });

  provider
    .command('models <id>')
    .description('ambil daftar model dari endpoint (bila didukung)')
    .option('--save', 'simpan model yang ditemukan ke konfigurasi')
    .option('--json', 'keluaran JSON')
    .action(async (id: string, options: ProviderModelsOptions, command: Command) => {
      process.exitCode = await runProviderModels(context, id, withJson(options, command));
    });

  provider
    .command('remove <id>')
    .description('hapus provider dari konfigurasi')
    .option('--json', 'keluaran JSON')
    .action(async (id: string, _options: ProviderCliOptions, command: Command) => {
      process.exitCode = await runProviderRemove(context, id, { json: jsonRequested(command) });
    });

  const model = program.command('model').description('pilih model default dan lihat daftar model');

  model
    .command('use <selector>')
    .description('jadikan model default, format <provider>/<model>')
    .option('--label <label>', 'label tampilan model')
    .option('--json', 'keluaran JSON')
    .action(async (selector: string, options: ModelUseOptions, command: Command) => {
      process.exitCode = await runModelUse(context, selector, withJson(options, command));
    });

  model
    .command('list')
    .description('daftar model per provider')
    .option('--provider <id>', 'batasi ke satu provider')
    .option('--json', 'keluaran JSON')
    .action(async (options: ProviderCliOptions & { provider?: string }, command: Command) => {
      process.exitCode = await runModelList(context, withJson(options, command));
    });

  const fallback = model.command('fallback').description('kelola fallback model');

  fallback
    .command('add <selector>')
    .description('tambahkan model fallback, format <provider>/<model>')
    .option('--priority <n>', 'urutan prioritas (1 = pertama dicoba)')
    .option('--json', 'keluaran JSON')
    .action(async (selector: string, options: ModelFallbackOptions, command: Command) => {
      process.exitCode = await runModelFallbackAdd(context, selector, withJson(options, command));
    });

  fallback
    .command('remove <selector>')
    .description('hapus satu fallback, format <provider>/<model>')
    .option('--json', 'keluaran JSON')
    .action(async (selector: string, _options: ProviderCliOptions, command: Command) => {
      process.exitCode = await runModelFallbackRemove(context, selector, {
        json: jsonRequested(command),
      });
    });

  fallback
    .command('list')
    .description('daftar fallback terurut prioritas')
    .option('--json', 'keluaran JSON')
    .action(async (_options: ProviderCliOptions, command: Command) => {
      process.exitCode = await runModelFallbackList(context, { json: jsonRequested(command) });
    });

  fallback
    .command('clear')
    .description('hapus semua fallback')
    .option('--json', 'keluaran JSON')
    .action(async (_options: ProviderCliOptions, command: Command) => {
      process.exitCode = await runModelFallbackClear(context, { json: jsonRequested(command) });
    });

  const session = program
    .command('session')
    .description('kelola session tersimpan (list, show, delete, clear)');

  session
    .command('list')
    .description('daftar session tersimpan')
    .option('--json', 'keluaran JSON')
    .action(async (_options: JsonOption, command: Command) => {
      process.exitCode = await runSessionList(context, { json: jsonRequested(command) });
    });

  session
    .command('show <id>')
    .description('tampilkan detail satu session')
    .option('--json', 'keluaran JSON')
    .action(async (id: string, _options: JsonOption, command: Command) => {
      process.exitCode = await runSessionShow(context, id, { json: jsonRequested(command) });
    });

  session
    .command('delete <id>')
    .description('hapus satu session (tidak menyentuh workspace)')
    .option('--json', 'keluaran JSON')
    .action(async (id: string, _options: JsonOption, command: Command) => {
      process.exitCode = await runSessionDelete(context, id, { json: jsonRequested(command) });
    });

  session
    .command('clear')
    .description('hapus semua session')
    .option('--json', 'keluaran JSON')
    .action(async (_options: JsonOption, command: Command) => {
      process.exitCode = await runSessionClear(context, { json: jsonRequested(command) });
    });

  const skill = program
    .command('skill')
    .description('skills tambahan: instruksi berlabel, bukan executable otomatis');

  skill
    .command('list [workspace]')
    .description('temukan dan validasi skill (project tidak tepercaya, user tepercaya)')
    .option('--json', 'keluaran JSON')
    .action(async (workspace: string | undefined, _options: JsonOption, command: Command) => {
      process.exitCode = await runSkillList(context, workspace, { json: jsonRequested(command) });
    });

  skill
    .command('show <name> [workspace]')
    .description('tampilkan metadata, sumber/trust, dan isi satu skill')
    .option('--json', 'keluaran JSON')
    .action(
      async (
        name: string,
        workspace: string | undefined,
        _options: JsonOption,
        command: Command,
      ) => {
        process.exitCode = await runSkillShow(context, name, workspace, {
          json: jsonRequested(command),
        });
      },
    );

  const mcp = program
    .command('mcp')
    .description('kelola server MCP (stdio, protokol 2025-06-18, approval per panggilan)');

  mcp
    .command('add <id>')
    .description('tambahkan server MCP (default belum enabled; tidak dihubungkan otomatis)')
    .requiredOption('--command <command>', 'executable server MCP (tanpa shell)')
    .option('--arg <arg>', 'argumen command (boleh diulang)', collect, [])
    .option('--env <pair>', 'environment tambahan NAMA=env:VARIABEL (boleh diulang)', collect, [])
    .option('--name <label>', 'label tampilan')
    .option('--permission <permission>', 'ask (default, wajib approval) atau deny')
    .option('--timeout <ms>', 'timeout request MCP dalam milidetik (1000-600000)')
    .option('--enable', 'langsung aktifkan untuk sesi interaktif berikutnya')
    .option('--json', 'keluaran JSON')
    .action(async (id: string, options: McpAddOptions, command: Command) => {
      process.exitCode = await runMcpAdd(context, id, withJson(options, command));
    });

  mcp
    .command('list')
    .description('daftar server MCP terkonfigurasi (tanpa menghubungkan)')
    .option('--json', 'keluaran JSON')
    .action(async (_options: McpCliOptions, command: Command) => {
      process.exitCode = await runMcpList(context, { json: jsonRequested(command) });
    });

  mcp
    .command('inspect <id>')
    .description('hubungkan eksplisit untuk menampilkan detail server + tools, lalu putus')
    .option('--json', 'keluaran JSON')
    .action(async (id: string, _options: McpCliOptions, command: Command) => {
      process.exitCode = await runMcpInspect(context, id, { json: jsonRequested(command) });
    });

  mcp
    .command('test <id>')
    .description('uji initialize + tools/list lalu disconnect')
    .option('--json', 'keluaran JSON')
    .action(async (id: string, _options: McpCliOptions, command: Command) => {
      process.exitCode = await runMcpTest(context, id, { json: jsonRequested(command) });
    });

  mcp
    .command('remove <id>')
    .description('hapus server MCP dari konfigurasi')
    .option('--json', 'keluaran JSON')
    .action(async (id: string, _options: McpCliOptions, command: Command) => {
      process.exitCode = await runMcpRemove(context, id, { json: jsonRequested(command) });
    });

  mcp
    .command('enable <id>')
    .description('izinkan server dihubungkan saat sesi interaktif dimulai')
    .option('--json', 'keluaran JSON')
    .action(async (id: string, _options: JsonOption, command: Command) => {
      process.exitCode = await runMcpSetEnabled(context, id, {
        enabled: true,
        json: jsonRequested(command),
      });
    });

  mcp
    .command('disable <id>')
    .description('jangan hubungkan server saat sesi interaktif dimulai')
    .option('--json', 'keluaran JSON')
    .action(async (id: string, _options: JsonOption, command: Command) => {
      process.exitCode = await runMcpSetEnabled(context, id, {
        enabled: false,
        json: jsonRequested(command),
      });
    });

  return program;
}

/** Mengumpulkan nilai opsi yang boleh diulang. */
function collect(value: string, previous: string[]): string[] {
  return [...previous, value];
}

/** `--json` dianggap aktif bila ada sebelum maupun sesudah nama command. */
function withJson<T extends { readonly json?: boolean }>(
  options: T,
  command: Command,
): T & { readonly json: boolean } {
  return { ...options, json: options.json === true || jsonRequested(command) };
}

/** Membaca `--json` baik ditempatkan sebelum maupun sesudah nama command. */
function jsonRequested(command: Command): boolean {
  const options = command.optsWithGlobals<JsonOption>();
  return options.json === true;
}
