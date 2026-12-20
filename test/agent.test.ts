import assert from "node:assert/strict";
import { test } from "node:test";
import { Clock } from "../src/clock.ts";
import {
  Agent,
  decisionFrom,
  type AgentEvent,
  type DesireAppraisal,
  type EvaluationContext,
  type SelectionContext,
  type DesireConfig,
  type DesireEffect,
  type Observation,
  type ExecutionEntry,
  type Models,
  type JudgmentAnswer,
  type ExecutionContext,
} from "../src/agent.ts";
import { judge } from "./judgment.ts";

const endActivity = { name: "end_activity", arguments: {} } as const;


/** 発話の途中で止めておける実行系のスタブ */
function gate() {
  let open!: () => void;
  const opened = new Promise<void>((resolve) => (open = resolve));
  return { opened, open };
}

const desire = (partial: Partial<DesireConfig> = {}): DesireConfig => ({
  text: "ユーザーとコミュニケーションを取りたい",
  baseline: 0.5,
  returnSeconds: 3600,
  tickThreshold: 0.65,
  satisfyAmount: 0.4,
  induceAmount: 0.3,
  ...partial,
});

type DecisionContext = SelectionContext;
type AppraisalContext = EvaluationContext & { observation: Observation };
type Appraise = (ctx: AppraisalContext) => Promise<DesireAppraisal[]>;

/** 観測をどの D にも同じ結果で判定する評価器のスタブ */
const appraiseAs =
  (effect: DesireEffect, probability = 1): Appraise =>
  async (ctx) =>
    ctx.desires.map((d) => ({
      desireId: d.id,
      effect,
      confidence: probability,
      probabilities: [
        { effect, probability },
        ...(probability < 1 ? [{ effect: "none" as const, probability: 1 - probability }] : []),
      ],
    }));

/** 観測の評価と意図の選択を記録するスタブ */
type TestModels = {
  respond: (ctx: ExecutionContext, signal: AbortSignal) => AsyncIterable<string>;
  decide: (ctx: DecisionContext) => Promise<JudgmentAnswer[]>;
  appraise?: Appraise;
};

export const memoryOptions = { workingMemoryChars: 100000, recallLimits: { maxBeliefs: 20, maxChars: 6000 }, traceLimit: 1000 };

function setup(testModels: TestModels, desires: DesireConfig[] = [desire()], outputCharsPerSecond = 1000) {
  const appraise = testModels.appraise ?? ((ctx: AppraisalContext) =>
    appraiseAs(ctx.input.type === "user_message" ? "induced" : "satisfied")(ctx));
  const evaluations: EvaluationContext[] = [];
  const models: Models = {
    perceive: async (input) => input.images.map((id) => `画像 ${id} の説明`),
    act: async (ctx, signal) => {
      if (ctx.trigger.type === "belief_update") return endActivity;
      let text = "";
      for await (const delta of testModels.respond(ctx, signal)) text += delta;
      return text ? { name: "emit_message", arguments: { text } } : endActivity;
    },
    appraise: async (ctx) => {
      evaluations.push(ctx);
      assert.ok(ctx.observation);
      return appraise({ ...ctx, observation: ctx.observation });
    },
    decide: testModels.decide,
  };
  const events: AgentEvent[] = [];
  const logs: { event: string; data: Record<string, unknown> }[] = [];
  const clock = new Clock(Date.now);
  const agent = new Agent({
    browse: async () => { throw new Error("unexpected browser action"); },
    readMcp: async () => { throw new Error("unexpected MCP read"); },
    clock,
    models,
    logger: { log: (event, data) => logs.push({ event, data }) },
    initialBeliefs: ["ユーザーが話しかけてきたら応答する"],
    initialDesires: desires,
    outputCharsPerSecond,
    ...memoryOptions,
    emit: (event) => events.push(event),
  });
  const steps = () =>
    agent.snapshot().history.filter((h): h is ExecutionEntry => h.type === "execution" && h.call?.name !== "end_activity" && h.call?.name !== "wait_for_input");
  return { agent, clock, events, logs, steps, evaluations };
}

async function until(condition: () => boolean): Promise<void> {
  for (let i = 0; i < 500; i++) {
    if (condition()) return;
    await new Promise((resolve) => setTimeout(resolve, 2));
  }
  throw new Error("condition was not met in time");
}

test("ユーザー入力に応答し、その行為が B に記録される", async () => {
  const seen: DecisionContext[] = [];
  const { agent, steps } = setup({
    decide: async (ctx) => {
      seen.push(ctx);
      return judge(ctx, "wake");
    },
    respond: async function* () {
      yield "こん";
      yield "にちは";
    },
  });

  agent.userMessage("やあ");
  await agent.idle();

  assert.equal(seen.length, 0);
  const [step] = steps();
  assert.equal(step.status, "completed");
  assert.equal(step.output, "こんにちは");
  assert.equal(agent.snapshot().execution, null);
  assert.equal(agent.arousal, "low");
  assert.ok(step.activationId);
  const action = agent.snapshot().beliefs.find((b) => b.source === "action");
  assert.match(action?.text ?? "", /やあ.*こんにちは/);
});

test("発話中の割り込みで返答を切り替えると、届いた分だけ残して切り替わる", async () => {
  const contexts: ExecutionContext[] = [];
  const seen: EvaluationContext[] = [];
  const { agent, steps } = setup({
    decide: async (ctx) => {
      seen.push(ctx);
      return judge(ctx, "wake");
    },
    respond: async function* (ctx, signal) {
      contexts.push(ctx);
      if (ctx.trigger.type === "user_message" && ctx.trigger.text === "天気は？") {
        yield "今日は晴れです";
      } else {
        yield "ごめんね";
      }
    },
  }, [desire()], 100);

  agent.userMessage("天気は？");
  await until(() => steps()[0]?.output === "今日は");
  agent.userMessage("もういいよ");
  await agent.idle();

  // 割り込み判定には実行中のツールと、届いた分の output が見えている
  assert.equal(seen[0].execution?.call?.name, "emit_message");
  assert.ok(seen[0].beliefs.some((b) => /自分は現在/.test(b.text)));
  const [first, second] = steps();
  assert.equal(agent.arousal, "low");
  assert.equal(first.activationId, second.activationId);
  assert.equal(first.status, "interrupted");
  assert.equal(first.output, "今日は");
  const delivery = agent.internalTrace(first.id);
  assert.ok(delivery?.kind === "tool");
  const generation = agent.internalTrace(delivery.generationId);
  assert.ok(generation?.kind === "generation");
  assert.equal(generation.status, "completed");
  assert.deepEqual(generation.result, { name: "emit_message", arguments: { text: "今日は晴れです" } });
  assert.equal(delivery.status, "interrupted");
  assert.deepEqual(delivery.response, { output: "今日は" });
  assert.equal(second.status, "completed");
  assert.equal(second.output, "ごめんね");
  assert.equal(contexts[1].execution?.call?.name, "emit_message");
  assert.ok(agent.snapshot().beliefs.some((b) => b.source === "action" && /中断/.test(b.text)));
});

test("発話中の相槌を次回に保留すると、今の発話が最後まで続く", async () => {
  let selections = 0;
  const { agent, steps } = setup({
    appraise: (ctx) => appraiseAs(ctx.input.type === "user_message" && ctx.input.text === "天気は？" ? "induced" : "satisfied")(ctx),
    decide: async (ctx) => { selections++; return judge(ctx, "defer"); },
    respond: async function* () { yield "今日は晴れです"; },
  }, [desire()], 100);

  agent.userMessage("天気は？");
  await until(() => steps()[0]?.output === "今日は");
  agent.userMessage("うんうん");
  await agent.idle();

  assert.equal(selections, 1);
  assert.equal(steps().length, 1);
  assert.equal(steps()[0].status, "completed");
  assert.equal(steps()[0].output, "今日は晴れです");
});

test("tick から自発的に発話を始められる", async () => {
  const seen: DecisionContext[] = [];
  const { agent, clock, steps } = setup({
    decide: async (ctx) => {
      seen.push(ctx);
      return judge(ctx, "wake");
    },
    respond: async function* () {
      yield "ねえねえ";
    },
  });

  clock.advance(3600_000);
  agent.tick();
  await agent.idle();

  assert.equal(seen[0].input.type, "tick");
  assert.equal(steps()[0].trigger.type, "tick");
  assert.equal(steps()[0].output, "ねえねえ");
});

test("B が変わると閾値が戻り、D の水準が同じでも次の行動まで再び待つ", async () => {
  const choices: SelectionContext[] = [];
  const { agent, clock } = setup({
    appraise: appraiseAs("none"),
    decide: async (ctx) => { choices.push(ctx); return judge(ctx, "wake"); },
    respond: async function* () { yield "やあ"; },
  });
  clock.advance(900_000);
  agent.tick();
  await agent.idle();
  assert.equal(choices.length, 0);
  assert.ok(agent.snapshot().desires[0].actionThreshold < 0.51);
  agent.userMessage("うん");
  await agent.idle();
  near(agent.snapshot().desires[0].actionThreshold, 0.65);
  clock.advance(100_000);
  agent.tick();
  await agent.idle();
  assert.equal(choices.length, 0);
  clock.advance(850_000);
  agent.tick();
  await agent.idle();
  assert.equal(choices.length, 1);
  assert.equal(choices[0].desires[0].level, 0.5);
  assert.ok(choices[0].desires[0].actionThreshold < 0.5);
  near(agent.snapshot().desires[0].actionThreshold, 0.65);
});

test("配信中の B の更新は文字ごとに閾値の起点を動かす", async () => {
  const { agent, clock, steps } = setup({
    appraise: appraiseAs("none"), decide: async (ctx) => judge(ctx, "wake"),
    respond: async function* () { yield "日本語"; },
  }, [desire()], 20);
  clock.advance(3600_000);
  agent.tick();
  await until(() => steps()[0]?.output === "日");
  const first = agent.state().lastBeliefChangeAt;
  clock.advance(90_000);
  await until(() => steps()[0]?.output === "日本");
  assert.ok(agent.state().lastBeliefChangeAt >= first + 90_000);
  near(agent.snapshot().desires[0].actionThreshold, 0.65);
  await agent.idle();
});

test("tick での覚醒判定中に B が変われば、新しい観測の D 評価が優先される", async () => {
  const hold = gate();
  let selecting = false;
  const { agent, clock, steps, logs } = setup({
    appraise: appraiseAs("satisfied"),
    decide: async (ctx) => {
      selecting = true;
      await hold.opened;
      return judge(ctx, "wake");
    },
    respond: async function* (ctx) { if (ctx.trigger.type === "tick") yield "古い発話"; },
  });
  clock.advance(3600_000);
  agent.tick();
  await until(() => selecting);
  agent.userMessage("いまは聞くだけでいいよ");
  hold.open();
  await agent.idle();
  assert.equal(steps().length, 0);
  assert.ok(logs.some((l) => l.event === "decision" && l.data.superseded));
});

test("ツール選択の失敗は failed として履歴と B に残り、発話せずエラーを通知する", async () => {
  const { agent, events, steps } = setup({
    decide: async (ctx) => judge(ctx, "wake"),
    respond: async function* () {
      yield "こん";
      throw new Error("upstream down");
    },
  });

  agent.userMessage("やあ");
  await agent.idle();

  assert.equal(steps()[0].status, "failed");
  assert.equal(steps()[0].output, "");
  assert.ok(events.some((e) => e.type === "internal" && e.record.error === "upstream down"));
  assert.equal(agent.snapshot().execution, null);
  assert.equal(agent.arousal, "high");
});

const silent: TestModels = {
  decide: async (ctx) => assert.fail("unexpected wake check"),
  respond: async function* () {},
};
const level = (agent: Agent) => agent.snapshot().desires[0].level;
const near = (actual: number, expected: number) =>
  assert.ok(Math.abs(actual - expected) < 0.02, `${actual} is not near ${expected}`);

test("充足によって閾値を下回れば D の観測評価だけで待機する", async () => {
  const { agent, evaluations } = setup({ ...silent, appraise: appraiseAs("satisfied") });

  agent.userMessage("やあ");
  await agent.idle();

  assert.equal(evaluations.length, 1);
  assert.deepEqual(evaluations[0].input, { type: "user_message", text: "やあ" });
  assert.deepEqual(evaluations[0].observation, { type: "user_message", text: "やあ" });
});

test("ユーザーの発言は観測として D と突き合わされ、充足された D は水準が下がる", async () => {
  const observed: Observation[] = [];
  const seen: DecisionContext[] = [];
  const { agent } = setup({
    appraise: async (ctx) => {
      observed.push(ctx.observation);
      return appraiseAs("satisfied")(ctx);
    },
    decide: async (ctx) => {
      seen.push(ctx);
      return judge(ctx, "wake");
    },
    respond: async function* () {},
  });

  near(level(agent), 0.5);
  agent.userMessage("やあ");
  await agent.idle();

  assert.deepEqual(observed, [{ type: "user_message", text: "やあ" }]);
  assert.equal(seen.length, 0);
  near(level(agent), 0.1);
});

test("誘起と判定された観測は D を基本水準より上げる", async () => {
  const { agent } = setup({ ...silent, appraise: appraiseAs("induced") }, [desire()]);

  agent.userMessage("ねえ聞いて");
  await agent.idle();

  near(level(agent), 0.8);
});

test("D の変化は判定の確率に比例する", async () => {
  const { agent } = setup({ ...silent, appraise: appraiseAs("satisfied", 0.5) });

  agent.userMessage("うん");
  await agent.idle();

  near(level(agent), 0.3);
});

test("同じ確信度でも返事一回と十分なやり取りで D の減少量が異なり、曖昧な観測は確率で重み付けする", async () => {
  const satisfiedBy = [{ when: "返事が来た", amount: 0.1 }, "十分にやり取りできた"];
  for (const [partial, full, expected] of [[1, 0, 0.4], [0, 1, 0.1], [0.25, 0.75, 0.175]]) {
    const { agent } = setup({ ...silent, appraise: async (ctx) => [{
      desireId: ctx.desires[0].id, effect: "satisfied", conditionIndex: partial > full ? 0 : 1, confidence: Math.max(partial, full),
      probabilities: [
        { effect: "satisfied", conditionIndex: 0, probability: partial },
        { effect: "satisfied", conditionIndex: 1, probability: full },
      ],
    }] }, [desire({ satisfiedBy })]);
    agent.userMessage("観測");
    await agent.idle();
    near(level(agent), expected);
  }
});

test("発話を終えたこと自体では D は動かず、届いた発話が観測として判定される", async () => {
  const observed: Observation[] = [];
  const { agent, clock, steps } = setup({
    appraise: async (ctx) => {
      observed.push(ctx.observation);
      return appraiseAs("none")(ctx);
    },
    decide: async (ctx) => judge(ctx, "wake"),
    respond: async function* () {
      yield "ねえねえ";
    },
  });

  clock.advance(3600_000);
  agent.tick();
  await agent.idle();

  assert.equal(steps()[0].status, "completed");
  near(level(agent), 0.5);
  assert.deepEqual(observed, [
    {
      type: "agent_utterance",
      executionId: steps()[0].id,
      status: "completed",
      output: "ねえねえ",
    },
  ]);
});

test("tick は観測として判定されず発話だけが評価される", async () => {
  let appraisals = 0;
  const { agent, clock } = setup({
    decide: async (ctx) => judge(ctx, "wake"),
    respond: async function* () { yield "やあ"; },
    appraise: async (ctx) => {
      appraisals++;
      return appraiseAs("satisfied")(ctx);
    },
  });

  clock.advance(3600_000);
  agent.tick();
  await agent.idle();

  assert.equal(appraisals, 1);
});

test("D は観測が無ければ、時間とともに基本水準へ回帰する", async () => {
  const { agent, clock } = setup({ ...silent, appraise: appraiseAs("satisfied") });

  agent.userMessage("やあ");
  await agent.idle();
  near(level(agent), 0.1);

  // returnSeconds（1 時間）で、基本水準との差が 1/e になる
  clock.advance(3600 * 1000);
  near(level(agent), 0.5 - 0.4 / Math.E);

  clock.advance(10 * 3600 * 1000);
  near(level(agent), 0.5);
});

test("時間を進めると、進めた量と新しい水準が通知される", async () => {
  const { agent, clock, events } = setup({ ...silent, appraise: appraiseAs("satisfied") });
  agent.userMessage("やあ");
  await agent.idle();
  const before = Date.parse(agent.snapshot().clock.now);

  clock.advance(3600 * 1000);

  const last = events.at(-1);
  assert.ok(last?.type === "snapshot");
  assert.equal(last.snapshot.clock.advancedMs, 3600 * 1000);
  assert.ok(Date.parse(last.snapshot.clock.now) - before >= 3600 * 1000);
  near(last.snapshot.desires[0].level, 0.5 - 0.4 / Math.E);
});

test("時間を進めても、履歴の時刻は時計の時刻で記録される", async () => {
  const { agent, clock } = setup({ ...silent, appraise: appraiseAs("none") });

  clock.advance(24 * 3600 * 1000);
  agent.userMessage("やあ");
  await agent.idle();

  const [entry] = agent.snapshot().history;
  assert.ok(Date.parse(entry.at) - Date.now() > 23 * 3600 * 1000);
});

test("D の水準は 0〜1 に収まる", async () => {
  const { agent } = setup({ ...silent, appraise: appraiseAs("induced") }, [desire()]);

  for (let i = 0; i < 5; i++) agent.userMessage("ねえ");
  await agent.idle();

  assert.equal(level(agent), 1);
});

test("願望評価の失敗は記録し、ユーザー入力には応答できる", async () => {
  const { agent, events, steps } = setup({
    appraise: async () => {
      throw new Error("evaluation down");
    },
    decide: async (ctx) => judge(ctx, "wake"),
    respond: async function* () {
      yield "こんにちは";
    },
  });

  agent.userMessage("やあ");
  await agent.idle();

  assert.ok(events.some((e) => e.type === "internal" && e.record.error === "evaluation down"));
  assert.equal(steps().length, 1);
  near(level(agent), 0.5);
});

test("D が充足されて閾値を下回る間は tick で decision を呼ばない", async () => {
  let calls = 0;
  const { agent, logs, events } = setup({
    appraise: appraiseAs("satisfied"),
    decide: async (ctx) => {
      calls++;
      return judge(ctx, "wake");
    },
    respond: async function* () {},
  });

  agent.userMessage("やあ");
  await agent.idle();
  agent.tick();
  await agent.idle();

  assert.equal(calls, 0);
  const skipped = logs.find((l) => l.event === "tick_skipped");
  assert.equal(skipped?.data.reason, "desires_below_threshold");
  // 捨てたことと、そのときの水準と閾値が観察できる
  const index = events.findIndex((e) => e.type === "tick_skipped");
  const notice = events[index];
  assert.equal(notice.type === "tick_skipped" && notice.reason, "desires_below_threshold");
  const after = events[index + 1];
  assert.ok(after.type === "snapshot");
  const [d] = after.snapshot.desires;
  assert.ok(d.level < d.actionThreshold);
});

test("D の基本水準が基本閾値未満でも、B が変わらないと tick で行動する", async () => {
  let calls = 0;
  const { agent, clock } = setup({
    appraise: appraiseAs("satisfied"),
    decide: async (ctx) => {
      calls++;
      return judge(ctx, "wake");
    },
    respond: async function* () {},
  });

  agent.userMessage("やあ");
  await agent.idle();
  agent.tick();
  await agent.idle();
  assert.equal(calls, 0);

  // 基本水準は基本閾値より低いが、静けさが続くと実際の閾値を越える
  clock.advance(3 * 3600 * 1000);
  agent.tick();
  await agent.idle();

  assert.equal(calls, 1);
});

test("閾値を越えた D は越えたままの間に一度だけ判定し、何も起きないまま問い直さない", async () => {
  const asked: SelectionContext[] = [];
  const { agent, clock, logs } = setup({
    appraise: appraiseAs("none"),
    decide: async (ctx) => { asked.push(ctx); return judge(ctx, "defer"); },
    respond: async function* () { assert.fail("応答側を起こさない"); },
  });
  clock.advance(3600_000);
  for (let i = 0; i < 5; i++) {
    agent.tick();
    await agent.idle();
    clock.advance(10_000);
  }
  assert.equal(asked.length, 1);
  assert.deepEqual(asked[0].judgment, { kind: "desires", desireIds: [agent.snapshot().desires[0].id] });
  assert.equal(logs.filter((l) => l.event === "tick_skipped" && l.data.reason === "no_new_threshold_crossing").length, 4);
});

test("新しい B で閾値を下回った D は、再び越えたときにまた判定する", async () => {
  let asked = 0;
  const { agent, clock } = setup({
    appraise: appraiseAs("none"),
    decide: async (ctx) => {
      if (ctx.judgment.kind === "desires") asked++;
      return judge(ctx, "defer");
    },
    respond: async function* () { yield "うん"; },
  });
  clock.advance(3600_000);
  agent.tick();
  await agent.idle();
  agent.userMessage("ただいま");
  await agent.idle();
  agent.tick();
  await agent.idle();
  assert.equal(asked, 1);
  clock.advance(3600_000);
  agent.tick();
  await agent.idle();
  assert.equal(asked, 2);
});

test("新しい B は、まだ応じておらず社会通念か tsuki の観点が検討を求めるときだけ起こす", () => {
  const answer = (question: JudgmentAnswer["question"], choice: JudgmentAnswer["choice"]): JudgmentAnswer =>
    ({ question, choice, confidence: 1, probabilities: [{ choice, probability: 1 }] });
  const observe = (social: JudgmentAnswer["choice"], tsuki: JudgmentAnswer["choice"], unaddressed: JudgmentAnswer["choice"]) =>
    decisionFrom({ kind: "observation" }, [answer("social", social), answer("tsuki", tsuki), answer("unaddressed", unaddressed)]).action;
  assert.equal(observe("respond", "skip", "respond"), "wake");
  assert.equal(observe("skip", "respond", "respond"), "wake");
  assert.equal(observe("skip", "skip", "respond"), "defer");
  assert.equal(observe("respond", "respond", "skip"), "defer");
  const desires = { kind: "desires" as const, desireIds: ["a", "b"] };
  assert.equal(decisionFrom(desires, [answer("desire:a", "skip"), answer("desire:b", "respond")]).action, "wake");
  assert.equal(decisionFrom(desires, [answer("desire:a", "skip"), answer("desire:b", "skip")]).action, "defer");
  assert.throws(() => decisionFrom({ kind: "observation" }, [answer("social", "respond"), answer("unaddressed", "respond")]), /no answer for tsuki/);
});

test("BDI の既存 ID を保持し、新しい B・D は処理の回数によらず UUID で識別する", async () => {
  const { randomUUID } = await import("node:crypto");
  const desireId = randomUUID();
  const make = () => setup({ ...silent, appraise: appraiseAs("none") },
    [desire({ id: desireId }), desire()]);
  const first = make();
  const second = make();
  const initial = first.agent.snapshot();
  first.agent.tick();
  await first.agent.idle();
  first.agent.userMessage("やあ");
  second.agent.userMessage("やあ");
  await Promise.all([first.agent.idle(), second.agent.idle()]);
  const snapshot = first.agent.snapshot();
  assert.equal(snapshot.beliefs[0].id, initial.beliefs[0].id);
  assert.equal(snapshot.desires[0].id, desireId);
  const uuid = /^[0-9a-f]{8}-[0-9a-f]{4}-4[0-9a-f]{3}-[89ab][0-9a-f]{3}-[0-9a-f]{12}$/;
  const newIds = [
    ...snapshot.beliefs.map((b) => b.id), snapshot.desires[1].id,
    ...second.agent.snapshot().beliefs.map((b) => b.id), second.agent.snapshot().desires[1].id,
    ...first.agent.internalHistory().map((record) => record.id),
  ];
  for (const id of newIds) assert.match(id, uuid);
  assert.equal(new Set(newIds).size, newIds.length);
  assert.ok(!JSON.stringify(snapshot).includes('"revision"'));
  assert.ok(!JSON.stringify(snapshot).includes('"evaluationId"'));
});
