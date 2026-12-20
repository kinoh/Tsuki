import assert from "node:assert/strict";
import { test } from "node:test";
import type { EvaluationContext, ModelIO, ExecutionContext } from "../src/agent.ts";
import { inputForModel, stateForModel } from "../src/model-state.ts";
import { OpenAIModels } from "../src/openai-models.ts";

function context(): ExecutionContext {
  return {
    now: "2026-11-15T00:00:00Z", clock: { now: "ANALYTICS_CLOCK", advancedMs: 987654, canAdvance: true },
    beliefs: [{ id: "ANALYTICS_BELIEF_UUID", text: "ユーザーは紅茶について確かめたいと言った", source: "user",
      recordedAt: "ANALYTICS_TIMESTAMP", keys: ["ANALYTICS_KEYS"], metadata: { executionId: "ANALYTICS_EXECUTION_UUID" } }],
    desires: [{ id: "ANALYTICS_DESIRE_UUID", text: "知識を広げたい", baseline: 0.5, level: 0.6, tickThreshold: 0.45, actionThreshold: 0.45, eligible: true }],
    memory: { workingMemoryChars: 1000, usedChars: 20, archivedBeliefs: 0 },
    arousal: "high",
    execution: { id: "ANALYTICS_EXECUTION_UUID", call: null },
    history: [{ type: "user_input", at: "ANALYTICS_TIMESTAMP", text: "ANALYTICS_HISTORY_ONLY" }],
    trigger: { type: "user_message", text: "ANALYTICS_TRIGGER_ONLY" }, messages: [], feedback: null,
  };
}
const models = () => new OpenAIModels({ offer: () => ({ resources: [], tools: [] }), apiKey: "test-only", decisionModel: "stub", response: { model: "stub" },
  persona: { personality: "短く話す", subject: "つき", counterpart: "相手" }, logger: { log() {} },
  loadImage: (id) => ({ mimeType: "image/png", data: Buffer.from(`IMAGE_BYTES_${id}`) }) });
const toolOutput = (name: string, args: unknown) => ({ type: "function_call", call_id: "ANALYTICS_PROVIDER_CALL", name, arguments: JSON.stringify(args) });

test("実行リクエストは行動と覚醒制御のツールを渡し、分析メタデータや別の会話コンテキストを渡さない", async (t) => {
  let request: Record<string, any>;
  t.mock.method(globalThis, "fetch", async (_url: unknown, init: RequestInit) => {
    request = JSON.parse(init.body as string);
    return new Response(JSON.stringify({ status: "completed", output: [toolOutput("emit_message", { text: "紅茶" })] }),
      { headers: { "content-type": "application/json" } });
  });
  const call = await models().act(context(), new AbortController().signal);
  assert.deepEqual(call, { name: "emit_message", arguments: { text: "紅茶" } });
  assert.deepEqual(request!.tools.map((tool: { name: string }) => tool.name), ["emit_message", "browse_page", "recall", "reflect", "wait_for_input", "end_activity"]);
  assert.equal(request!.tool_choice, "required");
  assert.equal(request!.parallel_tool_calls, false);
  assert.equal(request!.store, false);
  assert.equal(request!.previous_response_id, undefined);
  assert.equal(typeof request!.input, "string");
  assert.ok(!JSON.stringify(request!).includes("ANALYTICS_"));
  const input = JSON.parse(request!.input);
  assert.equal(input.history, undefined);
  assert.equal(input.observation, undefined);
  assert.equal(input.trigger, undefined);
  assert.deepEqual(input.beliefs, [{ ref: "b1", text: context().beliefs[0].text }]);
});

test("decisionModel は更新済み B を受け、新しい B を観点ごとに独立に問う", async (t) => {
  const ctx = context();
  let request: Record<string, any>;
  const respond = (name: string, choice: string) =>
    ({ name, type: "choice", choice, confidence: 1, probabilities: [{ value: choice, probability: 1 }] });
  t.mock.method(globalThis, "fetch", async (_url: unknown, init: RequestInit) => {
    request = JSON.parse(init.body as string);
    return new Response(JSON.stringify({ model: "stub", answers: request.questions[0].name === "desire_0"
      ? [respond("desire_0", request.questions[0].choices[0].value === "satisfied" ? "induced" : "respond")]
      : [respond("social", "skip"), respond("subject", "respond"), respond("unaddressed", "respond")] }),
    { headers: { "content-type": "application/json" } });
  });
  const evaluation: EvaluationContext = {
    ...ctx, execution: null, input: { type: "belief_update" }, observedBeliefs: ctx.beliefs,
    observation: { type: "execution_ended", call: null, executionId: "ANALYTICS_EXECUTION_UUID", status: "failed" },
  };
  const model = models();
  const appraisals = await model.appraise(evaluation);
  assert.equal(appraisals[0].desireId, ctx.desires[0].id);
  assert.deepEqual(request!.questions.map((q: { name: string }) => q.name), ["desire_0"]);

  const answers = await model.decide({ ...evaluation, judgment: { kind: "observation" } });
  assert.deepEqual(request!.questions.map((q: { name: string }) => q.name), ["social", "subject", "unaddressed"]);
  for (const q of request!.questions) assert.deepEqual(q.choices.map((c: { value: string }) => c.value), ["respond", "skip"]);
  assert.deepEqual(answers.map((a) => [a.question, a.choice]), [["social", "skip"], ["tsuki", "respond"], ["unaddressed", "respond"]]);
  assert.equal(request!.input[1].content[0].data.eligible_desires, undefined);
  assert.ok(!JSON.stringify(request!).includes("ANALYTICS_"));

  const [desire] = await model.decide({ ...evaluation, judgment: { kind: "desires", desireIds: [ctx.desires[0].id] } });
  assert.match(request!.questions[0].instructions, /知識を広げたい.*取れる行動/);
  assert.deepEqual([desire.question, desire.choice], [`desire:${ctx.desires[0].id}`, "respond"]);
  assert.match(request!.input[0].content, /取れる行動と、その前提/);
});

test("各 D の充足条件を判定の選択肢に対応付け、候補にない条件は拒否する", async (t) => {
  const base = context();
  const conditions = [{ when: "相手が続きを返す", amount: 0.1 }, { when: "十分に話せた", amount: 0.4 }];
  const ctx: EvaluationContext = {
    ...base, desires: [{ ...base.desires[0], satisfiedBy: conditions }, { ...base.desires[0], id: "other", satisfiedBy: ["資料を読めた"] }],
    input: base.trigger, observation: null, observedBeliefs: base.beliefs,
  };
  let selected = "satisfied:0";
  t.mock.method(globalThis, "fetch", async (_url: unknown, init: RequestInit) => {
    const questions = JSON.parse(init.body as string).questions;
    assert.deepEqual(questions[0].choices.map((c: { value: string }) => c.value), ["satisfied:0", "satisfied:1", "induced", "none"]);
    assert.deepEqual(questions[0].choices.slice(0, 2).map((c: { description: string }) => c.description), conditions.map((c) => c.when));
    assert.deepEqual(questions[1].choices.map((c: { value: string }) => c.value), ["satisfied", "induced", "none"]);
    return Response.json({ answers: [
      { name: "desire_0", type: "choice", choice: selected, confidence: 0.8, probabilities: [
        { value: "satisfied:0", probability: 0.8 }, { value: "satisfied:1", probability: 0.2 },
      ] },
      { name: "desire_1", type: "choice", choice: "satisfied", confidence: 1, probabilities: [{ value: "satisfied", probability: 1 }] },
    ] });
  });
  const model = models();
  const [partial, legacy] = await model.appraise(ctx);
  assert.deepEqual(partial.probabilities, [
    { effect: "satisfied", conditionIndex: 0, probability: 0.8 }, { effect: "satisfied", conditionIndex: 1, probability: 0.2 },
  ]);
  assert.equal(partial.conditionIndex, 0);
  assert.equal(legacy.conditionIndex, undefined);
  for (selected of ["satisfied:2", "satisfied"]) await assert.rejects(model.appraise(ctx), /unknown choice/);
});

test("通常の文章・複数呼び出し・未許可ツール・不正引数・不完全応答を実行へ渡さない", async (t) => {
  let output: unknown[] = [];
  let status = "completed";
  t.mock.method(globalThis, "fetch", async () => new Response(JSON.stringify({ status, output }), { headers: { "content-type": "application/json" } }));
  const model = models();
  const signal = new AbortController().signal;
  const call = toolOutput("emit_message", { text: "紅茶" });
  for (const invalid of [
    [], [{ type: "message", role: "assistant", content: [{ type: "output_text", text: "hello" }] }], [call, call],
    [toolOutput("end_activity", { ignored: true })], [toolOutput("unknown", { text: "hello" })], [toolOutput("emit_message", { text: "" })],
  ]) {
    output = invalid;
    await assert.rejects(model.act(context(), signal));
  }
  output = [call];
  status = "incomplete";
  await assert.rejects(model.act(context(), signal), /incomplete/);
});


test("沈黙の長さは判断に渡し、未配信の発話や分析用時刻は渡さない", () => {
  assert.deepEqual(inputForModel({ type: "tick", secondsSinceStart: 999, secondsSinceUserInput: 300, secondsSinceAgentOutput: 120, secondsSinceFeedback: 30 }), {
    type: "tick", secondsSinceUserInput: 300, secondsSinceAgentOutput: 120, secondsSinceFeedback: 30,
  });
  const ctx = context();
  ctx.execution!.call = { name: "emit_message", arguments: { text: "UNDELIVERED_TEXT" } };
  assert.ok(!JSON.stringify(stateForModel(ctx)).includes("UNDELIVERED_TEXT"));
});

test("評価の記録は実際の API 本文を保持し、認証情報を含めず並行する呼び出しと混ざらない", async (t) => {
  const requests: unknown[] = [];
  const responses: unknown[] = [];
  t.mock.method(globalThis, "fetch", async (url: unknown, init: RequestInit) => {
    const request = JSON.parse(init.body as string);
    if (String(url).endsWith("/responses")) return Response.json({ status: "completed", output: [toolOutput("emit_message", { text: "紅茶" })] });
    requests.push(request);
    const response = { model: "stub", extra: "全文".repeat(10000) + "末尾", usage: { total_tokens: 123 }, answers: [
      { name: "desire_0", type: "choice", choice: "none", confidence: 1, probabilities: [{ value: "none", probability: 1 }] },
    ], echo: request.input[1].content[0].data.beliefs };
    responses.push(response);
    return Response.json(response);
  });
  const model = models();
  const captures: ModelIO[][] = [[], []];
  const generationCapture: ModelIO[] = [];
  const ctx: EvaluationContext = { ...context(), input: { type: "belief_update" }, observation: null, observedBeliefs: [] };
  await Promise.all([
    model.appraise(ctx, (io) => captures[0].push(io)),
    model.appraise({ ...ctx, beliefs: [] }, (io) => captures[1].push(io)),
    model.act(context(), new AbortController().signal, (io) => generationCapture.push(io)),
  ]);
  for (const captured of captures) {
    assert.equal(captured.length, 2);
    assert.equal(captured[0].response, null);
    const last = captured[1];
    const index = requests.findIndex((request) => JSON.stringify(request) === JSON.stringify(last.request));
    assert.notEqual(index, -1);
    assert.deepEqual(last.response, responses[index]);
    assert.equal(last.httpStatus, 200);
    assert.ok(!JSON.stringify(captured).includes("test-only"));
    assert.ok(!JSON.stringify(captured).includes("ANALYTICS_"));
  }
  assert.notDeepEqual(captures[0][1].request, captures[1][1].request);
  assert.equal(generationCapture.length, 2);
  const generation = generationCapture[1];
  assert.equal((generation.request as any).tool_choice, "required");
  assert.equal((generation.response as any).output[0].name, "emit_message");
  assert.ok(!JSON.stringify(generation.request).includes("ANALYTICS_"));
  assert.ok(!JSON.stringify(generation).includes("test-only"));
});

test("HTTP エラー・不正なモデル応答でも元の API 出力を保持する", async (t) => {
  let status = 400;
  let body = JSON.stringify({ error: { message: "bad request" }, extra: "失敗時の追加情報" });
  t.mock.method(globalThis, "fetch", async () => new Response(body, { status, headers: { "content-type": status === 502 ? "text/plain" : "application/json" } }));
  const model = models();
  const ctx: EvaluationContext = { ...context(), input: { type: "belief_update" }, observation: null, observedBeliefs: [] };
  for (const scenario of [
    { status: 400, body },
    { status: 502, body: "upstream body\n全文" },
    { status: 200, body: JSON.stringify({ answers: [], usage: { total_tokens: 12 } }) },
  ]) {
    status = scenario.status;
    body = scenario.body;
    const captures: ModelIO[] = [];
    await assert.rejects(model.appraise(ctx, (io) => captures.push(io)));
    assert.deepEqual(captures.at(-1)?.response, status === 502 ? body : JSON.parse(body));
    assert.equal(captures.at(-1)?.httpStatus, status);
    assert.equal(captures.length, 2);
  }
});

test("画像を見せた入力への判断と実行には画像そのものを渡し、記録には画像の本文を残さない", async (t) => {
  const requests: Record<string, any>[] = [];
  t.mock.method(globalThis, "fetch", async (url: unknown, init: RequestInit) => {
    requests.push(JSON.parse(init.body as string));
    if (String(url).endsWith("/responses")) {
      return Response.json({ id: "r", status: "completed", usage: {}, output: [toolOutput("emit_message", { text: "かわいい" })] });
    }
    return Response.json({ model: "stub", usage: {}, answers: [{ name: "desire_0", type: "choice", choice: "none", confidence: 1, probabilities: [{ value: "none", probability: 1 }] }] });
  });
  const image = "c".repeat(64);
  const ctx = context();
  ctx.trigger = { type: "user_message", text: "見て", images: [image] };
  ctx.messages = [{ type: "user_input", at: ctx.now, text: "見て", images: [image] }];
  const captured: ModelIO[] = [];
  await models().act(ctx, new AbortController().signal, (io) => captured.push(io));
  const content = requests[0].input[0].content;
  assert.equal(content[0].type, "input_text");
  assert.deepEqual(JSON.parse(content[0].text).input, { type: "user_message", images: 1 });
  assert.equal(content[1].image_url, `data:image/png;base64,${Buffer.from(`IMAGE_BYTES_${image}`).toString("base64")}`);
  assert.ok(!JSON.stringify(captured).includes(Buffer.from(`IMAGE_BYTES_${image}`).toString("base64")));
  assert.match(JSON.stringify(captured), /bytes omitted/);
  const evaluation: EvaluationContext = { ...context(), observation: { type: "user_message", text: "見て", images: [image] }, observedBeliefs: [], input: ctx.trigger };
  await models().appraise(evaluation);
  assert.equal(requests[1].input[1].content[1].type, "input_image");
});

test("試行でモデルと推論設定を変えてもツール定義と画像の順序を保ち、画像を復元できなければ呼び出さない", async (t) => {
  const requests: Record<string, any>[] = [];
  t.mock.method(globalThis, "fetch", async (_url: unknown, init: RequestInit) => {
    requests.push(JSON.parse(init.body as string));
    return Response.json({ status: "completed", output: [toolOutput("wait_for_input", {})] });
  });
  const signal = new AbortController().signal;
  const ctx = context();
  const model = models();
  const imageIds = ["a", "b"];
  let io: ModelIO;
  await model.act({ ...ctx, messages: imageIds.map(id => ({ type: "user_input", at: ctx.now, text: id, images: [id] })) },
    signal, (capture) => { io = capture; });
  const trace: import("../src/agent.ts").GenerationTrace = {
    ...io!, kind: "generation", id: "gen", evaluationId: "eval", executionId: "exec", at: ctx.now,
    context: { now: ctx.now, trigger: ctx.trigger }, status: "completed", latencyMs: 1, error: null,
    result: { name: "wait_for_input", arguments: {} },
  };
  const edit = { model: "trial-model", reasoningEffort: "high" as const, instructions: "新しい指示", input: { beliefs: ["改行\nと引用符\""] } };
  await assert.rejects(model.preview(trace, edit, signal), /画像を復元できない/);
  trace.context.imageIds = imageIds;
  const settings = { model: "old-model", reasoning: { effort: "low" } };
  Object.assign(trace.request as object, settings);
  await model.preview(trace, edit, signal);
  assert.equal(requests.length, 2);
  const expected: Record<string, any> = { ...requests[0], model: edit.model, reasoning: { effort: "high" }, instructions: edit.instructions };
  expected.input[0].content[0].text = JSON.stringify(edit.input);
  assert.deepEqual(requests[1], expected);
  await model.preview(trace, { ...edit, reasoningEffort: null }, signal);
  assert.ok(!("reasoning" in requests[2]));
});
