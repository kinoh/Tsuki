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

test("不正な入力を拒否する", (t) => {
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

test("テスト用の初期 B・D を読み込める", () => {
  const statePath = join(root, "test", "fixtures", "seed", "state.json");
  const raw = JSON.parse(readFileSync(statePath, "utf8"));
  const data = loadSeedState(statePath, config.defaultDesireDynamics, { log() {} });
  assert.deepEqual(data.beliefs, raw.beliefs);
  assert.equal(data.desires.length, raw.desires.length);
});

test("人格・B・D を使って応答し、発話の結果を同じ期間の次の生成に渡す（API はスタブ）", async (t) => {
  const f = fixture(t);
  f.writeState(f.state);
  const data = f.load();
  const requests: Record<string, any>[] = [];
  // SDK の HTTP 境界で止め、外部へは一切送信しない。
  t.mock.method(globalThis, "fetch", async (_url: unknown, init: RequestInit) => {
    const body = JSON.parse(init.body as string);
    requests.push(body);
    if (body.questions) {
      const effect = body.input[1].content[0].data.input.type === "user_message" ? "induced" : "satisfied";
      return new Response(JSON.stringify({
        model: "stub", usage: {},
        answers: body.questions.map((q: { name: string }) => ({
          name: q.name, type: "choice", choice: effect,
          confidence: 1, probabilities: [{ value: effect, probability: 1 }],
        })),
      }), { headers: { "content-type": "application/json" } });
    }
    const done = JSON.parse(body.input).input.type === "belief_update";
    return new Response(JSON.stringify({
      id: "provider-response-id", status: "completed", usage: {},
      output: [{ type: "function_call", call_id: "provider-call-id", name: done ? "end_activity" : "emit_message", arguments: JSON.stringify(done ? {} : { text: "こんにちはっ！" }) }],
    }), { headers: { "content-type": "application/json" } });
  });
  const agent = new Agent({
    browse: async () => { throw new Error("unexpected browser action"); },
    readMcp: async () => { throw new Error("unexpected MCP read"); },
    clock: new Clock(Date.now), logger: f.logger, emit() {}, outputCharsPerSecond: 10000,
    initialBeliefs: [...config.initialBeliefs, ...data.beliefs], initialDesires: data.desires,
    models: new OpenAIModels({ offer: () => ({ resources: [], tools: [] }), 
      apiKey: "test-only", decisionModel: config.decisionModel, response: config.responseModel,
      persona: data.persona, logger: f.logger, loadImage: () => { throw new Error("unexpected image"); },
    }),
    workingMemoryChars: config.workingMemoryChars, recallLimits: config.recall, traceLimit: config.traceLimit,
  });
  assert.equal(agent.snapshot().execution, null);
  assert.deepEqual(agent.snapshot().history, []);
  assert.equal(agent.snapshot().desires[0].level, config.defaultDesireDynamics.baseline);
  agent.userMessage("こんにちは");
  await agent.idle();
  assert.equal(requests.length, 4);
  for (const request of requests) {
    const instructions = request.questions ? request.input[0].content : request.instructions;
    const context = request.questions ? request.input[1].content[0].data : JSON.parse(request.input);
    assert.ok(instructions.includes(f.personality));
    assert.equal(context.subject, f.identity.subject);
    assert.equal(context.counterpart, f.identity.counterpart);
    // 評価入力は本文の配列、生成入力は手がかり ref 付きのオブジェクトの配列で B を渡す。
    const beliefs: string[] = request.questions
      ? context.beliefs
      : context.beliefs.map((b: { ref: string; text: string }) => b.text);
    assert.ok(beliefs.includes(f.state.beliefs[0].text));
    for (const metadata of ["memory-1", "plan-1", "plan-2", "desire-1", "desire-2", "provider-response-id", "provider-call-id", "recordedAt", "executionId", "history"]) {
      assert.ok(!JSON.stringify(request).includes(metadata), `metadata leaked: ${metadata}`);
    }
    assert.deepEqual(context.desires[0].satisfiedBy, f.state.desires[0].satisfiedBy);
    assert.deepEqual(context.desires[1].activatedBy, f.state.desires[1].activatedBy);
  }
  assert.ok(agent.snapshot().history.some((h) => h.type === "execution" && h.status === "completed" && h.output === "こんにちはっ！"));
});
