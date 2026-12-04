import { join } from "node:path";
import { readFileSync } from "node:fs";
import { TOOL_NAMES, type ToolName } from "./tools.ts";
import { INTENTION_MEANS, type Belief, type DesireConfig, type DesireDynamics, type Intention, type Logger, type SatisfactionCondition } from "./agent.ts";

export type Persona = {
  personality: string;
  subject: string;
  counterpart: string;
};

type SeedState = {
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

export function loadPersona(directory: string): Persona {
  const personalityPath = join(directory, "personality.md");
  const identityPath = join(directory, "identity.json");
  const personality = str(readFileSync(personalityPath, "utf8"), personalityPath, "personality");
  const raw = object(JSON.parse(readFileSync(identityPath, "utf8")), identityPath, "identity");
  return { personality, subject: str(raw.subject, identityPath, "subject"), counterpart: str(raw.counterpart, identityPath, "counterpart") };
}

function readSeed(path: string) {
  const raw = object(JSON.parse(readFileSync(path, "utf8")), path, "state");
  if (raw.version !== 2) invalid(path, "version");
  return raw;
}

function seedRecord(value: unknown, path: string, key: string, ids: Set<string>) {
  const item = object(value, path, key);
  const id = str(item.id, path, `${key}.id`);
  if (ids.has(id)) invalid(path, `${key}.id (duplicate)`);
  ids.add(id);
  return { item, id, text: str(item.text, path, `${key}.text`) };
}

function parseIntentions(value: unknown, path: string, ids: Set<string>): Intention[] {
  return list(value, path, "intentions").map((value, i): Intention => {
    const key = `intentions[${i}]`;
    const { item, id, text } = seedRecord(value, path, key, ids);
    if (!INTENTION_MEANS.includes(item.means as Intention["means"])) invalid(path, `${key}.means`);
    const tools = strings(item.tools, path, `${key}.tools`);
    if (!tools.length || new Set(tools).size !== tools.length || tools.some((name) => !TOOL_NAMES.includes(name as ToolName))) invalid(path, `${key}.tools`);
    const modes = list(item.modes, path, `${key}.modes`).map((value, j) => {
      const at = `${key}.modes[${j}]`;
      const entry = object(value, path, at);
      return { value: str(entry.value, path, `${at}.value`), when: str(entry.when, path, `${at}.when`) };
    });
    return { id, text, means: item.means as Intention["means"], tools: tools as ToolName[], modes };
  });
}

export function loadSeedIntentions(path: string): Intention[] {
  return parseIntentions(readSeed(path).intentions, path, new Set());
}

export function loadSeedState(path: string, defaultDesireDynamics: DesireDynamics, logger: Logger): SeedState {
  const raw = readSeed(path);
  const ids = new Set<string>();
  const beliefs = list(raw.beliefs, path, "beliefs").map((value, i) => {
    const key = `beliefs[${i}]`;
    const { item, id, text } = seedRecord(value, path, key, ids);
    return {
      id, text,
      recordedAt: str(item.recordedAt, path, `${key}.recordedAt`),
      keys: strings(item.keys, path, `${key}.keys`),
    };
  });
  const defaultedDesireIds: string[] = [];
  const desires = list(raw.desires, path, "desires").map((value, i) => {
    const key = `desires[${i}]`;
    const { item, id, text } = seedRecord(value, path, key, ids);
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
  const intentions = parseIntentions(raw.intentions, path, ids);
  logger.log("seed_state_loaded", {
    statePath: path,
    beliefs: beliefs.length, desires: desires.length, intentions: intentions.length,
    defaultedDesireIds, defaultDesireDynamics,
  });
  return { beliefs, desires, intentions };
}
