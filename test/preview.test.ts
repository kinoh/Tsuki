import assert from "node:assert/strict";
import { test } from "node:test";
import { contractViolation } from "../src/contract.ts";
import { command } from "./realtime-client.ts";
import { fixture } from "./server-fixture.ts";

test("試行は編集後の一手だけを返し、生成記録・会話・記憶に影響しない", { timeout: 10000 }, async (t) => {
  const f = await fixture(t);
  const server = f.start("agent");
  await server.waitLog(l => l.event === "listening");
  const data = Buffer.from([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a, 0x00]).toString("base64");
  await command(f.base, { type: "input", text: "やあ", images: [{ mimeType: "image/png", data }] });
  await server.waitLog(l => l.event === "response_control");
  const { trace } = await server.waitLog(l => l.event === "generation_ended");
  const url = (id: string) => `${f.base}/internal-events/${id}`;
  const post = (body: unknown, id = trace.id, origin = f.base) => fetch(url(id) + "/preview", {
    method: "POST", headers: { "content-type": "application/json", origin }, body: JSON.stringify(body),
  });
  const before = await f.snapshot();
  assert.deepEqual(trace.context.imageIds, trace.context.trigger.images);
  assert.ok(!JSON.stringify(trace).includes(data));
  const edit = { model: trace.request.model, reasoningEffort: null, instructions: "短く答える", input: JSON.parse(trace.request.input[0].content[0].text) };
  edit.input.messages[0].text = 'GENERATE_REPLY "おはよう"\n元気？';
  assert.equal((await post(edit, trace.evaluationId)).status, 409);
  assert.equal((await post(edit, trace.id, "https://other.example")).status, 403);
  assert.equal((await post({ ...edit, model: "outside-the-list" })).status, 400);
  assert.equal((await post({ ...edit, model: " " })).status, 400);
  assert.equal((await post({ ...edit, reasoningEffort: "invalid" })).status, 400);
  assert.equal((await post({ ...edit, tools: [] })).status, 400);
  assert.equal((await post({ ...edit, input: "raw" })).status, 400);
  assert.equal(server.logs.filter(l => l.event === "preview_start").length, 0);
  const result = await (await post(edit)).json();
  assert.equal(contractViolation("events.schema.json#/$defs/ToolCall", result), null);
  assert.deepEqual(result, { name: "emit_message", arguments: { text: "こんにちは" } });
  edit.input.messages[0].text = "FAIL_GENERATION";
  assert.equal((await post(edit)).status, 502);
  await server.waitLog(l => l.event === "preview_failed" && l.id === trace.id);
  assert.deepEqual(await (await fetch(url(trace.id))).json(), trace);
  const after = await f.snapshot();
  assert.deepEqual(after.history, before.history);
  assert.deepEqual(after.beliefs, before.beliefs);
  assert.equal(server.logs.filter(l => l.event === "generation_start").length, 1);
  assert.ok(!server.logs.some(l => l.event === "tool_start"));
});
