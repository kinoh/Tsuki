import { readFileSync } from "node:fs";
import { join } from "node:path";
import { Ajv2020, type ValidateFunction } from "ajv/dist/2020.js";

/** API 契約の JSON Schema。実行時の検証とテストでの照合に同じ定義を使う */
const directory = join(import.meta.dirname, "..", "api-specs");
const ajv = new Ajv2020({
  strict: true, strictTypes: false, strictRequired: false, allowUnionTypes: true, discriminator: true, allErrors: false,
  formats: { "date-time": { type: "string", validate: (value: string) => /^\d{4}-\d{2}-\d{2}T\d{2}:\d{2}:\d{2}(\.\d+)?(Z|[+-]\d{2}:\d{2})$/.test(value) && Number.isFinite(Date.parse(value)) } },
});
const SCHEMAS = ["commands.schema.json", "events.schema.json", "http.schema.json"];
for (const name of SCHEMAS) ajv.addSchema(JSON.parse(readFileSync(join(directory, name), "utf8")));
// 定義の誤りは起動時に見つける。
for (const name of SCHEMAS) compiled(`https://tsuki.local/api-specs/${name}`);

export type Command =
  | { id: number; type: "input"; text?: string; images?: { mimeType: string; data: string }[] }
  | { id: number; type: "set_mode"; mode: "active" | "passive" }
  | { id: number; type: "advance_clock"; seconds: number }
  | { id: number; type: "presence"; visible: boolean }
  | { id: number; type: "register_push"; token: string };

function compiled(ref: string): ValidateFunction {
  const validate = ajv.getSchema(ref);
  if (!validate) throw new Error(`schema not found: ${ref}`);
  return validate;
}

const commandSchema = compiled("https://tsuki.local/api-specs/commands.schema.json");

/** 契約に合わないコマンドは、最初に見つかった違反を理由として返す */
export function checkCommand(value: unknown): { ok: true; command: Command } | { ok: false; error: string } {
  if (commandSchema(value)) return { ok: true, command: value as Command };
  return { ok: false, error: describe(commandSchema) };
}

export type Preview = {
  instructions: string;
  input: Record<string, unknown>;
  model: string;
  reasoningEffort: "none" | "minimal" | "low" | "medium" | "high" | "xhigh" | "max" | null;
};

const previewSchema = compiled("https://tsuki.local/api-specs/http.schema.json#/$defs/Preview");
export function checkPreview(value: unknown): { ok: true; edit: Preview } | { ok: false; error: string } {
  if (previewSchema(value)) return { ok: true, edit: value as Preview };
  return { ok: false, error: describe(previewSchema) };
}

/** 送受信の本文を契約と照合する。違反があれば理由を返す */
export function contractViolation(ref: string, value: unknown): string | null {
  const validate = compiled(ref.startsWith("https://") ? ref : `https://tsuki.local/api-specs/${ref}`);
  return validate(value) ? null : describe(validate);
}

function describe(validate: ValidateFunction): string {
  const error = validate.errors?.[0];
  if (!error) return "invalid request";
  const where = error.instancePath || (validate === previewSchema ? "preview" : "command");
  const params = error.params as Record<string, unknown>;
  const detail = Array.isArray(params.allowedValues) ? `: ${params.allowedValues.join(", ")}`
    : typeof params.additionalProperty === "string" ? `: ${params.additionalProperty}` : "";
  return `${where} ${error.message}${detail}`;
}
