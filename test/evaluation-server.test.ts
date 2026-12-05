import assert from "node:assert/strict";
import { readFile, writeFile } from "node:fs/promises";
import { join } from "node:path";
import { test } from "node:test";
import { contractViolation } from "../src/contract.ts";
import { command, connect } from "./realtime-client.ts";
import { fixture } from "./server-fixture.ts";

test("高覚醒の heartbeat は設定した間隔で届き、保留された入力とともに応答側が終了を決める", { timeout: 10000 }, async (t) => {
  const f = await fixture(t);
  const path = join(f.directory, "config.json");
  const config = JSON.parse(await readFile(path, "utf8"));
  await writeFile(path, JSON.stringify({ ...config, mode: "passive", heartbeatIntervalSeconds: 120 }));
  const server = f.start();
  await server.waitLog((l) => l.event === "listening");
  const send = async (fields: Record<string, unknown>) => assert.equal((await command(f.base, fields)).ok, true);
  await send({ type: "input", text: "GENERATE_REPLY" });
  await server.waitLog((l) => l.event === "response_control" && l.call.name === "wait_for_input");
  assert.equal((await f.snapshot()).arousal, "high");
  await send({ type: "input", text: "相槌" });
  await server.waitLog((l) => l.event === "decision" && l.decision.action === "defer");
  const beats = () => server.logs.filter(l => l.event === "generation_start" && l.trace.context.trigger.type === "heartbeat");
  await send({ type: "advance_clock", seconds: 110 });
  assert.equal(beats().length, 0);
  await send({ type: "advance_clock", seconds: 11 });
  await server.waitLog((l) => l.event === "arousal_changed" && l.arousal === "low");
  assert.equal(beats().length, 1);
  assert.equal((await f.snapshot()).arousal, "low");
  const trace = await (await fetch(`${f.base}/internal-events/${beats()[0].trace.id}`)).json();
  assert.equal(contractViolation("http.schema.json#/$defs/Trace", trace), null);
  const input = JSON.parse(trace.request.input);
  assert.deepEqual(input.messages, [{ text: "相槌", imageCount: 0 }]);
  assert.ok(input.input.secondsSinceFeedback >= 120);
  assert.equal(trace.result.name, "end_activity");
  await send({ type: "advance_clock", seconds: 240 });
  assert.equal(beats().length, 1);
});

test("再接続後も発火、評価・生成の失敗、実行結果を元の API 入出力まで追える", { timeout: 10000 }, async (t) => {
  const f = await fixture(t);
  const server = f.start();
  const listening = await server.waitLog((l) => l.event === "listening");
  const traceFor = async (id: string) => {
    const res = await fetch(`${f.base}/internal-events/${id}`);
    assert.equal(res.headers.get("cache-control"), "no-store");
    const trace = await res.json();
    assert.equal(contractViolation("http.schema.json#/$defs/Trace", trace), null);
    return trace;
  };
  assert.equal((await fetch(`${f.base}/internal-events/00000000-0000-4000-8000-000000000000`)).status, 404);
  const text = "入力".repeat(10000) + "GENERATE_REPLY 入力の末尾";
  await command(f.base, { type: "input", text });
  const tool = await server.waitLog((l) => l.event === "tool_end");
  const executed = await traceFor(tool.trace.id);
  const generated = await traceFor(executed.generationId);
  const evaluated = await traceFor(generated.evaluationId);
  assert.equal(evaluated.context.input.text, text);
  assert.equal(evaluated.generationId, generated.id);
  assert.equal(evaluated.decision, null);
  assert.equal(evaluated.calls.appraisal.response.extra, "応答の末尾");
  assert.equal(generated.response.extra, "生成応答の末尾");
  assert.ok(!JSON.stringify(generated.request).includes(executed.id));
  assert.deepEqual(executed.result, { output: "こんにちは" });
  await server.waitLog((l) => l.event === "response_control");
  await command(f.base, { type: "input", text: "FAIL_EVALUATION" });
  const failure = await server.waitLog((l) => l.event === "evaluation_failed");
  assert.equal((await traceFor(failure.id)).calls.appraisal.httpStatus, 400);
  await command(f.base, { type: "input", text: "FAIL_GENERATION" });
  const generationFailure = await server.waitLog((l) => l.event === "generation_ended" && l.trace.status === "failed");
  const failed = await traceFor(generationFailure.trace.id);
  assert.equal(failed.httpStatus, 502);
  assert.equal(failed.response, "生成失敗の本文");
  const ids = new Set<string>();
  for await (const event of (await connect(f.base)).events) {
    assert.equal(contractViolation("events.schema.json", event), null);
    if (event.type === "mode") break;
    if (event.type === "internal") {
      assert.ok(!ids.has(event.record.id));
      ids.add(event.record.id);
    }
  }
  for (const id of [executed.id, generated.id, evaluated.id, failure.id, failed.id]) assert.ok(ids.has(id));
  const log = await readFile(listening.logFile, "utf8");
  assert.ok(log.includes("evaluation_io"));
  assert.ok(!log.includes("test-secret-never-record"));
});
