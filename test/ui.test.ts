import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { join } from "node:path";
import { test } from "node:test";
import { runInNewContext } from "node:vm";
import type { Snapshot } from "../src/agent.ts";

// ページ自身の イベントハンドラーと描画関数を、通信しない小さな DOM で動かす。
class Element {
  tagName: string;
  open = false;
  checked = false;
  hidden = false;
  listeners = new Map<string, () => unknown>();
  constructor(tagName = "div") { this.tagName = tagName; }
  textContent = "";
  children: (Element | string)[] = [];
  style = {};
  scrollHeight = 0;
  scrollTop = 0;
  clientHeight = 0;
  append(...children: (Element | string)[]) { this.children.push(...children); }
  replaceChildren(...children: (Element | string)[]) { this.children = children; }
  prepend(...children: (Element | string)[]) { this.children.unshift(...children); }
  addEventListener(name: string, callback: () => unknown) { this.listeners.set(name, callback); }
  async dispatch(name: string) { await this.listeners.get(name)?.(); }
  elements(tag: string): Element[] { return [ ...(this.tagName === tag ? [this] : []), ...this.children.flatMap((child) => typeof child === "string" ? [] : child.elements(tag)) ]; }
  text(): string { return this.textContent + this.children.map((c) => typeof c === "string" ? c : c.text()).join(""); }
}

function page(fetch?: typeof globalThis.fetch, command?: (type: string, fields: unknown) => Promise<void>) {
  const nodes = new Map<string, Element>();
  const node = (id: string) => {
    if (!nodes.has(id)) nodes.set(id, new Element());
    return nodes.get(id)!;
  };
  let receive: (event: unknown) => void;
  const html = readFileSync(join(import.meta.dirname, "../public/index.html"), "utf8");
  for (const input of html.matchAll(/<input\b[^>]*\bid="([^"]+)"[^>]*>/g)) {
    node(input[1]).checked = /\bchecked\b/.test(input[0]);
  }
  runInNewContext(html.match(/<script>([\s\S]*?)<\/script>/)![1], {
    document: {
      visibilityState: "visible",
      addEventListener() {},
      getElementById: node,
      createElement: (tag: string) => new Element(tag),
      createTextNode: (text: string) => text,
      querySelectorAll: (selector: string) => selector === "#clock button, #clock input, #clock-advanced"
        ? [node("clock-custom"), node("clock-minutes"), node("clock-advanced")] : [],
    },
    connectRealtime({ onEvent }: { onEvent: typeof receive }) { receive = onEvent; return command; },
    performance: { now: () => 0 },
    setInterval() {},
    fetch,
  });
  return { node, send: (event: unknown) => receive(event) };
}

test("I 欄は起動時から意図を表示し、実行の終了後も表示を保つ", () => {
  const { node, send } = page();
  const snapshot: Snapshot = {
    clock: { now: "2026-11-15T00:00:00Z", advancedMs: 0, canAdvance: true }, beliefs: [], desires: [], history: [], execution: null, activeIntentionId: null,
    memory: { workingMemoryChars: 24000, usedChars: 0, archivedBeliefs: 0 },
    intentions: [{
      id: "speak", text: "相手に話す", means: "speech", tools: ["emit_message"],
      modes: [{ value: "雑談する", when: "相手が語る・訊く" }],
    }],
  };
  const render = () => send({ type: "snapshot", snapshot });
  render();
  assert.match(node("intention").text(), /相手に話す/);
  assert.match(node("intention").text(), /未選択/);
  assert.match(node("intention").text(), /雑談する/);
  snapshot.activeIntentionId = "speak";
  snapshot.execution = { id: "run-1", intentionId: "speak", call: { name: "emit_message", arguments: { text: "やあ" } } };
  render();
  assert.match(node("intention").text(), /実行中/);
  snapshot.execution = null;
  render();
  assert.match(node("intention").text(), /相手に話す/);
  assert.match(node("intention").text(), /継続中/);
  assert.doesNotMatch(node("intention").text(), /なし/);
});

test("自発行動はサーバーの値を表示し、保存に失敗したら元に戻す", async () => {
  const { node, send } = page(undefined, async (type, fields) => {
    assert.equal(type, "set_mode");
    assert.equal(JSON.stringify(fields), JSON.stringify({ mode: "active" }));
    throw new Error("could not save mode");
  });
  const toggle = node("spontaneous");
  send({ type: "mode", mode: "passive" });
  toggle.checked = true;
  await toggle.dispatch("change");
  assert.equal(toggle.checked, false);
  assert.match(node("mode-error").text(), /could not save mode/);
  send({ type: "mode", mode: "active" });
  assert.equal(toggle.checked, true);
});

test("時刻操作は検証モードにだけ表示する", () => {
  const { node, send } = page();
  for (const canAdvance of [false, true]) {
    send({ type: "snapshot", snapshot: {
      clock: { now: "2026-11-16T00:00:00Z", advancedMs: 0, canAdvance },
      beliefs: [], desires: [], intentions: [], activeIntentionId: null, execution: null, history: [],
    } });
    for (const id of ["clock-custom", "clock-minutes", "clock-advanced"]) {
      assert.equal(node(id).hidden, !canAdvance);
    }
  }
});

const evaluationRecord = {
  id: "evaluation-uuid", revision: 2, kind: "evaluation", at: "2026-11-15T00:00:00Z", status: "completed", latencyMs: 10,
  title: "調べて", error: null,
  waiting: true,
  appraisal: { results: [{ desireId: "desire-uuid", effect: "induced", confidence: 1, before: 0.5, after: 0.8, probabilities: [{ effect: "induced", probability: 1 }] }] },
};

test("待機の評価だけ表示を切り替え、履歴の順番と開いた詳細を保つ", async () => {
  const { node, send } = page(async () => Response.json({ ...evaluationRecord, calls: { appraisal: { request: "評価入力", response: "評価出力" } } }));
  const toggle = node("show-waiting");
  const rows = () => node("internal-events").children as Element[];
  const visible = () => rows().filter((row) => !row.hidden);
  assert.equal(toggle.checked, true);
  send({ type: "internal", record: evaluationRecord });
  const waitingRow = visible()[0];
  const details = waitingRow.elements("details")[0];
  details.open = true;
  await details.dispatch("toggle");
  for (const action of ["set_intention", "change_intention"]) {
    send({ type: "internal", record: { ...evaluationRecord, id: action, waiting: false, decision: { decision: { action, intentionId: "speak" } } } });
  }
  for (const kind of ["generation", "tool"]) {
    send({ type: "internal", record: { ...evaluationRecord, id: kind, kind, decision: null, appraisal: null } });
  }
  const originalRows = [...rows()];
  toggle.checked = false;
  await toggle.dispatch("change");
  assert.deepEqual(visible(), originalRows.filter((row) => row !== waitingRow));
  toggle.checked = true;
  await toggle.dispatch("change");
  assert.deepEqual(visible(), originalRows);
  assert.equal(details.open, true);
  assert.match(details.text(), /評価入力/);
  assert.match(details.text(), /appraisal（D の評価）/);
});

test("非表示中に届く待機と判断完了後の待機、再接続の履歴にも切り替えを適用する", async () => {
  const { node, send } = page();
  const toggle = node("show-waiting");
  const visible = () => (node("internal-events").children as Element[]).filter((row) => !row.hidden);
  toggle.checked = false;
  await toggle.dispatch("change");
  send({ type: "internal_session", id: "session1" });
  send({ type: "internal", record: evaluationRecord });
  assert.equal(visible().length, 0);
  send({ type: "internal", record: { ...evaluationRecord, id: "pending", revision: 1, status: "running", waiting: false, decision: null } });
  assert.equal(visible().length, 1);
  send({ type: "internal", record: { ...evaluationRecord, id: "pending" } });
  assert.equal(visible().length, 0);
  send({ type: "internal", record: { ...evaluationRecord, id: "failure", status: "failed", waiting: false, error: "評価失敗", decision: null } });
  assert.match(visible()[0].text(), /評価失敗/);
  send({ type: "internal_session", id: "session1" });
  send({ type: "internal", record: evaluationRecord });
  assert.equal(node("internal-events").children.length, 3);
  assert.equal(visible().length, 1);
  send({ type: "internal_session", id: "session2" });
  send({ type: "internal", record: evaluationRecord });
  assert.equal(visible().length, 0);
  toggle.checked = true;
  await toggle.dispatch("change");
  assert.equal(visible().length, 1);
});

test("評価は行動判断と D の評価を1行にまとめ、API 入出力を一度だけ全文表示する", async () => {
  const long = "あ".repeat(20000) + "<script>末尾</script>";
  const trace = { id: evaluationRecord.id, kind: "evaluation", context: { beliefs: [long] }, calls: { appraisal: { request: { input: long }, response: { output: long } }, selection: { request: { input: "選択" }, response: { output: "意図" } } } };
  const requests: string[] = [];
  const { node, send } = page(async (url) => { requests.push(String(url)); return Response.json(trace); });
  const event = { type: "internal", record: evaluationRecord };
  send({ type: "internal_session", id: "session1" });
  send({ type: "snapshot", snapshot: {
    clock: { now: "2026-11-15T00:00:00Z", advancedMs: 0 }, beliefs: [], intentions: [], history: [], execution: null, activeIntentionId: null,
    desires: [{ id: "desire-uuid", text: "知識を広げたい", baseline: 0.5, level: 0.8, tickThreshold: 0.65, actionThreshold: 0.45, eligible: true }],
  } });
  assert.match(node("desires").text(), /行動閾値 0.450/);
  send(event);
  assert.equal(requests.length, 0);
  const rows = node("internal-events").elements("details");
  assert.equal(rows.length, 1);
  assert.equal(rows[0].elements("summary").length, 1);
  assert.match(rows[0].elements("summary")[0].text(), /待機/);
  assert.doesNotMatch(rows[0].elements("summary")[0].text(), /evaluation-uuid|desire-uuid/);
  assert.match(rows[0].elements("summary")[0].text(), /appraisal（D の評価）.*知識を広げたい.*0.500 → 0.800/);
  rows[0].open = true;
  await rows[0].dispatch("toggle");
  assert.deepEqual(requests, ["/internal-events/evaluation-uuid"]);
  for (const value of Object.values(trace.calls).flatMap((io) => [io.request, io.response])) {
    assert.equal(rows[0].elements("pre").filter((pre) => pre.textContent === JSON.stringify(value, null, 2)).length, 1);
  }
  assert.equal(rows[0].elements("script").length, 0);
  send({ type: "internal_session", id: "session1" });
  send(event);
  assert.equal(node("internal-events").children.length, 1);
  assert.equal(node("internal-events").elements("details")[0], rows[0]);
  assert.equal(rows[0].open, true);
  send({ type: "internal_session", id: "session2" });
  send(event);
  const restarted = node("internal-events").elements("details")[0];
  restarted.open = true;
  await restarted.dispatch("toggle");
  assert.equal(requests.length, 2);
});

test("失敗の詳細を開き、取得失敗を再試行できる", async () => {
  let requests = 0;
  const { node, send } = page(async () => ++requests === 1
    ? new Response("unavailable", { status: 503 })
    : Response.json({ id: "e1", kind: "evaluation", calls: { appraisal: { request: { input: "全文" }, response: "upstream error body" } }, error: { message: "failed" } }));
  send({ type: "internal", record: { ...evaluationRecord, status: "failed", error: "failed" } });
  const details = node("internal-events").elements("details")[0];
  details.open = true;
  await details.dispatch("toggle");
  assert.match(details.text(), /503 unavailable/);
  await details.elements("button")[0].dispatch("click");
  assert.match(details.text(), /upstream error body/);
  assert.equal(details.elements("button").length, 0);
  assert.equal(requests, 2);
});

test("生成・配信の状態を同じ行へ更新し、開いた詳細も最新の入出力に更新する", async () => {
  let trace: any = { kind: "generation", request: { input: "生成入力" }, response: null, result: null };
  const { node, send } = page(async () => Response.json(trace));
  const generation = { ...evaluationRecord, id: "generation", kind: "generation", means: "speech", status: "running", revision: 1, decision: undefined, appraisal: undefined };
  send({ type: "internal", record: generation });
  const details = node("internal-events").elements("details")[0];
  details.open = true;
  await details.dispatch("toggle");
  assert.match(details.text(), /generationrunning/);
  trace = { ...trace, response: { text: "生成した全文" }, status: "completed" };
  send({ type: "internal", record: { ...generation, status: "completed", revision: 2 } });
  await new Promise((resolve) => setImmediate(resolve));
  assert.match(details.text(), /生成した全文/);
  assert.match(details.text(), /generationcompleted/);
  assert.equal(node("internal-events").children.length, 1);
  send({ type: "internal", record: { ...generation, id: "execution", kind: "tool", tool: "emit_message", title: "emit_message" } });
  assert.equal(node("internal-events").children.length, 2);
  assert.match(node("internal-events").text(), /tool　emit_messagerunning/);
  send({ type: "internal", record: generation }); // 古い履歴の再送で完了を巻き戻さない
  assert.match(details.text(), /generationcompleted/);
  assert.equal(details.open, true);
});


test("decision の結果・確率と appraisal の値は元の用語を表示する", async () => {
  const d = { action: "set_intention", intentionId: "research", confidence: 1, probabilities: [
    { intentionId: "research", probability: 0.8 },
    { intentionId: "speak", probability: 0.2 },
  ] };
  const record = { ...evaluationRecord, waiting: false, decision: { decision: d } };
  const trace = { ...record, calls: {} };
  const { node, send } = page(async () => Response.json(trace));
  send({ type: "internal", record });
  const details = node("internal-events").elements("details")[0];
  assert.match(details.elements("summary")[0].text(), /decision.*set_intention/);
  details.open = true;
  await details.dispatch("toggle");
  for (const term of ["set_intention", "probabilities", "induced"]) assert.ok(details.text().includes(term));
  assert.doesNotMatch(details.text(), /行動判断|実行開始|実行切替|実行継続|待機/);
  send({ type: "internal", record: { ...record, revision: 3, decision: { ...record.decision, decision: { ...d, action: "change_intention" } } } });
  assert.match(details.elements("summary")[0].text(), /decision.*change_intention/);
});

test("評価の詳細で選ばれた充足条件と変化量がわかる", async () => {
  const condition = { when: "相手が続きを返す", amount: 0.1 };
  const result = { ...evaluationRecord.appraisal.results[0], effect: "satisfied", conditionIndex: 0, after: 0.4,
    probabilities: [{ effect: "satisfied", conditionIndex: 0, probability: 1 }] };
  const trace = { ...evaluationRecord, appraisal: { results: [result] }, calls: {},
    context: { desires: [{ id: result.desireId, satisfiedBy: [condition] }] } };
  const { node, send } = page(async () => Response.json(trace));
  send({ type: "internal", record: trace });
  const details = node("internal-events").elements("details")[0];
  details.open = true;
  await details.dispatch("toggle");
  const appraisal = details.elements("pre")[0].text();
  assert.deepEqual(JSON.parse(appraisal)[0].condition, condition);
  assert.deepEqual(JSON.parse(appraisal)[0].probabilities[0].condition, condition);
});
