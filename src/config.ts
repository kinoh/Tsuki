import { readFileSync, renameSync, rmSync, writeFileSync } from "node:fs";
import { randomUUID } from "node:crypto";
import { dirname, resolve } from "node:path";
import type { DesireDynamics } from "./agent.ts";
import { parseDynamics } from "./data.ts";
import type { ModelConfig } from "./openai-models.ts";

export type Config = {
  mode: "active" | "passive";
  host: string;
  seedDir: string;
  dataDir: string | null;
  port: number;
  tickIntervalSeconds: number;
  heartbeatIntervalSeconds: number;
  outputCharsPerSecond: number;
  /** Decisions API のモデル */
  decisionModel: string;
  responseModel: ModelConfig;
  initialBeliefs: string[];
  defaultDesireDynamics: DesireDynamics;
  /** モデルへ毎回渡す B の本文の合計文字数 */
  workingMemoryChars: number;
  recall: { maxBeliefs: number; maxChars: number };
  /** メモリに置くトレースの件数 */
  traceLimit: number;
  traceRetentionDays: number;
  logRetentionDays: number;
};

/** settings は移行済みの設定。省略するとファイルから読む */
export function loadConfig(path: string, settings?: Record<string, unknown>): Config {
  const raw = settings ?? JSON.parse(readFileSync(path, "utf8")) as Record<string, unknown>;
  const fail = (key: string): never => {
    throw new Error(`${path}: "${key}" is missing or invalid`);
  };
  const str = (key: string) => (typeof raw[key] === "string" ? (raw[key] as string) : fail(key));
  const positive = (key: string) =>
    typeof raw[key] === "number" && Number.isFinite(raw[key]) && (raw[key] as number) > 0 ? (raw[key] as number) : fail(key);
  const heartbeatIntervalSeconds = positive("heartbeatIntervalSeconds");
  if (heartbeatIntervalSeconds < 0.001 || heartbeatIntervalSeconds * 1000 > 2 ** 31 - 1) fail("heartbeatIntervalSeconds");
  const strings = (key: string) => {
    const value = raw[key];
    return Array.isArray(value) && value.every((v) => typeof v === "string")
      ? (value as string[])
      : fail(key);
  };
  const model = (key: string): ModelConfig => {
    const value = raw[key] as Record<string, unknown> | undefined;
    if (typeof value?.model !== "string") return fail(key);
    if (value.reasoningEffort !== undefined && typeof value.reasoningEffort !== "string") {
      return fail(key);
    }
    return { model: value.model, reasoningEffort: value.reasoningEffort };
  };
  const count = (value: unknown, key: string) =>
    Number.isSafeInteger(value) && (value as number) > 0 ? (value as number) : fail(key);
  const recall = raw.recall as Record<string, unknown> | undefined;
  if (typeof recall !== "object" || recall === null) fail("recall");
  const directory = (key: string) => {
    const value = str(key);
    return value.trim() ? resolve(dirname(path), value) : fail(key);
  };
  return {
    seedDir: directory("seedDir"),
    dataDir: raw.dataDir === null ? null : directory("dataDir"),
    mode: raw.mode === "active" || raw.mode === "passive" ? raw.mode : fail("mode"),
    host: str("host"),
    port: positive("port"),
    tickIntervalSeconds: positive("tickIntervalSeconds"),
    heartbeatIntervalSeconds,
    outputCharsPerSecond: positive("outputCharsPerSecond"),
    decisionModel: str("decisionModel"),
    responseModel: model("responseModel"),
    initialBeliefs: strings("initialBeliefs"),
    defaultDesireDynamics: parseDynamics(raw.defaultDesireDynamics, path, "defaultDesireDynamics"),
    workingMemoryChars: count(raw.workingMemoryChars, "workingMemoryChars"),
    recall: { maxBeliefs: count(recall!.maxBeliefs, "recall.maxBeliefs"), maxChars: count(recall!.maxChars, "recall.maxChars") },
    traceLimit: count(raw.traceLimit, "traceLimit"),
    traceRetentionDays: count(raw.traceRetentionDays, "traceRetentionDays"),
    logRetentionDays: count(raw.logRetentionDays, "logRetentionDays"),
  };
}

export function saveMode(path: string, mode: Config["mode"]): void {
  const settings = JSON.parse(readFileSync(path, "utf8"));
  settings.mode = mode;
  writeSettings(path, settings);
}

/** 後から加えた設定項目と、その値。根拠は docs/core/spec/realtime-runtime.md */
export const ADDED_SETTINGS = {
  heartbeatIntervalSeconds: 60,
  workingMemoryChars: 24000,
  recall: { maxBeliefs: 20, maxChars: 6000 },
  traceLimit: 200,
  traceRetentionDays: 14,
  logRetentionDays: 30,
} as const;

/**
 * 設定ファイルに無い後付けの項目を、決めた値で書き足す。既にある値は変えない。
 * write: false の事前確認ではファイルを書き換えず、書き足した後の設定を返す。
 */
export function migrateSettings(path: string, write: boolean): { settings: Record<string, unknown>; added: string[] } {
  const settings = JSON.parse(readFileSync(path, "utf8")) as Record<string, unknown>;
  const added = Object.keys(ADDED_SETTINGS).filter((key) => !(key in settings));
  for (const key of added) settings[key] = structuredClone(ADDED_SETTINGS[key as keyof typeof ADDED_SETTINGS]);
  if (write && added.length) writeSettings(path, settings);
  return { settings, added };
}

function writeSettings(path: string, settings: unknown): void {
  const temp = `${path}.${randomUUID()}.tmp`;
  try {
    writeFileSync(temp, JSON.stringify(settings, null, 2) + "\n", { flag: "wx", mode: 0o600, flush: true });
    renameSync(temp, path);
  } finally {
    rmSync(temp, { force: true });
  }
}
