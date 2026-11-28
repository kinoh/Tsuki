import assert from "node:assert/strict";
import { authenticatedFetch, testPassword } from "./http-client.ts";
import { spawn } from "node:child_process";
import { once } from "node:events";
import { cp, mkdir, mkdtemp, readFile, rm, symlink, writeFile } from "node:fs/promises";
import { createServer } from "node:net";
import { homedir } from "node:os";
import { join } from "node:path";
import { createInterface } from "node:readline";
import { test } from "node:test";

test("HTTP から判断・評価・失敗の全文を取得し、再接続でも履歴を参照できる（外部 API なし）", { timeout: 10000 }, async (t) => {
  const root = join(import.meta.dirname, "..");
  const parent = join(homedir(), ".local/state/tsuki/tests");
  await mkdir(parent, { recursive: true });
  const dir = await mkdtemp(join(parent, "evaluation-"));
  t.after(() => rm(dir, { recursive: true, force: true }));
  for (const path of ["src", "public", "package.json"]) await cp(join(root, path), join(dir, path), { recursive: true });
  await symlink(join(root, "node_modules"), join(dir, "node_modules"), "dir");
  const portServer = createServer();
  portServer.listen(0, "127.0.0.1");
  await once(portServer, "listening");
  const address = portServer.address();
  assert.ok(address && typeof address !== "string");
  const port = address.port;
  await new Promise<void>((resolve) => portServer.close(() => resolve()));
  const config = JSON.parse(await readFile(join(root, "config.json"), "utf8"));
  config.host = "127.0.0.1";
  config.port = port;
  config.tickIntervalSeconds = 3600;
  config.outputCharsPerSecond = 10000;
  await writeFile(join(dir, "config.json"), JSON.stringify(config));
  const child = spawn(process.execPath, ["--import", join(import.meta.dirname, "fixtures/evaluation-fetch.mjs"), "src/server.ts", "--seed-dir", join(import.meta.dirname, "fixtures/seed")], {
    cwd: dir, env: { ...process.env, OPENAI_API_KEY: "test-secret-never-record", ADMIN_AUTH_PASSWORD: testPassword }, stdio: ["ignore", "pipe", "pipe"],
  });
  let stderr = "";
  child.stderr.on("data", (chunk) => { stderr += chunk; });
  const exited = once(child, "exit");
  t.after(async () => { child.kill("SIGTERM"); await exited; });
  const lines = createInterface({ input: child.stdout });
  let logFile = "";
  await new Promise<void>((resolve, reject) => {
    child.once("error", reject);
    child.once("exit", (code) => reject(new Error(`server exited ${code}: ${stderr}`)));
    lines.on("line", (line) => {
      const event = JSON.parse(line);
      if (event.event === "listening") { logFile = event.logFile; resolve(); }
    });
  });
  const base = `http://127.0.0.1:${port}`;
  const abort = new AbortController();
  t.after(() => abort.abort());
  async function* events() {
    const response = await authenticatedFetch(`${base}/events`, { signal: abort.signal });
    const reader = response.body!.getReader();
    let buffer = "";
    const decoder = new TextDecoder();
    try {
      while (true) {
        const { value, done } = await reader.read();
        if (done) return;
        buffer += decoder.decode(value, { stream: true });
        let end: number;
        while ((end = buffer.indexOf("\n\n")) !== -1) {
          const frame = buffer.slice(0, end);
          buffer = buffer.slice(end + 2);
          if (frame.startsWith("data: ")) yield JSON.parse(frame.slice(6));
        }
      }
    } finally { await reader.cancel(); }
  }
  const stream = events();
  t.after(() => stream.return(undefined));
  async function next(type: string) {
    for (let value = await stream.next(); !value.done; value = await stream.next()) if (value.value.type === type) return value.value;
    throw new Error(`missing ${type}`);
  }
  const session = await next("internal_session");
  assert.equal((await authenticatedFetch(`${base}/internal-events/00000000-0000-4000-8000-000000000000`)).status, 404);
  const text = "入力".repeat(10000) + "入力の末尾";
  assert.equal((await authenticatedFetch(`${base}/input`, { method: "POST", body: JSON.stringify({ text }) })).status, 204);
  async function completed(kind: string) {
    while (true) {
      const event = await next("internal");
      if (event.record.kind === kind && event.record.status !== "running") return event;
    }
  }
  const decision = await completed("evaluation");
  assert.equal(decision.record.waiting, true);
  assert.equal(decision.record.decision, undefined);
  assert.equal(decision.record.id, decision.record.appraisal.id);
  assert.ok(decision.record.appraisal.results.every((result: { before: number; after: number }) => result.after === result.before));
  const detailResponse = await authenticatedFetch(`${base}/internal-events/${decision.record.id}`);
  assert.equal(detailResponse.headers.get("cache-control"), "no-store");
  const trace = await detailResponse.json();
  assert.equal(trace.status, "completed");
  assert.equal(trace.context.input.text, text);
  assert.ok(JSON.stringify(trace.calls.appraisal.request).includes("入力の末尾"));
  assert.equal(trace.calls.appraisal.response.extra, "応答の末尾");
  assert.equal(trace.calls.appraisal.response.usage.total_tokens, 42);
  assert.equal(trace.calls.appraisal.httpStatus, 200);
  assert.equal(trace.calls.selection, undefined);
  assert.ok(!JSON.stringify(trace).includes("test-secret-never-record"));
  assert.equal(trace.context.evaluationTraces, undefined);
  await authenticatedFetch(`${base}/input`, { method: "POST", body: JSON.stringify({ text: "FAIL_EVALUATION" }) });
  const failure = await completed("evaluation");
  const failed = await (await authenticatedFetch(`${base}/internal-events/${failure.record.id}`)).json();
  assert.equal(failed.status, "failed");
  assert.equal(failed.calls.appraisal.httpStatus, 400);
  assert.equal(failed.calls.appraisal.response.extra, "エラー本文の末尾");
  assert.ok(failed.calls.appraisal.request);
  assert.ok(failed.error.message.includes("評価失敗"));
  assert.deepEqual(await (await authenticatedFetch(`${base}/internal-events/${decision.record.id}`)).json(), trace);
  await authenticatedFetch(`${base}/input`, { method: "POST", body: JSON.stringify({ text: "GENERATE_REPLY" }) });
  const generation = await completed("generation");
  const generated = await (await authenticatedFetch(`${base}/internal-events/${generation.record.id}`)).json();
  assert.equal(generated.status, "completed");
  assert.equal(generated.request.tool_choice, "required");
  assert.equal(generated.response.extra, "生成応答の末尾");
  assert.equal(generated.response.usage.total_tokens, 24);
  assert.deepEqual(generated.result, { name: "emit_message", arguments: { text: "こんにちは" } });
  const tool = await completed("tool");
  const executed = await (await authenticatedFetch(`${base}/internal-events/${tool.record.id}`)).json();
  assert.equal(executed.result.output, "こんにちは");
  assert.equal(executed.generationId, generated.id);
  assert.equal(executed.executionId, generated.executionId);
  const parentTrace = await (await authenticatedFetch(`${base}/internal-events/${generated.evaluationId}`)).json();
  assert.equal(parentTrace.calls.selection.request.questions[0].name, "action");
  assert.equal(parentTrace.calls.appraisal.request.questions[0].name, "desire_0");
  assert.equal(parentTrace.generationId, generated.id);
  assert.equal(parentTrace.executionId, executed.id);
  assert.ok(!JSON.stringify(generated.request).includes(parentTrace.id));
  assert.ok(!JSON.stringify(generated.request).includes(executed.id));
  const followup = await completed("evaluation");
  const followupTrace = await (await authenticatedFetch(`${base}/internal-events/${followup.record.id}`)).json();
  assert.equal(followupTrace.causeExecutionId, executed.id);
  assert.equal(followupTrace.decision.decision.action, "hold");
  const elapsed = 6.5 * 3600;
  assert.equal((await authenticatedFetch(`${base}/clock/advance`, { method: "POST", body: JSON.stringify({ seconds: elapsed }) })).status, 204);
  const review = await completed("evaluation");
  const reviewed = await (await authenticatedFetch(`${base}/internal-events/${review.record.id}`)).json();
  const reviewInput = reviewed.calls.continuation.request.input[1].content[0].data;
  assert.ok(reviewInput.input.idleReviewAfterSeconds >= elapsed);
  assert.ok(reviewInput.eligible_desires.includes("知識を広げたい"));
  assert.equal(reviewed.decision.decision.action, "finish");
  assert.equal((await next("snapshot")).snapshot.activeIntentionId, null);
  await authenticatedFetch(`${base}/input`, { method: "POST", body: JSON.stringify({ text: "FAIL_GENERATION" }) });
  const generationFailure = await completed("generation");
  const failedGeneration = await (await authenticatedFetch(`${base}/internal-events/${generationFailure.record.id}`)).json();
  assert.equal(failedGeneration.status, "failed");
  assert.equal(failedGeneration.httpStatus, 502);
  assert.equal(failedGeneration.response, "生成失敗の本文");
  assert.ok(failedGeneration.request);
  await completed("evaluation"); // 失敗を B に反映した後の判断
  await stream.return(undefined);
  const replay: unknown[] = [];
  for await (const event of events()) {
    if (event.type === "mode") break;
    replay.push(event);
  }
  assert.deepEqual(replay[0], session);
  const records = replay.filter((event: any) => event.type === "internal").map((event: any) => event.record);
  assert.equal(new Set(records.map((record) => record.id)).size, records.length);
  assert.equal(records.filter((record) => record.kind === "generation").length, 2);
  assert.equal(records.filter((record) => record.kind === "tool").length, 1);
  assert.deepEqual(records.find((record) => record.id === decision.record.id), decision.record);
  assert.deepEqual(records.find((record) => record.id === failure.record.id), failure.record);
  for (const record of records) assert.match(record.id, /^[0-9a-f]{8}-(?:[0-9a-f]{4}-){3}[0-9a-f]{12}$/);
  const log = await readFile(logFile, "utf8");
  assert.ok(log.includes("evaluation_io"));
  assert.ok(!log.includes("test-secret-never-record"));
});
