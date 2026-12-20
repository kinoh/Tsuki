import assert from "node:assert/strict";
import { mkdirSync, mkdtempSync, readFileSync, readdirSync, rmSync, statSync, writeFileSync } from "node:fs";
import { homedir } from "node:os";
import { join } from "node:path";
import { test, type TestContext } from "node:test";
import { Agent, HISTORY_TAIL, StateSaveError, type AgentOptions, type AgentState, type EvaluationContext, type Models } from "../src/agent.ts";
import { Clock } from "../src/clock.ts";
import { judge } from "./judgment.ts";
import { StateStore } from "../src/state-store.ts";

const endActivity = { name: "end_activity", arguments: {} } as const;

function fixture(t: TestContext, options: { throttleMs?: number; expectSaveFailure?: boolean } = {}) {
  const parent = join(homedir(), ".local/state/tsuki/tests");
  mkdirSync(parent, { recursive: true });
  const directory = mkdtempSync(join(parent, "persistence-"));
  const logs: { event: string; data: Record<string, unknown> }[] = [];
  const logger = { log: (event: string, data: Record<string, unknown>) => logs.push({ event, data }) };
  const store = new StateStore(directory, logger, options);
  t.after(async () => {
    try {
      if (options.expectSaveFailure) await assert.rejects(store.flush(), StateSaveError);
      else await store.flush();
    } finally {
      rmSync(directory, { recursive: true, force: true });
    }
  });
  let now = Date.parse("2026-11-16T12:00:00Z");
  const evaluations: EvaluationContext[] = [];
  const fatal: StateSaveError[] = [];
  const models: Models = {
    perceive: async (input) => input.images.map(() => "湯気の立つ紅茶"),
    appraise: async (ctx) => {
      evaluations.push(ctx);
      const effect = ctx.input.type === "user_message" ? "induced" : "satisfied";
      return ctx.desires.map((d) => ({
        desireId: d.id, effect, confidence: 1, probabilities: [{ effect, probability: 1 }],
      }));
    },
    decide: async (ctx) => {
      evaluations.push(ctx);
      return judge(ctx, "wake");
    },
    act: async (ctx) => ctx.trigger.type === "tick" ? { name: "emit_message", arguments: { text: "こんにちは" } } : endActivity,
  };
  const create = (overrides: Partial<AgentOptions> = {}) => {
    const agent = new Agent({
      browse: async () => { throw new Error("unexpected browser action"); },
      readMcp: async () => { throw new Error("unexpected MCP read"); },
      clock: new Clock(() => now, false), models, logger,
      initialBeliefs: [{ id: "memory", text: "お茶が好き", recordedAt: "2026-02-09", keys: ["お茶"] }],
      initialDesires: [{
        id: "desire", text: "会話したい", baseline: 0.2, returnSeconds: 60, tickThreshold: 0.65,
        induceAmount: 0.234567, satisfyAmount: 0.4, activatedBy: ["呼びかけ"], satisfiedBy: ["返答"],
      }],
      outputCharsPerSecond: 10000, emit() {}, store,
      workingMemoryChars: 100000, recallLimits: { maxBeliefs: 20, maxChars: 6000 }, traceLimit: 1000,
      ...overrides,
    });
    if (!("store" in overrides)) store.bind(() => agent.state(), (error) => fatal.push(error));
    return agent;
  };
  /** 与えた状態をそのまま保存する */
  const save = async (state: AgentState) => {
    store.bind(() => state, (error) => fatal.push(error));
    store.requestSave("now");
    await store.flush();
  };
  return { directory, store, logs, models, evaluations, fatal, create, save, advance: (ms: number) => { now += ms; } };
}

test("B の属性と丸め前の D を保存し、停止中の実時間を含めて復元する", async (t) => {
  const f = fixture(t);
  assert.equal(f.store.load(), undefined);
  const agent = f.create();
  agent.userMessage("こんにちは");
  await agent.idle();
  await f.store.flush();
  const { state } = f.store.load()!;
  assert.deepEqual(state, agent.state());
  assert.ok(Math.abs(state.desires[0].level - 0.434567) < 1e-12);
  assert.equal(agent.snapshot().desires[0].level, 0.435);
  assert.equal(statSync(f.store.path).mode & 0o777, 0o600);
  assert.equal((state as unknown as Record<string, unknown>).clock, undefined);
  f.advance(60_000);
  const restored = f.create({ restoredState: state, initialBeliefs: ["復元時には追加しない"], store: undefined });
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
  assert.deepEqual(restored.snapshot().history.at(-1)?.type, "execution");
});

test("version 1 の運用状態から最後の観測時刻を復元し、元の D の設定を引き継ぐ", async (t) => {
  const f = fixture(t);
  const agent = f.create();
  agent.userMessage("こんにちは");
  await agent.idle();
  await f.store.flush();
  f.advance(40_000);
  const { lastBeliefChangeAt, ...prior } = agent.state();
  writeFileSync(f.store.path, JSON.stringify({ ...prior, version: 1, activeIntentionId: null }));
  const { state: migrated } = f.store.load()!;
  assert.equal(migrated.lastBeliefChangeAt, lastBeliefChangeAt);
  assert.deepEqual(migrated.desires, prior.desires);
  const restored = f.create({ restoredState: migrated, store: undefined });
  assert.ok(restored.snapshot().desires[0].actionThreshold < 0.65);
  assert.equal(f.store.load()!.state.version, 6);
  assert.ok(f.logs.some((entry) => entry.event === "state_migrated"));
});

test("個別量を指定した充足条件と従来の文字列条件を一緒に保存・復元できる", async (t) => {
  const f = fixture(t);
  const state = f.create({ store: undefined }).state();
  state.desires[0].satisfiedBy = [{ when: "続きを返す", amount: 0.1 }, "十分話せた"];
  await f.save(state);
  assert.deepEqual(f.create({ restoredState: f.store.load()!.state, store: undefined }).state().desires, state.desires);
  writeFileSync(f.store.path, JSON.stringify({ ...state, desires: [{ ...state.desires[0], satisfiedBy: [{ when: "返事" }] }] }));
  assert.throws(() => f.store.load(), /satisfiedBy\[0\].amount/);
});

test("配信途中の状態は中断として復元し、全文やツールを再配信しない", async (t) => {
  const f = fixture(t);
  let midDelivery: AgentState | undefined;
  let executionCalls = 0;
  const models: Models = {
    ...f.models,
    appraise: async (ctx) => ctx.desires.map((d) => {
      const effect = ctx.input.type === "user_message" ? "induced" : "satisfied";
      return { desireId: d.id, effect, confidence: 1, probabilities: [{ effect, probability: 1 }] };
    }),
    decide: async (ctx) => judge(ctx, "wake"),
    act: async (ctx) => { if (ctx.trigger.type === "belief_update") return endActivity; executionCalls++; return { name: "emit_message", arguments: { text: "こんにちは" } }; },
  };
  let agent: Agent | undefined = undefined;
  agent = f.create({
    models,
    initialDesires: [{ text: "会話", baseline: 0.5, tickThreshold: 0.65, returnSeconds: 60, induceAmount: 0.3, satisfyAmount: 0.4 }],
    // 1 文字目が届いた時点で止まった運用状態
    emit: (event) => { if (event.type === "delta" && !midDelivery) midDelivery = agent!.state(); },
  });
  agent.userMessage("やあ");
  await agent.idle();
  assert.ok(midDelivery);
  const recovered = f.create({ restoredState: midDelivery, models, store: undefined });
  await recovered.idle();
  assert.equal(executionCalls, 1);
  assert.equal(recovered.snapshot().execution, null);
  assert.equal(recovered.arousal, "high");
  const entry = recovered.snapshot().history.find((h) => h.type === "execution");
  assert.equal(entry?.type, "execution");
  if (entry?.type === "execution") {
    assert.equal(entry.status, "interrupted");
    assert.equal(entry.output, "こ");
    assert.ok(entry.endedAt);
  }
  const belief = recovered.snapshot().beliefs.find((b) => b.source === "action");
  assert.match(belief?.text ?? "", /「こ」まで発話して中断/);
  assert.ok(!belief?.text.includes("こんにちは"));
  assert.ok(f.logs.some((log) => log.event === "execution_recovered"));
});

test("保存中に flush を呼んでも同じ状態を二重に保存しない", async (t) => {
  const f = fixture(t);
  const state = f.create({ store: undefined }).state();
  const started = Promise.withResolvers<void>();
  let snapshots = 0;
  f.store.bind(() => {
    snapshots++;
    started.resolve();
    return state;
  }, (error) => f.fatal.push(error));
  f.store.requestSave("now");
  await started.promise;
  await f.store.flush();
  await new Promise((resolve) => setImmediate(resolve));
  assert.equal(snapshots, 1);
  assert.deepEqual(f.store.load()!.state, state);
});

test("配信中の保存は間引き、判断の前には観測を必ず保存する", async (t) => {
  const f = fixture(t, { throttleMs: 40 });
  const text = "あ".repeat(300);
  const agent = f.create({
    models: { ...f.models, act: async (ctx) => ctx.trigger.type === "belief_update" ? endActivity : { name: "emit_message", arguments: { text } } },
    initialDesires: [{ text: "会話", baseline: 0.5, tickThreshold: 0.4, returnSeconds: 60, induceAmount: 0.3, satisfyAmount: 0.4 }],
    outputCharsPerSecond: 1000,
  });
  agent.userMessage("長く話して");
  await agent.idle();
  await f.store.flush();
  const saves = f.logs.filter((log) => log.event === "state_saved").length;
  assert.ok(saves < text.length / 4, `saved ${saves} times for ${text.length} characters`);
  // 発話の観測の評価は、その発話の全文を保存した後に始まる。
  const evaluation = f.logs.findLastIndex((log) => log.event === "evaluation_start");
  const savedBefore = f.logs.slice(0, evaluation).findLast((log) => log.event === "state_saved");
  assert.ok(savedBefore);
  assert.ok(f.store.load()!.state.history.some(h => h.type === "execution" && h.output === text));
});

test("不正な保存状態を初期データで上書きしない", async (t) => {
  const f = fixture(t);
  const valid = f.create({ store: undefined }).state();
  const variants: [unknown, RegExp][] = [
    [null, /state/],
    [{ ...valid, lastBeliefChangeAt: null }, /lastBeliefChangeAt/],
    [{ ...valid, version: 7 }, /version/],
    [{ ...valid, savedAt: "invalid" }, /savedAt/],
    [{ ...valid, beliefs: [valid.beliefs[0], valid.beliefs[0]] }, /duplicate/],
    [{ ...valid, beliefs: [{ ...valid.beliefs[0], source: "unknown" }] }, /source/],
    [{ ...valid, desires: [{ ...valid.desires[0], level: 2 }] }, /level/],
    [{ ...valid, desires: [{ ...valid.desires[0], returnSeconds: 0 }] }, /returnSeconds/],
    [{ ...valid, activationId: 123 }, /activationId/],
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

test("保存失敗を記録して以後の書き込みを止め、直前の状態を壊さず一時ファイルを残さない", async (t) => {
  const f = fixture(t, { expectSaveFailure: true });
  const state = f.create({ store: undefined }).state();
  await f.save(state);
  const before = readFileSync(f.store.path, "utf8");
  const circular = { ...state };
  (circular as unknown as { beliefs: unknown }).beliefs = circular;
  await assert.rejects(f.save(circular), StateSaveError);
  assert.equal(readFileSync(f.store.path, "utf8"), before);
  assert.equal(f.fatal.length, 1);
  assert.match(String((f.fatal[0].cause as Error).message), /circular/i);
  await assert.rejects(f.store.flush(), StateSaveError);
  assert.deepEqual(readdirSync(f.directory).sort(), ["journal", "state.json"]);
  assert.equal(f.logs.filter((l) => l.event === "state_save_failed").length, 1);
});

test("状態を保存できなければ未保存の入力の評価や実行へ進まない", async (t) => {
  const f = fixture(t, { expectSaveFailure: true });
  const agent = f.create();
  await f.store.flush();
  rmSync(f.store.path);
  mkdirSync(f.store.path);
  agent.userMessage("未保存の入力");
  await assert.rejects(agent.idle(), StateSaveError);
  assert.equal(f.evaluations.length, 0);
  assert.equal(f.fatal.length, 1);
  assert.ok(statSync(f.store.path).isDirectory());
});

const article = { url: "https://example.org/tea", title: "お茶", text: "記事の本文", truncated: false, links: [] };

test("旧状態の継続中の会話を高覚醒で復元し、確定した履歴をジャーナルへ移す", async (t) => {
  const f = fixture(t);
  const valid = f.create({ store: undefined }).state();
  const history: AgentState["history"] = Array.from({ length: HISTORY_TAIL + 10 }, (_, i) => ({
    type: "user_input", at: new Date(Date.parse("2026-10-31T23:59:30Z") + i * 1000).toISOString(), text: `発言${i}`,
  }));
  const old = { ...valid, version: 3, activeIntentionId: "speak", history };
  writeFileSync(f.store.path, JSON.stringify(old));
  const { state: migrated } = f.store.load()!;
  assert.ok(migrated.activationId);
  assert.deepEqual(migrated.history, history.slice(-HISTORY_TAIL));
  assert.equal(JSON.parse(readFileSync(f.store.path, "utf8")).version, 6);
  assert.deepEqual(readdirSync(f.store.journalDirectory).sort(), ["2026-10.jsonl", "2026-11.jsonl"]);
  // 再読み込みで覚醒期間の ID と履歴を保つ。
  assert.deepEqual(f.store.load()!.state, migrated);
  assert.deepEqual(await f.store.readHistory(null, 1000), history);
  assert.deepEqual(await f.store.readHistory(history[20].at, 5), history.slice(15, 20));
});

test("確定した会話はジャーナルに残り、state と画面には直近だけを置く", async (t) => {
  const f = fixture(t);
  const agent = f.create({
    initialDesires: [{ text: "会話", baseline: 1, tickThreshold: 0.5, returnSeconds: 60, induceAmount: 0.3, satisfyAmount: 0 }],
    models: f.models,
  });
  for (let i = 0; i < 30; i++) {
    agent.userMessage(`話題${i}`);
    await agent.idle();
    f.advance(1000);
  }
  await f.store.flush();
  const { state } = f.store.load()!;
  assert.equal(state.history.length, HISTORY_TAIL);
  assert.deepEqual(agent.snapshot().history, state.history);
  const all = await f.store.readHistory(null, 1000);
  assert.equal(all.filter((h) => h.type === "user_input").length, 30);
  assert.equal(all.filter((h) => h.type === "execution").length, 30);
  assert.ok(all.every((h) => h.type === "user_input" || h.status !== "running"));
  assert.deepEqual(all.slice(-HISTORY_TAIL), state.history);
});

test("作業記憶の予算を超えた B は古い順に長期記憶へ移り、思い出すと作業記憶へ戻る", async (t) => {
  const f = fixture(t);
  let query = "ほうじ茶";
  const agent = f.create({
    workingMemoryChars: 120,
    initialDesires: [{ text: "会話", baseline: 1, tickThreshold: 0.5, returnSeconds: 60, induceAmount: 0.3, satisfyAmount: 0 }],
    initialBeliefs: [
      { id: "tea", text: "ユーザーはＨＯＵＪＩ茶をよく飲む", recordedAt: "2026-02-09", keys: ["ほうじ茶"] },
      { id: "cat", text: "ユーザーは猫を飼っている", recordedAt: "2026-02-10", keys: ["ペット"] },
    ],
    models: {
      ...f.models,
      act: async (ctx) => ctx.trigger.type === "belief_update" ? endActivity
        : ctx.trigger.type === "user_message" && /何だっけ|覚えてる/.test(ctx.trigger.text)
        ? { name: "recall", arguments: { query } }
        : { name: "emit_message", arguments: { text: "うん" } },
    },
  });
  const working = () => agent.snapshot().beliefs.map((b) => b.id);
  for (const text of ["今日は雨で、窓の外がずっと灰色だね", "明日は晴れるといいなあ、洗濯したいし"]) {
    agent.userMessage(text);
    await agent.idle();
  }
  assert.ok(!working().includes("tea"));
  assert.ok(agent.snapshot().memory.usedChars <= 120 || f.logs.some((l) => l.event === "working_memory_over_budget"));
  assert.ok(agent.snapshot().memory.archivedBeliefs > 0);
  await f.store.flush();
  const archived = f.store.load()!.archive.map((b) => b.id);
  assert.ok(archived.includes("tea"));

  // keys の語句で、全角・半角の違いを越えて見つかる。
  agent.userMessage("前に好きって言ってたお茶、何だっけ");
  await agent.idle();
  assert.ok(working().includes("tea"));
  const observed = f.evaluations.findLast((ctx) => ctx.observation?.type === "recalled");
  assert.ok(observed?.observation?.type === "recalled");
  assert.deepEqual(observed.observation.recall.beliefIds, ["tea"]);
  assert.deepEqual(observed.observedBeliefs.map((b) => b.id).slice(1), ["tea"]);
  assert.match(observed.observedBeliefs[0].text, /「ほうじ茶」で思い出そうとして、1件を思い出した/);

  query = "存在しない話題";
  agent.userMessage("あれ覚えてる？");
  await agent.idle();
  const missing = f.evaluations.findLast((ctx) => ctx.observation?.type === "recalled");
  assert.match(missing!.observedBeliefs[0].text, /何も思い出せなかった/);

  // 再起動後も長期記憶を引き継ぎ、作業記憶にある B を重複させない。
  await f.store.flush();
  const loaded = f.store.load()!;
  const restarted = f.create({ restoredState: loaded.state, archivedBeliefs: loaded.archive, store: undefined, workingMemoryChars: 120 });
  const workingIds = restarted.snapshot().beliefs.map((b) => b.id);
  assert.ok(workingIds.includes("tea"));
  assert.equal(restarted.snapshot().memory.archivedBeliefs + workingIds.length,
    new Set([...loaded.archive.map((b) => b.id), ...loaded.state.beliefs.map((b) => b.id)]).size);
});

test("調査結果は外部の観測として再評価・永続化し、中断後に届いた本文は取り込まない", async (t) => {
  for (const interrupt of [false, true]) {
    const f = fixture(t);
    const started = Promise.withResolvers<void>();
    const agent = f.create({
      initialDesires: [{ baseline: 1, returnSeconds: 60, tickThreshold: 0.5, satisfyAmount: 0.1, induceAmount: 0.1, text: "調べたい" }],
      models: {
        ...f.models,
        act: async (ctx) => ctx.trigger.type === "user_message" && ctx.trigger.text === article.url
          ? { name: "browse_page", arguments: { url: article.url } }
          : endActivity,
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
    await f.store.flush();
    const { state } = f.store.load()!;
    const observed = state.beliefs.filter((b) => b.source === "external");
    assert.equal(observed.length, interrupt ? 0 : 1);
    if (!interrupt) {
      assert.ok(observed[0].text.includes(article.url) && observed[0].text.includes(article.text));
      assert.ok(f.evaluations.some((ctx) => ctx.observation?.type === "page_read" && ctx.observedBeliefs[0].id === observed[0].id));
    }
    assert.ok(state.history.some((h) => h.type === "execution" && h.call?.name === "browse_page" && h.status === (interrupt ? "interrupted" : "completed")));
    assert.equal(state.lastAgentOutputAt, null);
  }
});

test("画像は認識した説明を B に残し、その入力への判断と実行には画像の ID を渡す。後続の入力は順番を守る", async (t) => {
  const f = fixture(t);
  const perceived = Promise.withResolvers<string[]>();
  const executed: { trigger: unknown }[] = [];
  const agent = f.create({
    models: {
      ...f.models,
      perceive: () => perceived.promise,
      act: async (ctx) => { if (ctx.trigger.type === "belief_update") return endActivity; executed.push({ trigger: ctx.trigger }); return { name: "emit_message", arguments: { text: "いいね" } }; },
    },
  });
  agent.userMessage("これ見て", ["a".repeat(64)]);
  agent.userMessage("どう？");
  await new Promise((resolve) => setImmediate(resolve));
  assert.equal(f.evaluations.length, 0);
  perceived.resolve(["湯気の立つ紅茶"]);
  await agent.idle();
  const first = f.evaluations.find((ctx) => ctx.observation?.type === "user_message");
  assert.ok(first?.observation?.type === "user_message");
  assert.deepEqual(first.observation.images, ["a".repeat(64)]);
  assert.match(first.observedBeliefs[0].text, /ユーザーは「これ見て」と発言し、画像を1枚見せた。画像1: 湯気の立つ紅茶/);
  const order = f.evaluations.filter((ctx) => ctx.observation?.type === "user_message").map((ctx) => (ctx.observation as { text: string }).text);
  assert.deepEqual([...new Set(order)], ["これ見て", "どう？"]);
  assert.deepEqual(agent.snapshot().history[0], { type: "user_input", at: agent.snapshot().history[0].at, text: "これ見て", images: ["a".repeat(64)] });
  assert.ok(f.logs.some((l) => l.event === "perception_completed"));
});

test("画像を認識できなかったことも観測として残す", async (t) => {
  const f = fixture(t);
  const agent = f.create({ models: { ...f.models, perceive: async () => { throw new Error("model unavailable"); } } });
  agent.userMessage("", ["b".repeat(64)]);
  await agent.idle();
  const belief = f.evaluations.find((ctx) => ctx.observation?.type === "user_message")?.observedBeliefs[0];
  assert.equal(belief?.text, "ユーザーは画像を1枚見せたが、画像の内容を認識できなかった。");
  assert.ok(f.logs.some((l) => l.event === "perception_failed" && l.data.message === "model unavailable"));
});

test("同じ覚醒期間に資料を読み、その結果を使って発話し、heartbeat を受けて自分で低覚醒へ戻る", async (t) => {
  const f = fixture(t);
  const actions: string[] = [];
  const agent = f.create({
    initialDesires: [],
    browse: async (url) => { assert.equal(url, article.url); return article; },
    models: {
      ...f.models,
      decide: async () => assert.fail("資料の結果と heartbeat は直接応答側に届く"),
      act: async (ctx) => {
        actions.push(ctx.feedback?.type ?? ctx.trigger.type);
        if (ctx.trigger.type === "heartbeat") return endActivity;
        if (ctx.feedback?.type === "page_read") return { name: "emit_message", arguments: { text: ctx.feedback.page.text } };
        if (ctx.feedback?.type === "agent_utterance") return { name: "wait_for_input", arguments: endActivity.arguments };
        return { name: "browse_page", arguments: { url: article.url } };
      },
    },
  });
  agent.userMessage(article.url);
  await agent.idle();
  assert.deepEqual(actions, ["user_message", "page_read", "agent_utterance"]);
  const steps = agent.snapshot().history.filter(h => h.type === "execution");
  assert.deepEqual(steps.map(s => s.call?.name), ["browse_page", "emit_message", "wait_for_input"]);
  assert.ok(steps[0].activationId);
  assert.equal(new Set(steps.map(s => s.activationId)).size, 1);
  assert.equal(steps[1].output, article.text);
  assert.equal(agent.arousal, "high");
  agent.heartbeat();
  await agent.idle();
  assert.equal(agent.arousal, "low");
  agent.heartbeat();
  await agent.idle();
  assert.deepEqual(actions, ["user_message", "page_read", "agent_utterance", "heartbeat"]);
});

test("割り込みを見送った入力を復元し、次の heartbeat で画像を含め一度だけ届ける", async (t) => {
  const f = fixture(t);
  const wait = { name: "wait_for_input", arguments: {} } as const;
  const agent = f.create({ models: {
    ...f.models, decide: async (ctx) => judge(ctx, "defer"), act: async () => wait,
  } });
  agent.userMessage("ここで待って");
  await agent.idle();
  const images = ["a".repeat(64)];
  agent.userMessage("これも", images);
  await agent.idle();
  await f.store.flush();
  const { state } = f.store.load()!;
  assert.equal(state.pendingMessages.length, 1);
  const received: string[][] = [];
  const restored = f.create({ restoredState: state, models: { ...f.models, act: async (ctx) => {
    assert.equal(ctx.trigger.type, "heartbeat");
    received.push(ctx.messages.flatMap(m => m.images ?? []));
    return received.length === 1 ? wait : endActivity;
  } } });
  restored.heartbeat();
  await restored.idle();
  restored.heartbeat();
  await restored.idle();
  assert.deepEqual(received, [images, []]);
  assert.equal(restored.arousal, "low");
});

test("生成が進行中でも割り込みを判定し、古い生成が遅れて完了してもツールを実行しない", async (t) => {
  const f = fixture(t);
  const started = Promise.withResolvers<void>();
  const aborted = Promise.withResolvers<void>();
  const agent = f.create({ initialDesires: [], models: { ...f.models,
    act: async (ctx, signal) => {
      if (ctx.messages.length === 1 && ctx.messages[0].text === "読んで") {
        signal.addEventListener("abort", () => aborted.resolve(), { once: true });
        started.resolve();
        await aborted.promise;
        return { name: "emit_message", arguments: { text: "古い返事" } };
      }
      assert.deepEqual(ctx.messages.map(m => m.text), ["読んで", "もういいよ"]);
      return endActivity;
    },
  } });
  agent.userMessage("読んで");
  await started.promise;
  agent.userMessage("もういいよ");
  await agent.idle();
  assert.equal(agent.arousal, "low");
  assert.equal(agent.snapshot().history.some(h => h.type === "execution" && h.output.length), false);
  assert.ok(f.logs.some(l => l.event === "decision"));
});

test("旧ジャーナルの発話も /history と同じ実行形式で読める", async (t) => {
  const f = fixture(t);
  const at = "2026-11-16T12:00:00.000Z";
  const entry = { type: "intention", id: "previous", intentionId: "speak", at, endedAt: at, status: "completed",
    trigger: { type: "user_message", text: "お茶は？" }, call: { name: "emit_message", arguments: { text: "紅茶" } }, output: "紅茶" };
  writeFileSync(join(f.store.journalDirectory, "2026-11.jsonl"), JSON.stringify({ entry }) + "\n");
  const [restored] = await f.store.readHistory(null, 10);
  assert.ok(restored.type === "execution");
  assert.equal(restored.output, "紅茶");
  assert.equal(restored.id, entry.id);
});

test("終了の生成中に届いた新しい呼びかけは、新しい覚醒期間へ引き継ぐ", async (t) => {
  const f = fixture(t);
  const first = Promise.withResolvers<void>();
  const release = Promise.withResolvers<void>();
  const deferred = Promise.withResolvers<void>();
  const messages: string[][] = [];
  const agent = f.create({ initialDesires: [], models: { ...f.models,
    decide: async (ctx) => { deferred.resolve(); return judge(ctx, "defer"); },
    act: async (ctx) => {
      messages.push(ctx.messages.map(m => m.text));
      if (messages.length === 1) { first.resolve(); await release.promise; }
      return endActivity;
    },
  } });
  agent.userMessage("ここまで");
  await first.promise;
  agent.userMessage("もうひとつ");
  await deferred.promise;
  release.resolve();
  await agent.idle();
  assert.deepEqual(messages, [["ここまで"], ["もうひとつ"]]);
  assert.equal(new Set(agent.snapshot().history.filter(h => h.type === "execution").map(h => h.activationId)).size, 2);
  assert.equal(agent.arousal, "low");
});

test("v5 の保存状態は発話本文と ID を保って一度だけ高覚醒へ移行する", async (t) => {
  const f = fixture(t);
  const initial = f.create({ store: undefined }).state();
  const entry = { type: "intention", id: "previous", intentionId: "talk", at: initial.savedAt, endedAt: initial.savedAt,
    trigger: { type: "belief_update" }, call: { name: "emit_message", arguments: { text: "またあとで" } },
    status: "completed", output: "またあとで" };
  const { activationId, pendingMessages, ...common } = initial;
  const legacy = { ...common, version: 5, lastReviewAt: Date.parse(initial.savedAt), history: [entry],
    activeIntentionId: "talk", intentions: [{ id: "talk", text: "話す", means: "speech", tools: ["emit_message"], modes: [] }] };
  writeFileSync(f.store.path, JSON.stringify(legacy));
  const { state } = f.store.load()!;
  assert.ok(state.activationId);
  const step = state.history[0];
  assert.ok(step.type === "execution");
  assert.deepEqual([step.id, step.output], [entry.id, entry.output]);
  assert.deepEqual(f.store.load()!.state, state);
});

test("reflect の気づきを評価し、返答に使い、再起動後も元の B を思い出せる", async (t) => {
  const f = fixture(t);
  const insight = "お茶を飲むとほっとするのかもしれない";
  const agent = f.create({ models: { ...f.models, act: async (ctx) => {
    if (ctx.trigger.type === "user_message") return { name: "reflect", arguments: { beliefs: [insight], archive: ["b1"] } };
    if (ctx.feedback?.type === "reflected") {
      const thought = ctx.beliefs.find((b) => b.source === "reflection");
      if (thought && !ctx.beliefs.some((b) => b.id === "memory")) return { name: "emit_message", arguments: { text: thought.text } };
    }
    return endActivity;
  } } });
  agent.userMessage("今日もお茶で一息ついた");
  await agent.idle();
  const appraisal = f.evaluations.filter((ctx) => ctx.observation?.type === "reflected");
  assert.deepEqual(appraisal.map((ctx) => ctx.observedBeliefs.map((b) => b.text)), [[insight]]);
  assert.ok(agent.snapshot().history.some((e) => e.type === "execution" && e.output === insight));
  await f.store.flush();
  const { state, archive } = f.store.load()!;
  assert.ok(state.beliefs.some((b) => b.source === "reflection" && b.text === insight));
  const restored = f.create({ restoredState: state, archivedBeliefs: archive, store: undefined,
    models: { ...f.models, act: async (ctx) => ctx.feedback?.type === "recalled" ? endActivity
      : { name: "recall", arguments: { query: "お茶" } } } });
  restored.userMessage("前のこと覚えてる？");
  await restored.idle();
  assert.ok(restored.snapshot().beliefs.some((b) => b.id === "memory"));
});

test("reflect に存在しない参照が混じったら一部だけを退避したり気づきを追加したりしない", async (t) => {
  const f = fixture(t);
  const agent = f.create({ models: { ...f.models, act: async (ctx) => ctx.trigger.type === "user_message"
    ? { name: "reflect", arguments: { beliefs: ["不成立"], archive: ["b1", "b999"] } } : endActivity } });
  agent.userMessage("考えて");
  await agent.idle();
  const { beliefs, history } = agent.snapshot();
  assert.ok(history.some((e) => e.type === "execution" && e.call?.name === "reflect" && e.status === "failed"));
  assert.ok(beliefs.some((b) => b.id === "memory"));
  assert.ok(!beliefs.some((b) => b.source === "reflection"));
});

test("退避だけの reflect は D を再評価せず発話なしで活動を終えられる", async (t) => {
  const f = fixture(t);
  const agent = f.create({ models: { ...f.models, act: async (ctx) => ctx.trigger.type === "user_message"
    ? { name: "reflect", arguments: { beliefs: [], archive: ["b1"] } } : endActivity } });
  agent.userMessage("整理して");
  await agent.idle();
  const snapshot = agent.snapshot();
  assert.equal(snapshot.memory.archivedBeliefs, 1);
  assert.equal(snapshot.arousal, "low");
  assert.deepEqual(snapshot.history.flatMap((e) => e.type === "execution" ? [e.call?.name] : []), ["reflect", "end_activity"]);
  assert.equal(f.evaluations.filter((ctx) => ctx.observation?.type === "reflected").length, 0);
});
