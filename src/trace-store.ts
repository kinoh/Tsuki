import { mkdirSync } from "node:fs";
import { mkdir, readdir, readFile, rm, writeFile } from "node:fs/promises";
import { join } from "node:path";
import type { InternalTrace, Logger } from "./agent.ts";

const DAY_MS = 24 * 60 * 60 * 1000;

/**
 * 確定したトレースを日ごとのディレクトリへ 1 件 1 ファイルで残し、保持期間を過ぎた日を消す。
 * トレースは観測用の記録で、書けなくても会話は止めない。失敗は必ずログに残す。
 */
export class TraceStore {
  readonly directory: string;
  private readonly retentionDays: number;
  private readonly logger: Logger;
  private writes: Promise<void> = Promise.resolve();

  constructor(directory: string, retentionDays: number, logger: Logger) {
    if (!Number.isSafeInteger(retentionDays) || retentionDays <= 0) throw new Error(`traceRetentionDays must be a positive integer: ${retentionDays}`);
    this.directory = directory;
    this.retentionDays = retentionDays;
    this.logger = logger;
    mkdirSync(directory, { recursive: true, mode: 0o700 });
  }

  write(trace: InternalTrace): void {
    const day = join(this.directory, trace.at.slice(0, 10));
    const path = join(day, `${trace.id}.json`);
    this.writes = this.writes.then(async () => {
      await mkdir(day, { recursive: true, mode: 0o700 });
      await writeFile(path, JSON.stringify(trace), { mode: 0o600 });
    }).catch((error: unknown) => {
      this.logger.log("trace_write_failed", { path, message: message(error) });
    });
  }

  /** 保持期間内の日を新しい順に探す */
  async read(id: string): Promise<InternalTrace | undefined> {
    for (const day of await this.days()) {
      try {
        return JSON.parse(await readFile(join(this.directory, day, `${id}.json`), "utf8")) as InternalTrace;
      } catch (error) {
        if ((error as NodeJS.ErrnoException).code !== "ENOENT") throw error;
      }
    }
    return undefined;
  }

  async prune(now: number): Promise<void> {
    const oldest = new Date(now - this.retentionDays * DAY_MS).toISOString().slice(0, 10);
    const expired = (await this.days()).filter((day) => day < oldest);
    for (const day of expired) await rm(join(this.directory, day), { recursive: true, force: true });
    if (expired.length) this.logger.log("traces_pruned", { directory: this.directory, days: expired, retentionDays: this.retentionDays });
  }

  flush(): Promise<void> {
    return this.writes;
  }

  private async days(): Promise<string[]> {
    return (await readdir(this.directory)).filter((name) => /^\d{4}-\d{2}-\d{2}$/.test(name)).sort().reverse();
  }
}

function message(error: unknown): string {
  return error instanceof Error ? error.message : String(error);
}
