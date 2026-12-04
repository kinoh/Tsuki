import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { join } from "node:path";
import { test } from "node:test";
import { checkCommand } from "../src/contract.ts";

const directory = join(import.meta.dirname, "..", "api-specs");
const read = (name: string) => JSON.parse(readFileSync(join(directory, name), "utf8"));

function refs(value: unknown, found: string[] = []): string[] {
  if (Array.isArray(value)) for (const item of value) refs(item, found);
  else if (value && typeof value === "object") {
    for (const [key, item] of Object.entries(value)) {
      if (key === "$ref" && typeof item === "string") found.push(item);
      else refs(item, found);
    }
  }
  return found;
}

function resolve(document: Record<string, unknown>, ref: string): unknown {
  const [file, pointer = ""] = ref.split("#");
  const target = file ? read(file.replace("./", "")) : document;
  return pointer.split("/").slice(1).reduce<any>((node, key) => node?.[key.replaceAll("~1", "/").replaceAll("~0", "~")], target);
}

test("AsyncAPI と OpenAPI の参照はすべて JSON Schema の定義へ解決し、コマンドとイベントを漏れなく載せる", () => {
  for (const name of ["asyncapi.json", "openapi.json", "http.schema.json"]) {
    const document = read(name);
    for (const ref of refs(document)) assert.ok(resolve(document, ref) !== undefined, `${name}: unresolved ${ref}`);
  }
  const asyncapi = read("asyncapi.json");
  const payloads = Object.values(asyncapi.components.messages).map((m: any) => m.payload.$ref);
  for (const [file, schema] of [["commands.schema.json", read("commands.schema.json")], ["events.schema.json", read("events.schema.json")]] as const) {
    for (const variant of schema.oneOf) assert.ok(payloads.includes(`./${file}${variant.$ref}`), `${file}${variant.$ref} is not in asyncapi.json`);
  }
});

test("契約どおりのコマンドだけを受け付ける", () => {
  const image = { mimeType: "image/png", data: "iVBORw0KGgo=" };
  for (const command of [
    { id: 1, type: "input", text: "こんにちは" },
    { id: 2, type: "input", images: [image] },
    { id: 3, type: "set_mode", mode: "passive" },
    { id: 4, type: "advance_clock", seconds: 0.5 },
    { id: 5, type: "presence", visible: false },
    { id: 6, type: "register_push", token: "device" },
  ]) assert.deepEqual(checkCommand(command), { ok: true, command });
  for (const [command, error] of [
    [{ id: 1, type: "input", images: [] }, /\/images/],
    [{ id: 1, type: "input", images: [{ ...image, mimeType: "text/plain" }] }, /mimeType/],
    [{ id: 1, type: "register_push", token: "" }, /\/token/],
    [{ id: 1, type: "advance_clock", seconds: 0 }, /\/seconds/],
    [{ id: 1, type: "presence" }, /visible/],
  ] as const) {
    const result = checkCommand(command);
    assert.equal(result.ok, false);
    if (!result.ok) assert.match(result.error, error);
  }
});
