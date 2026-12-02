import assert from "node:assert/strict";
import { mkdirSync, mkdtempSync, readFileSync, readdirSync, rmSync, statSync, writeFileSync } from "node:fs";
import { homedir } from "node:os";
import { join } from "node:path";
import { test, type TestContext } from "node:test";
import { Agent, StateSaveError, type AgentOptions, type AgentState, type EvaluationContext, type Models } from "../src/agent.ts";
import { Clock } from "../src/clock.ts";
import { StateStore } from "../src/state-store.ts";

function fixture(t: TestContext) {
  const parent = join(homedir(), ".local/state/tsuki/tests");
  mkdirSync(parent, { recursive: true });
  const directory = mkdtempSync(join(parent, "persistence-"));
  t.after(() => rmSync(directory, { recursive: true, force: true }));
  const logs: { event: string; data: Record<string, unknown> }[] = [];
  const logger = { log: (event: string, data: Record<string, unknown>) => logs.push({ event, data }) };
  const store = new StateStore(directory, logger);
  let now = Date.parse("2026-11-16T12:00:00Z");
  const evaluations: EvaluationContext[] = [];
  const models: Models = {
    continueIntention: async () => ({ action: "hold", confidence: 1, probabilities: [] }),
    appraise: async (ctx) => {
      evaluations.push(ctx);
      const effect = ctx.input.type === "user_message" ? "induced" : "satisfied";
      return ctx.desires.map((d) => ({
        desireId: d.id, effect, confidence: 1, probabilities: [{ effect, probability: 1 }],
      }));
    },
    decide: async (ctx) => {
      evaluations.push(ctx);
      return { intentionId: "speak", confidence: 1, probabilities: [] };
    },
    act: async () => ({ name: "emit_message", arguments: { text: "こんにちは" } }),
  };
  const create = (overrides: Partial<AgentOptions> = {}) => new Agent({
    browse: async () => { throw new Error("unexpected browser action"); },
    idleIntentionReviewSeconds: 1800,
    clock: new Clock(() => now, false), models, logger,
    initialBeliefs: [{ id: "memory", text: "お茶が好き", recordedAt: "2026-02-09", keys: ["お茶"] }],
    initialDesires: [{
      id: "desire", text: "会話したい", baseline: 0.2, returnSeconds: 60, tickThreshold: 0.65,
      induceAmount: 0.234567, satisfyAmount: 0.4, activatedBy: ["呼びかけ"], satisfiedBy: ["返答"],
    }],
    initialIntentions: [{ id: "speak", text: "話す", means: "speech", tools: ["emit_message"], modes: [] }],
    outputCharsPerSecond: 10000, emit() {}, saveState: (state) => store.save(state), ...overrides,
  });
  return { directory, store, logs, models, evaluations, create, advance: (ms: number) => { now += ms; } };
}

test("B の属性と丸め前の D を保存し、停止中の実時間を含めて復元する", async (t) => {
  const f = fixture(t);
  assert.equal(f.store.load(), undefined);
  const agent = f.create();
  agent.userMessage("こんにちは");
  await agent.idle();
  const state = f.store.load()!;
  assert.deepEqual(state, agent.state());
  assert.ok(Math.abs(state.desires[0].level - 0.434567) < 1e-12);
  assert.equal(agent.snapshot().desires[0].level, 0.435);
  assert.equal(statSync(f.store.path).mode & 0o777, 0o600);
  assert.equal((state as unknown as Record<string, unknown>).clock, undefined);
  f.advance(60_000);
  const restored = f.create({ restoredState: state, initialBeliefs: ["復元時には追加しない"] });
  assert.deepEqual(restored.snapshot().beliefs, agent.snapshot().beliefs);
  assert.deepEqual(restored.state().desires, state.desires);
  assert.equal(restored.snapshot().desires[0].level, Math.round((0.2 + 0.234567 / Math.E) * 1000) / 1000);
  assert.deepEqual(restored.snapshot().history, state.history);
  assert.equal(restored.state().lastBeliefChangeAt, state.lastBeliefChangeAt);
  assert.ok(Math.abs(restored.snapshot().desires[0].actionThreshold - 0.65 / Math.E) < 1e-12);
  assert.equal(restored.snapshot().desires[0].eligible, true);
  restored.tick();
  await restored.idle();
  const tick = f.evaluations.find((ctx) => ctx.input.type === "tick")?.input;
  assert.ok(tick?.type === "tick");
  assert.equal(tick.secondsSinceUserInput, 60);
  assert.deepEqual(restored.snapshot().history.at(-1)?.type, "intention");
});

test("version 1 の運用状態から最後の観測時刻を復元し、元の D の設定を引き継ぐ", async (t) => {
  const f = fixture(t);
  const agent = f.create();
  agent.userMessage("こんにちは");
  await agent.idle();
  f.advance(40_000);
  const { lastBeliefChangeAt, ...prior } = agent.state();
  writeFileSync(f.store.path, JSON.stringify({ ...prior, version: 1 }));
  const migrated = f.store.load()!;
  assert.equal(migrated.lastBeliefChangeAt, lastBeliefChangeAt);
  assert.deepEqual(migrated.desires, prior.desires);
  const restored = f.create({ restoredState: migrated });
  assert.ok(restored.snapshot().desires[0].actionThreshold < 0.65);
  assert.equal(f.store.load()!.version, 4);
  assert.ok(f.logs.some((entry) => entry.event === "state_migrated"));
});

test("個別量を指定した充足条件と従来の文字列条件を一緒に保存・復元できる", (t) => {
  const f = fixture(t);
  const state = f.create().state();
  state.desires[0].satisfiedBy = [{ when: "続きを返す", amount: 0.1 }, "十分話せた"];
  f.store.save(state);
  assert.deepEqual(f.create({ restoredState: f.store.load() }).state().desires, state.desires);
  writeFileSync(f.store.path, JSON.stringify({ ...state, desires: [{ ...state.desires[0], satisfiedBy: [{ when: "返事" }] }] }));
  assert.throws(() => f.store.load(), /satisfiedBy\[0\].amount/);
});

test("配信途中で保存した状態は中断として復元し、全文やツールを再配信しない", async (t) => {
  const f = fixture(t);
  let recovered: Agent | undefined;
  let executionCalls = 0;
  const models: Models = {
    continueIntention: async () => ({ action: "hold", confidence: 1, probabilities: [] }),
    appraise: async (ctx) => ctx.desires.map((d) => {
      const effect = ctx.input.type === "user_message" ? "induced" : "satisfied";
      return { desireId: d.id, effect, confidence: 1, probabilities: [{ effect, probability: 1 }] };
    }),
    decide: async () => ({ intentionId: "speak", confidence: 1, probabilities: [] }),
    act: async () => { executionCalls++; return { name: "emit_message", arguments: { text: "こんにちは" } }; },
  };
  const agent = f.create({
    models,
    initialDesires: [{ text: "会話", baseline: 0.5, tickThreshold: 0.65, returnSeconds: 60, induceAmount: 0.3, satisfyAmount: 0.4 }],
    emit: (event) => {
      if (event.type !== "delta" || recovered) return;
      const saved = f.store.load()!;
      recovered = f.create({ restoredState: saved, models, saveState: undefined });
    },
  });
  agent.userMessage("やあ");
  await agent.idle();
  assert.ok(recovered);
  await recovered.idle();
  assert.equal(executionCalls, 1);
  assert.equal(recovered.snapshot().execution, null);
  assert.equal(recovered.snapshot().activeIntentionId, "speak");
  const entry = recovered.snapshot().history.find((h) => h.type === "intention");
  assert.equal(entry?.type, "intention");
  if (entry?.type === "intention") {
    assert.equal(entry.status, "interrupted");
    assert.equal(entry.output, "こ");
    assert.ok(entry.endedAt);
  }
  const belief = recovered.snapshot().beliefs.find((b) => b.source === "action");
  assert.match(belief?.text ?? "", /「こ」まで発話して中断/);
  assert.ok(!belief?.text.includes("こんにちは"));
  assert.ok(f.logs.some((log) => log.event === "execution_recovered"));
});

test("不正な保存状態を初期データで上書きしない", (t) => {
  const f = fixture(t);
  const valid = f.create().state();
  const variants: [unknown, RegExp][] = [
    [null, /state/],
    [{ ...valid, lastBeliefChangeAt: null }, /lastBeliefChangeAt/],
    [{ ...valid, version: 5 }, /version/],
    [{ ...valid, savedAt: "invalid" }, /savedAt/],
    [{ ...valid, beliefs: [valid.beliefs[0], valid.beliefs[0]] }, /duplicate/],
    [{ ...valid, beliefs: [{ ...valid.beliefs[0], source: "unknown" }] }, /source/],
    [{ ...valid, desires: [{ ...valid.desires[0], level: 2 }] }, /level/],
    [{ ...valid, desires: [{ ...valid.desires[0], returnSeconds: 0 }] }, /returnSeconds/],
    [{ ...valid, activeIntentionId: "unknown" }, /activeIntentionId/],
    [{ ...valid, intentions: [{ ...valid.intentions[0], tools: ["unknown"] }] }, /tools/],
    [{ ...valid, history: [{ type: "unknown", at: valid.savedAt }] }, /type/],
    [{ ...valid, lastUserInputAt: "yesterday" }, /lastUserInputAt/],
  ];
  for (const [value, expected] of variants) {
    const json = JSON.stringify(value);
    writeFileSync(f.store.path, json);
    assert.throws(() => f.store.load(), expected);
    assert.equal(readFileSync(f.store.path, "utf8"), json);
  }
  writeFileSync(f.store.path, "{broken");
  assert.throws(() => f.store.load(), SyntaxError);
  assert.equal(readFileSync(f.store.path, "utf8"), "{broken");
  assert.equal(f.logs.filter((l) => l.event === "state_load_failed").length, variants.length + 1);
});

test("保存失敗を記録し、直前の状態を壊さず一時ファイルを残さない", (t) => {
  const f = fixture(t);
  const state = f.create().state();
  const before = readFileSync(f.store.path, "utf8");
  const circular = { ...state };
  (circular as unknown as { beliefs: unknown }).beliefs = circular;
  assert.throws(() => f.store.save(circular), /circular/i);
  assert.equal(readFileSync(f.store.path, "utf8"), before);
  rmSync(f.store.path);
  mkdirSync(f.store.path);
  assert.throws(() => f.store.save(state));
  assert.ok(statSync(f.store.path).isDirectory());
  assert.deepEqual(readdirSync(f.directory), ["state.json"]);
  assert.equal(f.logs.filter((l) => l.event === "state_save_failed").length, 2);
});

test("状態を保存できなければ未保存の入力の評価や実行へ進まない", (t) => {
  const f = fixture(t);
  let fail = false;
  const agent = f.create({ saveState: (state: AgentState) => {
    if (fail) throw new Error("disk full");
    f.store.save(state);
  } });
  fail = true;
  assert.throws(() => agent.userMessage("未保存の入力"), StateSaveError);
  assert.equal(f.evaluations.length, 0);
  assert.ok(!f.store.load()!.beliefs.some((b) => b.text.includes("未保存の入力")));
});

test("発話中の保存失敗はツール失敗に置き換えず、配信を止めて呼び出し元へ伝える", async (t) => {
  const f = fixture(t);
  let delivered = "";
  const agent = f.create({
    models: {
      continueIntention: async () => ({ action: "hold", confidence: 1, probabilities: [] }),
      appraise: async () => [],
      decide: async () => ({ intentionId: "speak", confidence: 1, probabilities: [] }),
      act: async () => ({ name: "emit_message", arguments: { text: "こんにちは" } }),
    },
    initialDesires: [{ text: "会話", baseline: 0.5, tickThreshold: 0.4, returnSeconds: 60, induceAmount: 0.3, satisfyAmount: 0.4 }],
    emit: (event) => { if (event.type === "delta") delivered += event.delta; },
    saveState: (state) => {
      if (state.history.some((h) => h.type === "intention" && h.output !== "")) throw new Error("disk full");
      f.store.save(state);
    },
  });
  agent.userMessage("やあ");
  await assert.rejects(agent.idle(), StateSaveError);
  assert.equal(delivered, "");
  assert.equal(f.logs.some((log) => log.event === "intention_end"), false);
});

const research: AgentState["intentions"][number] = {
  id: "read", text: "資料を読む", means: "research", tools: ["browse_page"], modes: [],
};
const article = { url: "https://example.org/tea", title: "お茶", text: "記事の本文", truncated: false, links: [] };

test("旧状態へのブラウザ I の追加は一度だけで、会話や選択中の I を保つ", (t) => {
  const f = fixture(t);
  const old = { ...f.create().state(), version: 3, activeIntentionId: "speak" };
  writeFileSync(f.store.path, JSON.stringify(old));
  const migrated = f.store.load(() => [research])!;
  assert.deepEqual(migrated.intentions, [...old.intentions, research]);
  assert.equal(migrated.activeIntentionId, "speak");
  assert.deepEqual(migrated.history, old.history);
  f.store.save(migrated);
  assert.deepEqual(f.store.load(() => [research]), migrated);
});

test("調査結果は外部の観測として再評価・永続化し、中断後に届いた本文は取り込まない", async (t) => {
  for (const interrupt of [false, true]) {
    const f = fixture(t);
    const started = Promise.withResolvers<void>();
    const agent = f.create({
      initialIntentions: [research],
      initialDesires: [{ baseline: 1, returnSeconds: 60, tickThreshold: 0.5, satisfyAmount: 0.1, induceAmount: 0.1, text: "調べたい" }],
      models: {
        ...f.models, decide: async () => ({ intentionId: research.id, confidence: 1, probabilities: [] }),
        act: async () => ({ name: "browse_page", arguments: { url: article.url } }),
        continueIntention: async () => ({ action: "finish", confidence: 1, probabilities: [] }),
      },
      browse: async (url, signal) => {
        assert.equal(url, article.url);
        started.resolve();
        if (interrupt) await new Promise<void>((resolve) => signal.addEventListener("abort", () => resolve(), { once: true }));
        return article;
      },
    });
    agent.userMessage(article.url);
    await started.promise;
    if (interrupt) agent.userMessage("読むのをやめて");
    await agent.idle();
    const state = f.store.load()!;
    const observed = state.beliefs.filter((b) => b.source === "external");
    assert.equal(observed.length, interrupt ? 0 : 1);
    if (!interrupt) {
      assert.ok(observed[0].text.includes(article.url) && observed[0].text.includes(article.text));
      assert.ok(f.evaluations.some((ctx) => ctx.observation?.type === "page_read" && ctx.observedBeliefs[0].id === observed[0].id));
    }
    assert.ok(state.history.some((h) => h.type === "intention" && h.call?.name === "browse_page" && h.status === (interrupt ? "interrupted" : "completed")));
    assert.equal(state.lastAgentOutputAt, null);
  }
});
