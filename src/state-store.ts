import { closeSync, fsyncSync, mkdirSync, openSync, readFileSync, renameSync, rmSync, writeFileSync } from "node:fs";
import { open, readdir, readFile, rename, rm, writeFile } from "node:fs/promises";
import { randomUUID } from "node:crypto";
import { join } from "node:path";
import { INTENTION_MEANS, StateSaveError, trimHistory, type AgentState, type Belief, type HistoryEntry, type Input, type Intention, type Logger } from "./agent.ts";
import { parseDynamics, parseSatisfactionConditions } from "./data.ts";
import { parseToolCall, TOOL_NAMES, type ToolName } from "./tools.ts";

export const STATE_VERSION = 5;

/** Agent が要求する書き込み。呼び出しはすべて非同期で、要求の順に永続化する */
export interface AgentStore {
  /** state 全体の保存を要求する。throttled は最後の保存から throttleMs 以上空ける */
  requestSave(mode: "now" | "throttled"): void;
  /** 確定した履歴をジャーナルへ追記する */
  appendHistory(entry: HistoryEntry): void;
  /** 作業記憶から外れた B を長期記憶へ追記する */
  archiveBeliefs(beliefs: Belief[]): void;
  /** 要求済みの書き込みがすべて永続化されるまで待つ。失敗していれば StateSaveError で拒否する */
  flush(): Promise<void>;
}

export type LoadedState = { state: AgentState; archive: Belief[] };

type Pending = { kind: "history"; entry: HistoryEntry } | { kind: "archive"; beliefs: Belief[] };

/**
 * 初期データとは別の、指定ディレクトリ内の運用状態。
 * state.json は作業記憶と直近の履歴だけを持ち、会話の量で大きくならない。
 * 確定した履歴は journal/、作業記憶から外れた B は archive.jsonl へ追記する。
 */
export class StateStore implements AgentStore {
  readonly path: string;
  readonly archivePath: string;
  readonly journalDirectory: string;
  private readonly directory: string;
  private readonly logger: Logger;
  private readonly throttleMs: number;
  private getState: (() => AgentState) | null = null;
  private onFatal: (error: StateSaveError) => void = () => {};
  private pending: Pending[] = [];
  private dirty: "now" | "throttled" | null = null;
  private lastSavedAt = 0;
  private worker: Promise<void> | null = null;
  private timer: NodeJS.Timeout | null = null;
  private failure: StateSaveError | null = null;
  /** 要求の通し番号と、永続化済みの番号 */
  private requested = 0;
  private persisted = 0;
  private waiters: { target: number; resolve: () => void; reject: (error: unknown) => void }[] = [];

  constructor(directory: string, logger: Logger, options: { throttleMs?: number } = {}) {
    this.directory = directory;
    this.path = join(directory, "state.json");
    this.archivePath = join(directory, "archive.jsonl");
    this.journalDirectory = join(directory, "journal");
    this.logger = logger;
    this.throttleMs = options.throttleMs ?? 1000;
    mkdirSync(directory, { recursive: true, mode: 0o700 });
    mkdirSync(this.journalDirectory, { recursive: true, mode: 0o700 });
  }

  /**
   * 保存済みの状態を読む。旧形式は移行し、移行結果をその場で保存してから返す。
   * write: false の事前確認では、どのファイルも書き換えない。
   */
  load(loadSeedIntentions: () => Intention[] = () => [], options: { write?: boolean } = {}): LoadedState | undefined {
    const write = options.write ?? true;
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
    let state: AgentState;
    let archive: Belief[];
    let migratedHistory: HistoryEntry[] = [];
    let fromVersion: number;
    try {
      const raw = JSON.parse(contents);
      state = parseState(raw, this.path);
      fromVersion = raw.version;
      if (fromVersion < 4) {
        const added = loadSeedIntentions().filter((i) => i.tools.includes("browse_page") && !state.intentions.some((stored) => stored.id === i.id));
        state.intentions.push(...structuredClone(added));
        this.logger.log("state_migrated", {
          path: this.path, fromVersion, toVersion: 4, addedIntentionIds: added.map((i) => i.id), lastBeliefChangeAt: state.lastBeliefChangeAt,
        });
      }
      if (fromVersion < 5) {
        const added = loadSeedIntentions().filter((i) => i.tools.includes("recall") && !state.intentions.some((stored) => stored.id === i.id));
        state.intentions.push(...structuredClone(added));
        // 全履歴を持つ旧形式は、確定した履歴をジャーナルへ移し、直近だけを残す。
        migratedHistory = state.history.filter((entry) => entry.type === "user_input" || entry.status !== "running");
        state.history = trimHistory(state.history);
        this.logger.log("state_migrated", {
          path: this.path, fromVersion, toVersion: 5, addedIntentionIds: added.map((i) => i.id),
          journaledEntries: migratedHistory.length, keptEntries: state.history.length,
        });
      }
      archive = this.readArchive();
      this.logger.log("state_loaded", {
        path: this.path, savedAt: state.savedAt,
        beliefs: state.beliefs.length, archivedBeliefs: archive.length, desires: state.desires.length, intentions: state.intentions.length,
      });
    } catch (error) {
      this.logger.log("state_load_failed", { path: this.path, message: message(error) });
      throw error;
    }
    if (write && fromVersion < STATE_VERSION) {
      // ジャーナルへの移行は読み取り側で重複を除くため、途中で止まっても再実行できる。
      for (const entry of migratedHistory) this.appendLineSync(this.journalPath(entry), { entry });
      this.writeStateSync(state);
    }
    return { state, archive };
  }

  /** 保存する状態の出どころと、書き込みに失敗したときの通知先を結び付ける */
  bind(getState: () => AgentState, onFatal: (error: StateSaveError) => void): void {
    this.getState = getState;
    this.onFatal = onFatal;
  }

  requestSave(mode: "now" | "throttled"): void {
    if (this.failure) return;
    this.requested++;
    this.dirty = this.dirty === "now" || mode === "now" ? "now" : "throttled";
    this.schedule();
  }

  appendHistory(entry: HistoryEntry): void {
    if (this.failure) return;
    this.requested++;
    this.pending.push({ kind: "history", entry: structuredClone(entry) });
    this.schedule();
  }

  archiveBeliefs(beliefs: Belief[]): void {
    if (this.failure || !beliefs.length) return;
    this.requested++;
    this.pending.push({ kind: "archive", beliefs: structuredClone(beliefs) });
    this.schedule();
  }

  /** この呼び出しまでに要求した書き込みが永続化されるまで待つ。後から続く要求は待たない */
  flush(): Promise<void> {
    if (this.failure) return Promise.reject(this.failure);
    const target = this.requested;
    if (this.persisted >= target) return Promise.resolve();
    // 追記だけの要求も、状態を書いた時点で永続化済みとして数える。
    this.dirty = "now";
    const { promise, resolve, reject } = Promise.withResolvers<void>();
    this.waiters.push({ target, resolve, reject });
    this.schedule();
    return promise;
  }

  /** 新しい順に、before より前の履歴を limit 件まで返す。返す配列は古い順 */
  async readHistory(before: string | null, limit: number): Promise<HistoryEntry[]> {
    const files = (await readdir(this.journalDirectory)).filter((name) => /^\d{4}-\d{2}\.jsonl$/.test(name)).sort().reverse();
    const found = new Map<string, HistoryEntry>();
    for (const name of files) {
      const path = join(this.journalDirectory, name);
      for (const { entry } of parseLines(await readFile(path, "utf8"), path, this.logger, (value, key) => ({ entry: parseHistoryEntry(value.entry, `${key}.entry`, path) }))) {
        if (before !== null && entry.at >= before) continue;
        found.set(historyKey(entry), entry);
      }
      // 月ごとのファイルを新しい順に読むため、ここで足りれば古い月に新しい記録は無い。
      if (found.size >= limit) break;
    }
    return [...found.values()].sort((a, b) => a.at.localeCompare(b.at)).slice(-limit);
  }

  private journalPath(entry: HistoryEntry): string {
    return join(this.journalDirectory, `${entry.at.slice(0, 7)}.jsonl`);
  }

  private readArchive(): Belief[] {
    let contents: string;
    try {
      contents = readFileSync(this.archivePath, "utf8");
    } catch (error) {
      if ((error as NodeJS.ErrnoException).code === "ENOENT") return [];
      throw error;
    }
    const beliefs = new Map<string, Belief>();
    for (const { belief } of parseLines(contents, this.archivePath, this.logger, (value, key) => ({ belief: parseBelief(value.belief, `${key}.belief`, this.archivePath) }))) {
      // 作業記憶との往復で同じ B が複数回追記される。最後の記録が最新。
      beliefs.delete(belief.id);
      beliefs.set(belief.id, belief);
    }
    return [...beliefs.values()];
  }

  private schedule(): void {
    if (this.worker || (!this.pending.length && this.dirty === null)) return;
    if (!this.pending.length && this.dirty === "throttled") {
      const wait = this.lastSavedAt + this.throttleMs - Date.now();
      if (wait > 0) {
        this.timer ??= setTimeout(() => { this.timer = null; this.schedule(); }, wait);
        return;
      }
    }
    if (this.timer) { clearTimeout(this.timer); this.timer = null; }
    // 要求した処理が同期的に終わってから書く。Agent の構築中に状態を読まない。
    this.worker = Promise.resolve().then(() => this.work()).then(() => {
      this.worker = null;
      this.schedule();
    }, (error: unknown) => {
      this.worker = null;
      this.fail(error);
    });
  }

  private async work(): Promise<void> {
    // state が除いた B・履歴は、state を書く前に必ず追記済みにする。
    while (this.pending.length) {
      const batch = this.pending;
      this.pending = [];
      const lines = new Map<string, string[]>();
      const add = (path: string, record: unknown) => {
        if (!lines.has(path)) lines.set(path, []);
        lines.get(path)!.push(JSON.stringify(record));
      };
      for (const item of batch) {
        if (item.kind === "history") add(this.journalPath(item.entry), { entry: item.entry });
        else for (const belief of item.beliefs) add(this.archivePath, { belief });
      }
      for (const [path, records] of lines) await appendDurably(path, `${records.join("\n")}\n`);
      this.logger.log("store_appended", { files: [...lines].map(([path, records]) => ({ path, records: records.length })) });
    }
    if (this.dirty === null) return;
    if (!this.getState) throw new Error("state store is not bound to an agent");
    this.dirty = null;
    // 追記待ちが無いことを確かめた直後に、同期的に状態を取り出す。ここまでの要求はすべてこの状態に含まれる。
    const covered = this.requested;
    const state = this.getState();
    await this.writeState(state);
    this.persisted = covered;
    const waiters = this.waiters;
    this.waiters = waiters.filter((waiter) => waiter.target > covered);
    for (const waiter of waiters) if (waiter.target <= covered) waiter.resolve();
  }

  private fail(error: unknown): void {
    this.failure = new StateSaveError("failed to persist agent state", { cause: error });
    if (this.timer) { clearTimeout(this.timer); this.timer = null; }
    const waiters = this.waiters;
    this.waiters = [];
    for (const waiter of waiters) waiter.reject(this.failure);
    this.onFatal(this.failure);
  }

  private async writeState(state: AgentState): Promise<void> {
    const temporary = join(this.directory, `.state-${process.pid}-${randomUUID()}.tmp`);
    try {
      const json = `${JSON.stringify(state, null, 2)}\n`;
      await writeFile(temporary, json, { flag: "wx", mode: 0o600, flush: true });
      await rename(temporary, this.path);
      await syncDirectory(this.directory);
      this.lastSavedAt = Date.now();
      this.logger.log("state_saved", { path: this.path, savedAt: state.savedAt, bytes: Buffer.byteLength(json) });
    } catch (error) {
      this.logger.log("state_save_failed", { path: this.path, message: message(error) });
      await rm(temporary, { force: true }).catch((cleanupError: unknown) => {
        this.logger.log("state_cleanup_failed", { path: temporary, message: message(cleanupError) });
      });
      throw error;
    }
  }

  private writeStateSync(state: AgentState): void {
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

  private appendLineSync(path: string, record: unknown): void {
    const fd = openSync(path, "a", 0o600);
    try {
      writeFileSync(fd, `${JSON.stringify(record)}\n`);
      fsyncSync(fd);
    } finally {
      closeSync(fd);
    }
  }
}

/** dataDir を使わない検証用。履歴と長期記憶はプロセスの中だけに置く */
export class MemoryStore implements AgentStore {
  private readonly journal: HistoryEntry[] = [];
  requestSave(): void {}
  appendHistory(entry: HistoryEntry): void { this.journal.push(structuredClone(entry)); }
  archiveBeliefs(): void {}
  flush(): Promise<void> { return Promise.resolve(); }
  async readHistory(before: string | null, limit: number): Promise<HistoryEntry[]> {
    const found = new Map<string, HistoryEntry>();
    for (const entry of this.journal) if (before === null || entry.at < before) found.set(historyKey(entry), entry);
    return structuredClone([...found.values()].sort((a, b) => a.at.localeCompare(b.at)).slice(-limit));
  }
}

function historyKey(entry: HistoryEntry): string {
  return entry.type === "intention" ? `intention:${entry.id}` : `user_input:${entry.at}:${entry.text}`;
}

async function appendDurably(path: string, text: string): Promise<void> {
  const handle = await open(path, "a", 0o600);
  try {
    await handle.writeFile(text);
    await handle.sync();
  } finally {
    await handle.close();
  }
}

async function syncDirectory(path: string): Promise<void> {
  const handle = await open(path, "r");
  try { await handle.sync(); } finally { await handle.close(); }
}

/**
 * 追記ファイルを 1 行ずつ検証する。改行で終わらない末尾は書き込み途中で止まった行で、
 * それより後の書き込みは行われていないため、記録して読み飛ばす。
 */
function parseLines<T>(contents: string, path: string, logger: Logger, parse: (value: Record<string, unknown>, key: string) => T): T[] {
  const lines = contents.split("\n");
  const tail = lines.pop()!;
  if (tail !== "") logger.log("append_tail_discarded", { path, bytes: Buffer.byteLength(tail) });
  return lines.map((line, index) => {
    const key = `line ${index + 1}`;
    const value = JSON.parse(line);
    if (typeof value !== "object" || value === null || Array.isArray(value)) throw new Error(`${path}: ${key} is invalid`);
    return parse(value, key);
  });
}

function message(error: unknown): string {
  return error instanceof Error ? error.message : String(error);
}

function validators(path: string) {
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
  return { invalid, object, text, list, strings, number, nullableNumber, date };
}

export function parseBelief(value: unknown, key: string, path: string): Belief {
  const { invalid, object, text, strings } = validators(path);
  const item = object(value, key);
  const id = text(item.id, `${key}.id`);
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
    id, text: text(item.text, `${key}.text`), source: item.source as Belief["source"],
    ...(item.recordedAt === undefined ? {} : { recordedAt: text(item.recordedAt, `${key}.recordedAt`) }),
    ...(item.keys === undefined ? {} : { keys: strings(item.keys, `${key}.keys`) }),
    ...(metadata === undefined ? {} : { metadata }),
  };
}

function parseInput(value: unknown, key: string, path: string): Input {
  const { invalid, object, text, number, nullableNumber, strings } = validators(path);
  const item = object(value, key);
  if (item.type === "belief_update") return { type: item.type };
  if (item.type === "user_message") {
    const images = item.images === undefined ? undefined : strings(item.images, `${key}.images`);
    return { type: item.type, text: text(item.text, `${key}.text`, images !== undefined), ...(images ? { images } : {}) };
  }
  if (item.type !== "tick") return invalid(`${key}.type`);
  return {
    type: item.type, secondsSinceStart: number(item.secondsSinceStart, `${key}.secondsSinceStart`),
    secondsSinceUserInput: nullableNumber(item.secondsSinceUserInput, `${key}.secondsSinceUserInput`),
    secondsSinceAgentOutput: nullableNumber(item.secondsSinceAgentOutput, `${key}.secondsSinceAgentOutput`),
    ...(item.idleReviewAfterSeconds === undefined ? {} : {
      idleReviewAfterSeconds: number(item.idleReviewAfterSeconds, `${key}.idleReviewAfterSeconds`),
    }),
  };
}

export function parseHistoryEntry(value: unknown, key: string, path: string): HistoryEntry {
  const { invalid, object, text, date, strings } = validators(path);
  const item = object(value, key);
  const at = date(item.at, `${key}.at`);
  if (item.type === "user_input") {
    const images = item.images === undefined ? undefined : strings(item.images, `${key}.images`);
    if (images && !images.length) invalid(`${key}.images`);
    return { type: item.type, at, text: text(item.text, `${key}.text`, images !== undefined), ...(images ? { images } : {}) };
  }
  if (item.type !== "intention") return invalid(`${key}.type`);
  if (!["running", "completed", "interrupted", "failed"].includes(item.status as string)) invalid(`${key}.status`);
  const endedAt = item.endedAt === null ? null : date(item.endedAt, `${key}.endedAt`);
  if ((item.status === "running") !== (endedAt === null)) invalid(`${key}.endedAt`);
  const callData = item.call === null ? null : object(item.call, `${key}.call`);
  const call = callData === null ? null : parseToolCall(text(callData.name, `${key}.call.name`), callData.arguments);
  return {
    type: "intention", id: text(item.id, `${key}.id`), intentionId: text(item.intentionId, `${key}.intentionId`), at, endedAt, call,
    status: item.status as "running" | "completed" | "interrupted" | "failed",
    trigger: parseInput(item.trigger, `${key}.trigger`, path), output: text(item.output, `${key}.output`, true),
  };
}

function parseState(value: unknown, path: string): AgentState {
  const { invalid, object, text, list, strings, number, nullableNumber, date } = validators(path);
  const ids = new Set<string>();
  const record = (v: unknown, key: string) => {
    const item = object(v, key);
    const id = text(item.id, `${key}.id`);
    if (ids.has(id)) invalid(`${key}.id (duplicate)`);
    ids.add(id);
    return { item, id, text: text(item.text, `${key}.text`) };
  };
  const raw = object(value, "state");
  if (![1, 2, 3, 4, STATE_VERSION].includes(raw.version as number)) invalid("version");
  const savedAt = date(raw.savedAt, "savedAt");
  const beliefs = list(raw.beliefs, "beliefs").map((v, i): Belief => {
    const key = `beliefs[${i}]`;
    record(v, key);
    return parseBelief(v, key, path);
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
    if (!INTENTION_MEANS.includes(item.means as Intention["means"])) invalid(`${key}.means`);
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
  const executionIds = new Set<string>();
  const history = list(raw.history, "history").map((v, i): HistoryEntry => {
    const key = `history[${i}]`;
    const entry = parseHistoryEntry(v, key, path);
    if (entry.type === "user_input") return entry;
    if (executionIds.has(entry.id)) invalid(`${key}.id (duplicate)`);
    executionIds.add(entry.id);
    const intention = intentions.find((i) => i.id === entry.intentionId);
    if (!intention) return invalid(`${key}.intentionId`);
    if (entry.call && !intention.tools.includes(entry.call.name)) invalid(`${key}.call`);
    return entry;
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
    version: STATE_VERSION, lastReviewAt: Number(raw.version) >= 3 ? number(raw.lastReviewAt, "lastReviewAt") : Date.parse(savedAt), savedAt, beliefs, desires, intentions, activeIntentionId, history, lastUserInputAt, lastAgentOutputAt,
    lastBeliefChangeAt: raw.version === 1 ? legacyBeliefChangeAt() : number(raw.lastBeliefChangeAt, "lastBeliefChangeAt"),
  };
}
