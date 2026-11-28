import { appendFileSync, mkdirSync } from "node:fs";
import { homedir } from "node:os";
import { join } from "node:path";
import type { Logger } from "./agent.ts";

/**
 * セッションごとの JSONL に全イベントを残し、標準出力にも 1 行ずつ出す。
 * at は記録した実時刻で、アプリケーション内の時計とは別。時計の時刻は clockAt に入る
 */
export class FileLogger implements Logger {
  readonly path: string;

  constructor(dir = join(homedir(), ".local", "state", "tsuki", "logs")) {
    mkdirSync(dir, { recursive: true, mode: 0o700 });
    this.path = join(dir, `${new Date().toISOString().replaceAll(":", "-")}.jsonl`);
  }

  log(event: string, data: Record<string, unknown>): void {
    const at = new Date().toISOString();
    const line = JSON.stringify(Object.assign({ at, event }, data, { at }));
    appendFileSync(this.path, `${line}\n`);
    console.log(line);
  }
}
