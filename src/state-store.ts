import { closeSync, fsyncSync, mkdirSync, openSync, readFileSync, renameSync, rmSync, writeFileSync } from "node:fs";
import { randomUUID } from "node:crypto";
import { join } from "node:path";
import type { AgentState, Belief, HistoryEntry, Input, Intention, Logger } from "./agent.ts";
import { parseDynamics, parseSatisfactionConditions } from "./data.ts";
import { parseToolCall, TOOL_NAMES, type ToolName } from "./tools.ts";

/** 初期データとは別の、指定ディレクトリ内の運用状態 */
export class StateStore {
  readonly path: string;
  private readonly directory: string;
  private readonly logger: Logger;

  constructor(directory: string, logger: Logger) {
    this.directory = directory;
    this.path = join(directory, "state.json");
    this.logger = logger;
    mkdirSync(directory, { recursive: true, mode: 0o700 });
  }

  load(loadSeedIntentions: () => Intention[] = () => []): AgentState | undefined {
    let contents: string;
    try {
      contents = readFileSync(this.path, "utf8");
    } catch (error) {
      if ((error as NodeJS.ErrnoException).code === "ENOENT") {
        this.logger.log("state_not_found", { path: this.path, action: "initialize_from_seed" });
        return undefined;
      }
      this.logger.log("state_load_failed", { path: this.path, message: message(error) });
      throw error;
    }
    try {
      const raw = JSON.parse(contents);
      const state = parseState(raw, this.path);
      if (raw.version !== 4) {
        const added = loadSeedIntentions().filter((i) => i.tools.includes("browse_page") && !state.intentions.some((stored) => stored.id === i.id));
        state.intentions.push(...structuredClone(added));
        this.logger.log("state_migrated", {
          path: this.path, fromVersion: raw.version, toVersion: 4, addedIntentionIds: added.map((i) => i.id), lastBeliefChangeAt: state.lastBeliefChangeAt,
        });
      }
      this.logger.log("state_loaded", {
        path: this.path, savedAt: state.savedAt,
        beliefs: state.beliefs.length, desires: state.desires.length, intentions: state.intentions.length,
      });
      return state;
    } catch (error) {
      this.logger.log("state_load_failed", { path: this.path, message: message(error) });
      throw error;
    }
  }

  save(state: AgentState): void {
    const temporary = join(this.directory, `.state-${process.pid}-${randomUUID()}.tmp`);
    try {
      const json = `${JSON.stringify(state, null, 2)}\n`;
      writeFileSync(temporary, json, { flag: "wx", mode: 0o600, flush: true });
      renameSync(temporary, this.path);
      const directory = openSync(this.directory, "r");
      try { fsyncSync(directory); } finally { closeSync(directory); }
      this.logger.log("state_saved", { path: this.path, savedAt: state.savedAt, bytes: Buffer.byteLength(json) });
    } catch (error) {
      this.logger.log("state_save_failed", { path: this.path, message: message(error) });
      try { rmSync(temporary, { force: true }); } catch (cleanupError) {
        this.logger.log("state_cleanup_failed", { path: temporary, message: message(cleanupError) });
      }
      throw error;
    }
  }
}

function message(error: unknown): string {
  return error instanceof Error ? error.message : String(error);
}

function parseState(value: unknown, path: string): AgentState {
  const invalid = (key: string): never => { throw new Error(`${path}: "${key}" is missing or invalid`); };
  const object = (v: unknown, key: string): Record<string, unknown> =>
    typeof v === "object" && v !== null && !Array.isArray(v) ? v as Record<string, unknown> : invalid(key);
  const text = (v: unknown, key: string, empty = false): string =>
    typeof v === "string" && (empty || v.trim() !== "") ? v : invalid(key);
  const list = (v: unknown, key: string): unknown[] => Array.isArray(v) ? v : invalid(key);
  const strings = (v: unknown, key: string) => list(v, key).map((s, i) => text(s, `${key}[${i}]`));
  const number = (v: unknown, key: string): number =>
    typeof v === "number" && Number.isFinite(v) && v >= 0 ? v : invalid(key);
  const nullableNumber = (v: unknown, key: string) => v === null ? null : number(v, key);
  const date = (v: unknown, key: string) => {
    const s = text(v, key);
    return Number.isFinite(Date.parse(s)) ? s : invalid(key);
  };
  const ids = new Set<string>();
  const record = (v: unknown, key: string) => {
    const item = object(v, key);
    const id = text(item.id, `${key}.id`);
    if (ids.has(id)) invalid(`${key}.id (duplicate)`);
    ids.add(id);
    return { item, id, text: text(item.text, `${key}.text`) };
  };
  const raw = object(value, "state");
  if (raw.version !== 1 && raw.version !== 2 && raw.version !== 3 && raw.version !== 4) invalid("version");
  const savedAt = date(raw.savedAt, "savedAt");
  const beliefs = list(raw.beliefs, "beliefs").map((v, i): Belief => {
    const key = `beliefs[${i}]`;
    const { item, id, text: body } = record(v, key);
    if (!["initial", "action", "user", "external"].includes(item.source as string)) invalid(`${key}.source`);
    let metadata: Belief["metadata"];
    if (item.metadata !== undefined) {
      const meta = object(item.metadata, `${key}.metadata`);
      metadata = {
        ...(meta.executionId === undefined ? {} : { executionId: text(meta.executionId, `${key}.metadata.executionId`) }),
        ...(meta.intentionId === undefined ? {} : { intentionId: text(meta.intentionId, `${key}.metadata.intentionId`) }),
      };
    }
    return {
      id, text: body, source: item.source as Belief["source"],
      ...(item.recordedAt === undefined ? {} : { recordedAt: text(item.recordedAt, `${key}.recordedAt`) }),
      ...(item.keys === undefined ? {} : { keys: strings(item.keys, `${key}.keys`) }),
      ...(metadata === undefined ? {} : { metadata }),
    };
  });
  const desires = list(raw.desires, "desires").map((v, i) => {
    const key = `desires[${i}]`;
    const { item, id, text: body } = record(v, key);
    const level = number(item.level, `${key}.level`);
    if (level > 1) invalid(`${key}.level`);
    return {
      id, text: body, ...parseDynamics(item, path, key), level,
      updatedAt: number(item.updatedAt, `${key}.updatedAt`),
      ...(item.activatedBy === undefined ? {} : { activatedBy: strings(item.activatedBy, `${key}.activatedBy`) }),
      ...(item.satisfiedBy === undefined ? {} : { satisfiedBy: parseSatisfactionConditions(item.satisfiedBy, path, `${key}.satisfiedBy`) }),
    };
  });
  const intentions = list(raw.intentions, "intentions").map((v, i): Intention => {
    const key = `intentions[${i}]`;
    const { item, id, text: body } = record(v, key);
    if (item.means !== "speech" && item.means !== "research") invalid(`${key}.means`);
    const tools = strings(item.tools, `${key}.tools`);
    if (!tools.length || new Set(tools).size !== tools.length || tools.some((tool) => !TOOL_NAMES.includes(tool as ToolName))) invalid(`${key}.tools`);
    const modes = list(item.modes, `${key}.modes`).map((v, j) => {
      const at = `${key}.modes[${j}]`;
      const mode = object(v, at);
      return { value: text(mode.value, `${at}.value`), when: text(mode.when, `${at}.when`) };
    });
    return { id, text: body, means: item.means as Intention["means"], tools: tools as ToolName[], modes };
  });
  const activeIntentionId = raw.activeIntentionId === null ? null : text(raw.activeIntentionId, "activeIntentionId");
  if (activeIntentionId !== null && !intentions.some((i) => i.id === activeIntentionId)) invalid("activeIntentionId");
  const input = (v: unknown, key: string): Input => {
    const item = object(v, key);
    if (item.type === "belief_update") return { type: item.type };
    if (item.type === "user_message") return { type: item.type, text: text(item.text, `${key}.text`) };
    if (item.type !== "tick") return invalid(`${key}.type`);
    return {
      type: item.type, secondsSinceStart: number(item.secondsSinceStart, `${key}.secondsSinceStart`),
      secondsSinceUserInput: nullableNumber(item.secondsSinceUserInput, `${key}.secondsSinceUserInput`),
      secondsSinceAgentOutput: nullableNumber(item.secondsSinceAgentOutput, `${key}.secondsSinceAgentOutput`),
      ...(item.idleReviewAfterSeconds === undefined ? {} : {
        idleReviewAfterSeconds: number(item.idleReviewAfterSeconds, `${key}.idleReviewAfterSeconds`),
      }),
    };
  };
  const executionIds = new Set<string>();
  const history = list(raw.history, "history").map((v, i): HistoryEntry => {
    const key = `history[${i}]`;
    const item = object(v, key);
    const at = date(item.at, `${key}.at`);
    if (item.type === "user_input") return { type: item.type, at, text: text(item.text, `${key}.text`) };
    if (item.type !== "intention") invalid(`${key}.type`);
    const id = text(item.id, `${key}.id`);
    if (executionIds.has(id)) invalid(`${key}.id (duplicate)`);
    executionIds.add(id);
    const intentionId = text(item.intentionId, `${key}.intentionId`);
    const intention = intentions.find((i) => i.id === intentionId);
    if (!intention) return invalid(`${key}.intentionId`);
    if (!["running", "completed", "interrupted", "failed"].includes(item.status as string)) invalid(`${key}.status`);
    const endedAt = item.endedAt === null ? null : date(item.endedAt, `${key}.endedAt`);
    if ((item.status === "running") !== (endedAt === null)) invalid(`${key}.endedAt`);
    const callData = item.call === null ? null : object(item.call, `${key}.call`);
    const call = callData === null ? null : parseToolCall(text(callData.name, `${key}.call.name`), callData.arguments);
    if (call && !intention.tools.includes(call.name)) invalid(`${key}.call`);
    return {
      type: "intention", id, intentionId, at, endedAt, call,
      status: item.status as "running" | "completed" | "interrupted" | "failed",
      trigger: input(item.trigger, `${key}.trigger`), output: text(item.output, `${key}.output`, true),
    };
  });
  const lastUserInputAt = nullableNumber(raw.lastUserInputAt, "lastUserInputAt");
  const lastAgentOutputAt = nullableNumber(raw.lastAgentOutputAt, "lastAgentOutputAt");
  // v1 では発話中の追記と確定を別々に記録していない。復元できる最新の観測時刻を使う。
  function legacyBeliefChangeAt(): number {
    let latest = Math.max(lastUserInputAt ?? -Infinity, lastAgentOutputAt ?? -Infinity);
    for (const belief of beliefs) {
      if (belief.source !== "initial" && belief.recordedAt && Number.isFinite(Date.parse(belief.recordedAt))) {
        latest = Math.max(latest, Date.parse(belief.recordedAt));
      }
    }
    for (const entry of history) {
      if (entry.type === "intention" && entry.endedAt) latest = Math.max(latest, Date.parse(entry.endedAt));
    }
    return Number.isFinite(latest) ? latest : Date.parse(savedAt);
  }
  return {
    version: 4, lastReviewAt: Number(raw.version) >= 3 ? number(raw.lastReviewAt, "lastReviewAt") : Date.parse(savedAt), savedAt, beliefs, desires, intentions, activeIntentionId, history, lastUserInputAt, lastAgentOutputAt,
    lastBeliefChangeAt: raw.version === 1 ? legacyBeliefChangeAt() : number(raw.lastBeliefChangeAt, "lastBeliefChangeAt"),
  };
}
