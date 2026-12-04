import assert from "node:assert/strict";
import { mkdirSync, mkdtempSync, readdirSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { homedir } from "node:os";
import { join } from "node:path";
import { test, type TestContext } from "node:test";
import { Agent, type InternalTrace, type Models } from "../src/agent.ts";
import { Clock } from "../src/clock.ts";
import { FileLogger } from "../src/logger.ts";
import { TraceStore } from "../src/trace-store.ts";

function directory(t: TestContext, name: string): string {
  const parent = join(homedir(), ".local/state/tsuki/tests");
  mkdirSync(parent, { recursive: true });
  const path = mkdtempSync(join(parent, `${name}-`));
  t.after(() => rmSync(path, { recursive: true, force: true }));
  return path;
}

const trace = (id: string, at: string): InternalTrace => ({
  id, kind: "tool", at, status: "completed", error: null, latencyMs: 1, evaluationId: id, generationId: id, executionId: id,
  request: { name: "recall", arguments: { query: "お茶" } }, response: null, httpStatus: null, result: null,
});

test("確定したトレースは日ごとに残り、保持期間を過ぎた日だけを消す", async (t) => {
  const dir = directory(t, "traces");
  const logs: string[] = [];
  const store = new TraceStore(dir, 14, { log: (event) => logs.push(event) });
  const old = "00000000-0000-4000-8000-000000000001";
  const recent = "00000000-0000-4000-8000-000000000002";
  store.write(trace(old, "2026-11-01T10:00:00.000Z"));
  store.write(trace(recent, "2026-11-20T10:00:00.000Z"));
  await store.flush();
  assert.equal((await store.read(old))?.id, old);
  await store.prune(Date.parse("2026-11-25T00:00:00Z"));
  assert.equal(await store.read(old), undefined);
  assert.equal((await store.read(recent))?.id, recent);
  assert.deepEqual(readdirSync(dir), ["2026-11-20"]);
  assert.ok(logs.includes("traces_pruned"));
});

test("ログは起動時と日付の変わり目でファイルを分け、保持期間を過ぎたファイルを消す", (t) => {
  const dir = directory(t, "logs");
  const expired = "2020-01-01T00-00-00.000Z.jsonl";
  writeFileSync(join(dir, expired), "{}\n");
  writeFileSync(join(dir, "notes.txt"), "keep");
  const logger = new FileLogger(dir, 30);
  logger.log("hello", { value: 1 });
  const files = readdirSync(dir);
  assert.ok(!files.includes(expired));
  assert.ok(files.includes("notes.txt"));
  const lines = readFileSync(logger.path, "utf8").trim().split("\n").map((line) => JSON.parse(line).event);
  assert.deepEqual(lines, ["logs_pruned", "hello"]);
  assert.throws(() => new FileLogger(dir, 0), /logRetentionDays/);
});

test("メモリに置くトレースは上限までで、確定した古いものから外し、確定したものを保存先へ渡す", async () => {
  const recorded: InternalTrace[] = [];
  const models: Models = {
    perceive: async () => [],
    appraise: async (ctx) => ctx.desires.map((d) => ({ desireId: d.id, effect: "none", confidence: 1, probabilities: [{ effect: "none", probability: 1 }] })),
    decide: async () => { throw new Error("unexpected decision"); },
    continueIntention: async () => { throw new Error("unexpected continuation"); },
    act: async () => { throw new Error("unexpected action"); },
  };
  const agent = new Agent({
    clock: new Clock(Date.now), models, browse: async () => { throw new Error("unexpected"); }, logger: { log() {} },
    initialBeliefs: [], initialDesires: [{ text: "会話", baseline: 0.1, returnSeconds: 60, tickThreshold: 0.9, satisfyAmount: 0.1, induceAmount: 0.1 }],
    initialIntentions: [], idleIntentionReviewSeconds: 1800, outputCharsPerSecond: 1000,
    workingMemoryChars: 10000, recallLimits: { maxBeliefs: 1, maxChars: 100 }, traceLimit: 3,
    emit() {}, recordTrace: (t) => recorded.push(t),
  });
  for (let i = 0; i < 5; i++) {
    agent.userMessage(`発言${i}`);
    await agent.idle();
  }
  const records = agent.internalHistory();
  assert.equal(records.length, 3);
  assert.equal(recorded.length, 5);
  assert.equal(agent.internalTrace(recorded[0].id), undefined);
  assert.equal(agent.internalTrace(recorded[4].id)?.id, recorded[4].id);
  // 記録には B と履歴の全体を複製しない。
  const context = recorded[4].kind === "evaluation" ? recorded[4].context as Record<string, unknown> : {};
  assert.equal(context.beliefs, undefined);
  assert.equal(context.history, undefined);
});
