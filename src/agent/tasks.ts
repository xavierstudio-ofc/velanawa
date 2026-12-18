// © 2026 Velanawa · Dibuat oleh Xavier · MIT License · VLNW-XVR-20261214

/**
 * Papan tugas antar-agent.
 *
 * Satu agent hanya boleh memegang satu tugas pada satu waktu, dan dua agent
 * tidak boleh memegang tugas yang sama. Ini mencegah dua penulis bekerja pada
 * objective yang sama ketika `lead` mendelegasikan beberapa tugas berurutan.
 *
 * ponytail: tujuan per-file tidak dilacak (belum ada pemetaan file→tugas);
 * tambahkan bila suatu saat subagent boleh menulis paralel.
 */

export interface AgentTask {
  readonly agent: string;
  readonly objective: string;
  readonly startedAt: number;
}

export class TaskBoard {
  readonly #tasks = new Map<string, AgentTask>();

  /** Klaim tugas untuk satu agent; `false` bila agent sudah sibuk. */
  claim(agent: string, objective: string, now = Date.now()): boolean {
    if (this.#tasks.has(agent)) {
      return false;
    }

    this.#tasks.set(agent, { agent, objective, startedAt: now });
    return true;
  }

  /** Lepas tugas agent; aman walau tidak sedang bertugas. */
  finish(agent: string): void {
    this.#tasks.delete(agent);
  }

  /** Agent yang masih bertugas, urut sesuai waktu mulai. */
  list(): readonly AgentTask[] {
    return [...this.#tasks.values()].sort((a, b) => a.startedAt - b.startedAt);
  }

  taskOf(agent: string): AgentTask | undefined {
    return this.#tasks.get(agent);
  }

  get size(): number {
    return this.#tasks.size;
  }
}
