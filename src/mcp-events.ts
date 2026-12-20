import { readFileSync } from "node:fs";
import type { Logger } from "./agent.ts";
import { writeJsonFile } from "./config.ts";
import type { McpReading } from "./mcp.ts";

/**
 * 前回から変わった節だけを返す。見出しから次の見出しまでを 1 節とし、表の列名などの文脈ごと渡す。
 * 節が消えただけなら空になる
 */
export function changedSections(previous: string, current: string): string {
  const sections = (text: string) => text.split(/\n(?=#{1,6} )/).map((s) => s.trim()).filter(Boolean);
  const before = new Set(sections(previous));
  return sections(current).filter((section) => !before.has(section)).join("\n\n");
}

/** イベントにするリソースの前回の内容を持ち、変わった分を知らせる。いつ確かめるかは呼び出し側が決める */
export class McpEvents {
  private readonly path: string | null;
  private readonly read: (uri: string, signal: AbortSignal) => Promise<McpReading>;
  private readonly onChange: (change: McpReading) => void;
  private readonly logger: Logger;
  /** 再起動をまたいだ変化も拾えるように保存する */
  private last: Map<string, string>;

  constructor(options: {
    path: string | null;
    read: (uri: string, signal: AbortSignal) => Promise<McpReading>;
    onChange: (change: McpReading) => void;
    logger: Logger;
  }) {
    this.path = options.path;
    this.read = options.read;
    this.onChange = options.onChange;
    this.logger = options.logger;
    this.last = this.load();
  }

  /** イベントから外したリソースの前回の内容を捨てる。選び直したら、そこから数え直す */
  retain(uris: string[]): void {
    const removed = [...this.last.keys()].filter((uri) => !uris.includes(uri));
    if (!removed.length) return;
    for (const uri of removed) this.last.delete(uri);
    this.save();
  }

  async check(uri: string, signal: AbortSignal): Promise<void> {
    let reading: McpReading;
    try {
      reading = await this.read(uri, signal);
    } catch (error) {
      if (!signal.aborted) this.logger.log("mcp_event_check_failed", { uri, message: error instanceof Error ? error.message : String(error) });
      return;
    }
    if (signal.aborted) return;
    const previous = this.last.get(uri);
    if (previous === reading.text) return;
    const text = previous === undefined ? "" : changedSections(previous, reading.text);
    this.logger.log("mcp_event_checked", { uri, result: previous === undefined ? "baseline" : text ? "changed" : "removed_only", chars: text.length });
    if (text) this.onChange({ ...reading, text });
    this.last.set(uri, reading.text);
    this.save();
  }

  private load(): Map<string, string> {
    if (this.path === null) return new Map();
    let contents: string;
    try {
      contents = readFileSync(this.path, "utf8");
    } catch (error) {
      if ((error as NodeJS.ErrnoException).code === "ENOENT") return new Map();
      throw error;
    }
    const value: unknown = JSON.parse(contents);
    if (!value || typeof value !== "object" || Array.isArray(value) || !Object.values(value).every((v) => typeof v === "string")) {
      throw new Error(`${this.path} is invalid`);
    }
    return new Map(Object.entries(value));
  }

  private save(): void {
    if (this.path === null) return;
    try {
      writeJsonFile(this.path, Object.fromEntries(this.last));
    } catch (error) {
      this.logger.log("mcp_event_save_failed", { path: this.path, message: error instanceof Error ? error.message : String(error) });
    }
  }
}
