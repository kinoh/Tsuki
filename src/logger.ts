import { appendFileSync, mkdirSync, readdirSync, rmSync } from "node:fs";
import { homedir } from "node:os";
import { join } from "node:path";
import type { Logger } from "./agent.ts";

const DAY_MS = 24 * 60 * 60 * 1000;

/**
 * 全イベントを JSONL に残し、標準出力にも 1 行ずつ出す。
 * ファイルはセッションの開始時と日付（UTC）が変わるたびに新しくし、保持期間を過ぎたファイルを消す。
 * at は記録した実時刻で、アプリケーション内の時計とは別。時計の時刻は clockAt に入る
 */
export class FileLogger implements Logger {
  path: string;
  private readonly directory: string;
  private readonly retentionDays: number | null;
  private day: string;

  /** retentionDays が null なら古いファイルを消さない */
  constructor(dir = join(homedir(), ".local", "state", "tsuki", "logs"), retentionDays: number | null = null) {
    if (retentionDays !== null && (!Number.isSafeInteger(retentionDays) || retentionDays <= 0)) {
      throw new Error(`logRetentionDays must be a positive integer: ${retentionDays}`);
    }
    mkdirSync(dir, { recursive: true, mode: 0o700 });
    this.directory = dir;
    this.retentionDays = retentionDays;
    const now = new Date();
    this.day = now.toISOString().slice(0, 10);
    this.path = this.fileFor(now);
    this.prune(now);
  }

  log(event: string, data: Record<string, unknown>): void {
    const now = new Date();
    const day = now.toISOString().slice(0, 10);
    if (day !== this.day) {
      const previous = this.path;
      this.day = day;
      this.path = this.fileFor(now);
      this.write(now, "log_rotated", { previous });
      this.prune(now);
    }
    this.write(now, event, data);
  }

  private write(now: Date, event: string, data: Record<string, unknown>): void {
    const at = now.toISOString();
    const line = JSON.stringify(Object.assign({ at, event }, data, { at }));
    appendFileSync(this.path, `${line}\n`);
    console.log(line);
  }

  private fileFor(now: Date): string {
    return join(this.directory, `${now.toISOString().replaceAll(":", "-")}.jsonl`);
  }

  /** ファイル名の日付で判定する。保持期間内のファイルと、名前の形式が違うファイルは残す */
  private prune(now: Date): void {
    if (this.retentionDays === null) return;
    const oldest = new Date(now.getTime() - this.retentionDays * DAY_MS).toISOString().slice(0, 10);
    const removed: string[] = [];
    for (const name of readdirSync(this.directory)) {
      const day = name.match(/^(\d{4}-\d{2}-\d{2})T.*\.jsonl$/)?.[1];
      if (!day || day >= oldest) continue;
      rmSync(join(this.directory, name), { force: true });
      removed.push(name);
    }
    if (removed.length) this.write(now, "logs_pruned", { directory: this.directory, files: removed, retentionDays: this.retentionDays });
  }
}
