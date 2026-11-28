import { readFileSync } from "node:fs";
import { TOOL_NAMES, type ToolName } from "./tools.ts";
import type { Belief, DesireConfig, DesireDynamics, Intention, Logger, SatisfactionCondition } from "./agent.ts";

export type Persona = {
  personality: string;
  subject: string;
  counterpart: string;
};

export type AgentData = {
  persona: Persona;
  beliefs: Omit<Belief, "source">[];
  desires: DesireConfig[];
  intentions: Intention[];
};

function invalid(path: string, key: string): never {
  throw new Error(`${path}: "${key}" is missing or invalid`);
}

function object(value: unknown, path: string, key: string): Record<string, unknown> {
  if (typeof value !== "object" || value === null || Array.isArray(value)) return invalid(path, key);
  return value as Record<string, unknown>;
}

function str(value: unknown, path: string, key: string): string {
  return typeof value === "string" && value.trim() !== "" ? value : invalid(path, key);
}

function list(value: unknown, path: string, key: string): unknown[] {
  return Array.isArray(value) ? value : invalid(path, key);
}

function strings(value: unknown, path: string, key: string): string[] {
  return list(value, path, key).map((v, i) => str(v, path, `${key}[${i}]`));
}

export function parseSatisfactionConditions(value: unknown, path: string, key: string): SatisfactionCondition[] {
  const conditions = list(value, path, key).map((v, i) => {
    const at = `${key}[${i}]`;
    if (typeof v === "string") return str(v, path, at);
    const raw = object(v, path, at);
    const when = str(raw.when, path, `${at}.when`);
    const amount = raw.amount;
    if (typeof amount !== "number" || !Number.isFinite(amount) || amount < 0 || amount > 1) return invalid(path, `${at}.amount`);
    return { when, amount };
  });
  // 個別判定では Decisions API の最大 255 択のうち 2 択を induced と none に使う。
  if (conditions.length > 253 && conditions.some((c) => typeof c !== "string")) return invalid(path, `${key} (maximum 253 conditions)`);
  return conditions;
}

export function parseDynamics(value: unknown, path: string, key: string): DesireDynamics {
  const raw = object(value, path, key);
  const number = (field: string, unit: boolean): number => {
    const v = raw[field];
    if (typeof v !== "number" || !Number.isFinite(v) || (unit ? v < 0 || v > 1 : v <= 0)) {
      return invalid(path, `${key}.${field}`);
    }
    return v;
  };
  return {
    baseline: number("baseline", true),
    returnSeconds: number("returnSeconds", false),
    tickThreshold: number("tickThreshold", true),
    satisfyAmount: number("satisfyAmount", true),
    induceAmount: number("induceAmount", true),
  };
}

export function loadAgentData(options: {
  personalityPath: string;
  statePath: string;
  defaultDesireDynamics: DesireDynamics;
  logger: Logger;
}): AgentData {
  const { personalityPath, statePath: path, defaultDesireDynamics, logger } = options;
  const personality = str(readFileSync(personalityPath, "utf8"), personalityPath, "personality");
  const raw = object(JSON.parse(readFileSync(path, "utf8")), path, "state");
  if (raw.version !== 2) invalid(path, "version");
  const subject = str(raw.subject, path, "subject");
  const counterpart = str(raw.counterpart, path, "counterpart");
  const ids = new Set<string>();
  const record = (value: unknown, key: string) => {
    const item = object(value, path, key);
    const id = str(item.id, path, `${key}.id`);
    if (ids.has(id)) invalid(path, `${key}.id (duplicate)`);
    ids.add(id);
    return { item, id, text: str(item.text, path, `${key}.text`) };
  };
  const beliefs = list(raw.beliefs, path, "beliefs").map((value, i) => {
    const key = `beliefs[${i}]`;
    const { item, id, text } = record(value, key);
    return {
      id, text,
      recordedAt: str(item.recordedAt, path, `${key}.recordedAt`),
      keys: strings(item.keys, path, `${key}.keys`),
    };
  });
  const defaultedDesireIds: string[] = [];
  const desires = list(raw.desires, path, "desires").map((value, i) => {
    const key = `desires[${i}]`;
    const { item, id, text } = record(value, key);
    if (item.dynamics === null) defaultedDesireIds.push(id);
    const dynamics = parseDynamics(
      item.dynamics === null ? defaultDesireDynamics : item.dynamics, path, `${key}.dynamics`,
    );
    return {
      id, text, ...dynamics,
      activatedBy: strings(item.activatedBy, path, `${key}.activatedBy`),
      satisfiedBy: parseSatisfactionConditions(item.satisfiedBy, path, `${key}.satisfiedBy`),
    };
  });
  const intentions = list(raw.intentions, path, "intentions").map((value, i): Intention => {
    const key = `intentions[${i}]`;
    const { item, id, text } = record(value, key);
    if (item.means !== "speech" && item.means !== "research") invalid(path, `${key}.means`);
    const tools = strings(item.tools, path, `${key}.tools`);
    if (!tools.length || new Set(tools).size !== tools.length || tools.some((name) => !TOOL_NAMES.includes(name as ToolName))) invalid(path, `${key}.tools`);
    const modes = list(item.modes, path, `${key}.modes`).map((value, j) => {
      const at = `${key}.modes[${j}]`;
      const entry = object(value, path, at);
      return { value: str(entry.value, path, `${at}.value`), when: str(entry.when, path, `${at}.when`) };
    });
    return { id, text, means: item.means, tools: tools as ToolName[], modes };
  });
  logger.log("agent_data_loaded", {
    personalityPath, statePath: path, subject, counterpart,
    beliefs: beliefs.length, desires: desires.length, intentions: intentions.length,
    defaultedDesireIds, defaultDesireDynamics,
  });
  return { persona: { personality, subject, counterpart }, beliefs, desires, intentions };
}
