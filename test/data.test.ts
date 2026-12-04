import assert from "node:assert/strict";
import { mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { homedir } from "node:os";
import { join } from "node:path";
import { test, type TestContext } from "node:test";
import { Agent } from "../src/agent.ts";
import { Clock } from "../src/clock.ts";
import { loadConfig } from "../src/config.ts";
import { loadPersona, loadSeedState } from "../src/data.ts";
import { OpenAIModels } from "../src/openai-models.ts";

const root = join(import.meta.dirname, "..");
const config = loadConfig(join(root, "config.example.json"));

function fixture(t: TestContext) {
  const parent = join(homedir(), ".local", "state", "tsuki", "tests");
  mkdirSync(parent, { recursive: true });
  const dir = mkdtempSync(join(parent, "data-"));
  t.after(() => rmSync(dir, { recursive: true, force: true }));
  const personalityPath = join(dir, "personality.md");
  const statePath = join(dir, "state.json");
  const personality = "あなたはつき。短く明るく話す。";
  const identity = { subject: "つき", counterpart: "相手" };
  const state = {
    version: 2,
    beliefs: [{ id: "memory-1", text: "相手はお茶が好き", recordedAt: "2026-02-09", keys: ["お茶"] }],
    desires: [
      { id: "desire-1", text: "会話したい", activatedBy: [], satisfiedBy: ["相手が続きを返す"], dynamics: null },
      { id: "desire-2", text: "知識を広げたい", activatedBy: ["曖昧な情報"], satisfiedBy: ["教えて貰う"], dynamics: null },
    ],
    intentions: [{
      id: "plan-1", means: "speech", text: "相手に話す", tools: ["emit_message"],
      modes: [{ value: "雑談する", when: "相手が語る" }],
    }],
  };
  writeFileSync(personalityPath, personality);
  const writeState = (value: unknown) => writeFileSync(statePath, JSON.stringify(value));
  writeState(state);
  const logs: { event: string; data: Record<string, unknown> }[] = [];
  const logger = { log: (event: string, data: Record<string, unknown>) => logs.push({ event, data }) };
  const identityPath = join(dir, "identity.json");
  writeFileSync(identityPath, JSON.stringify(identity));
  const load = () => ({ persona: loadPersona(dir), ...loadSeedState(statePath, config.defaultDesireDynamics, logger) });
  return { state, identity, personality, personalityPath, statePath, writeState, load, logger, logs };
}

test("記憶と願望を初期状態に読み込み、null の dynamics に設定値を適用して記録する", (t) => {
  const f = fixture(t);
  const data = f.load();
  assert.deepEqual(data.beliefs, f.state.beliefs);
  assert.equal(data.persona.personality, f.personality);
  assert.deepEqual(data.intentions, f.state.intentions);
  assert.deepEqual(data.desires, f.state.desires.map(({ dynamics, ...desire }) => ({ ...desire, ...config.defaultDesireDynamics })));
  assert.deepEqual(f.logs[0].data.defaultedDesireIds, ["desire-1", "desire-2"]);
});

test("願望ごとの dynamics を優先し、元ファイルは書き換えない", (t) => {
  const f = fixture(t);
  const dynamics = { ...config.defaultDesireDynamics, baseline: 0.2, returnSeconds: 600 };
  f.writeState({ ...f.state, desires: [{ ...f.state.desires[0], dynamics }] });
  const before = readFileSync(f.statePath, "utf8");
  assert.equal(f.load().desires[0].baseline, 0.2);
  assert.equal(f.load().desires[0].returnSeconds, 600);
  assert.deepEqual(f.logs[0].data.defaultedDesireIds, []);
  assert.equal(readFileSync(f.statePath, "utf8"), before);
});

test("不正な入力や未対応の意図を黙って読み飛ばさない", (t) => {
  const f = fixture(t);
  const cases: [unknown, RegExp][] = [
    [null, /state/],
    [{ ...f.state, version: 3 }, /version/],
    [{ ...f.state, beliefs: [null] }, /beliefs\[0\]/],
    [{ ...f.state, beliefs: [f.state.beliefs[0], f.state.beliefs[0]] }, /duplicate/],
    [{ ...f.state, desires: [{ ...f.state.desires[0], dynamics: undefined }] }, /desires\[0\].dynamics/],
    [{ ...f.state, desires: [{ ...f.state.desires[0], dynamics: { ...config.defaultDesireDynamics, baseline: 2 } }] }, /baseline/],
    [{ ...f.state, desires: [{ ...f.state.desires[0], satisfiedBy: "返事" }] }, /satisfiedBy/],
    [{ ...f.state, desires: [{ ...f.state.desires[0], satisfiedBy: [{ when: "返事", amount: 1.1 }] }] }, /satisfiedBy\[0\].amount/],
    [{ ...f.state, desires: [{ ...f.state.desires[0], satisfiedBy: [{ when: "", amount: 0.1 }] }] }, /satisfiedBy\[0\].when/],
    [{ ...f.state, intentions: [{ ...f.state.intentions[0], means: "tool" }] }, /means/],
    [{ ...f.state, intentions: [{ ...f.state.intentions[0], tools: ["unknown"] }] }, /tools/],
    [{ ...f.state, intentions: [{ ...f.state.intentions[0], modes: {} }] }, /modes/],
  ];
  for (const [value, expected] of cases) {
    f.writeState(value);
    assert.throws(f.load, expected);
  }
  f.writeState(f.state);
  writeFileSync(f.personalityPath, "  \n");
  assert.throws(f.load, /personality/);
  rmSync(f.personalityPath);
  assert.throws(f.load, /ENOENT/);
  assert.equal(f.logs.length, 0);
});

test("テスト用の初期 B・D・I を読み込める", () => {
  const statePath = join(root, "test", "fixtures", "seed", "state.json");
  const raw = JSON.parse(readFileSync(statePath, "utf8"));
  const data = loadSeedState(statePath, config.defaultDesireDynamics, { log() {} });
  assert.deepEqual(data.beliefs, raw.beliefs);
  assert.deepEqual(data.intentions, raw.intentions);
  assert.equal(data.desires.length, raw.desires.length);
});

test("人格・B・D・I が判断に届き、選ばれた I が実行される（API はスタブ）", async (t) => {
  const f = fixture(t);
  f.state.intentions.push({ ...f.state.intentions[0], id: "plan-2", text: "相手を見送る" });
  f.writeState(f.state);
  const data = f.load();
  const requests: Record<string, any>[] = [];
  // SDK の HTTP 境界で止め、外部へは一切送信しない。
  t.mock.method(globalThis, "fetch", async (_url: unknown, init: RequestInit) => {
    const body = JSON.parse(init.body as string);
    requests.push(body);
    if (body.questions) {
      const effect = body.input[1].content[0].data.input.type === "user_message" ? "induced" : "satisfied";
      const selected = "intention:1";
      const action = body.questions.find((q: { name: string }) => q.name === "action");
      if (action) assert.deepEqual(action.choices.map((c: { value: string }) => c.value), ["intention:0", "intention:1"]);
      return new Response(JSON.stringify({
        model: "stub", usage: {},
        answers: body.questions.map((q: { name: string }) => ({
          name: q.name, type: "choice", choice: q.name === "action" ? selected : q.name === "continuation" ? "hold" : effect,
          confidence: 1, probabilities: [{ value: q.name === "action" ? selected : q.name === "continuation" ? "hold" : effect, probability: 1 }],
        })),
      }), { headers: { "content-type": "application/json" } });
    }
    return new Response(JSON.stringify({
      id: "provider-response-id", status: "completed", usage: {},
      output: [{ type: "function_call", call_id: "provider-call-id", name: "emit_message", arguments: JSON.stringify({ text: "こんにちはっ！" }) }],
    }), { headers: { "content-type": "application/json" } });
  });
  const agent = new Agent({
    browse: async () => { throw new Error("unexpected browser action"); },
    idleIntentionReviewSeconds: config.idleIntentionReviewSeconds,
    clock: new Clock(Date.now), logger: f.logger, emit() {}, outputCharsPerSecond: 10000,
    initialBeliefs: [...config.initialBeliefs, ...data.beliefs], initialDesires: data.desires, initialIntentions: data.intentions,
    models: new OpenAIModels({
      apiKey: "test-only", decisionModel: config.decisionModel, response: config.responseModel,
      persona: data.persona, logger: f.logger, loadImage: () => { throw new Error("unexpected image"); },
    }),
    workingMemoryChars: config.workingMemoryChars, recallLimits: config.recall, traceLimit: config.traceLimit,
  });
  assert.deepEqual(agent.snapshot().intentions, f.state.intentions);
  assert.equal(agent.snapshot().execution, null);
  assert.deepEqual(agent.snapshot().history, []);
  assert.equal(agent.snapshot().desires[0].level, config.defaultDesireDynamics.baseline);
  agent.userMessage("こんにちは");
  await agent.idle();
  assert.equal(requests.length, 5); // 入力の評価、I の選択、発話、自分の発話の評価
  const semanticIntentions = f.state.intentions.map(({ id, ...intention }) => intention);
  for (const request of requests) {
    const instructions = request.questions ? request.input[0].content : request.instructions;
    const context = request.questions ? request.input[1].content[0].data : JSON.parse(request.input);
    assert.ok(instructions.includes(f.personality));
    if (!request.questions) assert.deepEqual(context.selected_intention, semanticIntentions[1]);
    assert.equal(context.subject, f.identity.subject);
    assert.equal(context.counterpart, f.identity.counterpart);
    assert.deepEqual(context.intentions, semanticIntentions);
    assert.ok(context.beliefs.includes(f.state.beliefs[0].text));
    for (const metadata of ["memory-1", "plan-1", "plan-2", "desire-1", "desire-2", "provider-response-id", "provider-call-id", "recordedAt", "executionId", "history"]) {
      assert.ok(!JSON.stringify(request).includes(metadata), `metadata leaked: ${metadata}`);
    }
    assert.deepEqual(context.desires[0].satisfiedBy, f.state.desires[0].satisfiedBy);
    assert.deepEqual(context.desires[1].activatedBy, f.state.desires[1].activatedBy);
  }
  assert.ok(agent.snapshot().history.some((h) => h.type === "intention" && h.intentionId === "plan-2" && h.status === "completed" && h.output === "こんにちはっ！"));
  assert.deepEqual(agent.snapshot().intentions, f.state.intentions);
});

test("I が空なら実行を選ばず、D の観測評価だけを行う", async (t) => {
  const f = fixture(t);
  f.writeState({ ...f.state, intentions: [] });
  const data = f.load();
  let calls = 0;
  t.mock.method(globalThis, "fetch", async (_url: unknown, init: RequestInit) => {
    calls++;
    const body = JSON.parse(init.body as string);
    assert.deepEqual(body.questions.map((q: { name: string }) => q.name), ["desire_0", "desire_1"]);
    return new Response(JSON.stringify({
      model: "stub", usage: {},
      answers: body.questions.map((q: { name: string }) => ({
        name: q.name, type: "choice", choice: "none", confidence: 1,
        probabilities: [{ value: "none", probability: 1 }],
      })),
    }), { headers: { "content-type": "application/json" } });
  });
  const agent = new Agent({
    browse: async () => { throw new Error("unexpected browser action"); },
    idleIntentionReviewSeconds: config.idleIntentionReviewSeconds,
    clock: new Clock(Date.now), logger: f.logger, emit() {}, outputCharsPerSecond: 1000,
    initialBeliefs: data.beliefs, initialDesires: data.desires, initialIntentions: data.intentions,
    models: new OpenAIModels({
      apiKey: "test-only", decisionModel: config.decisionModel, response: config.responseModel,
      persona: data.persona, logger: f.logger, loadImage: () => { throw new Error("unexpected image"); },
    }),
    workingMemoryChars: config.workingMemoryChars, recallLimits: config.recall, traceLimit: config.traceLimit,
  });
  agent.tick();
  await agent.idle();
  assert.equal(calls, 0);
  agent.userMessage("こんにちは");
  await agent.idle();
  assert.equal(calls, 1);
  assert.deepEqual(agent.snapshot().intentions, []);
  assert.equal(agent.snapshot().execution, null);
  assert.equal(agent.snapshot().history.length, 1);
  assert.ok(f.logs.some((l) => l.event === "appraisal"));
  assert.ok(!f.logs.some((l) => l.event === "evaluation_failed"));
});
