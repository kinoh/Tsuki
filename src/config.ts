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
  idleIntentionReviewSeconds: number;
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
  /** FCM のサービスアカウント鍵。null なら通知を送らない */
  pushServiceAccountFile: string | null;
};

export function loadConfig(path: string): Config {
  const raw = JSON.parse(readFileSync(path, "utf8")) as Record<string, unknown>;
  const fail = (key: string): never => {
    throw new Error(`${path}: "${key}" is missing or invalid`);
  };
  const str = (key: string) => (typeof raw[key] === "string" ? (raw[key] as string) : fail(key));
  const positive = (key: string) =>
    typeof raw[key] === "number" && (raw[key] as number) > 0 ? (raw[key] as number) : fail(key);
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
    idleIntentionReviewSeconds: positive("idleIntentionReviewSeconds"),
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
    pushServiceAccountFile: raw.pushServiceAccountFile === null ? null : directory("pushServiceAccountFile"),
  };
}

export function saveMode(path: string, mode: Config["mode"]): void {
  const settings = JSON.parse(readFileSync(path, "utf8"));
  settings.mode = mode;
  const temp = `${path}.${randomUUID()}.tmp`;
  try {
    writeFileSync(temp, JSON.stringify(settings, null, 2) + "\n", { flag: "wx", mode: 0o600, flush: true });
    renameSync(temp, path);
  } finally {
    rmSync(temp, { force: true });
  }
}
