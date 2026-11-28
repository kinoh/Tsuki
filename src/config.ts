import { readFileSync } from "node:fs";
import type { DesireDynamics } from "./agent.ts";
import { parseDynamics } from "./data.ts";
import type { ModelConfig } from "./openai-models.ts";

export type Config = {
  mode: "active" | "passive";
  host: string;
  port: number;
  tickIntervalSeconds: number;
  idleIntentionReviewSeconds: number;
  outputCharsPerSecond: number;
  /** Decisions API のモデル */
  decisionModel: string;
  responseModel: ModelConfig;
  initialBeliefs: string[];
  defaultDesireDynamics: DesireDynamics;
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
  return {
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
  };
}
