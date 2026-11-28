import assert from "node:assert/strict";
import { authenticatedFetch, testPassword } from "./http-client.ts";
import { spawn } from "node:child_process";
import { once } from "node:events";
import { cp, mkdir, mkdtemp, readFile, rm, symlink, writeFile } from "node:fs/promises";
import { createServer } from "node:net";
import { homedir } from "node:os";
import { join } from "node:path";
import { createInterface } from "node:readline";
import { test, type TestContext } from "node:test";
import type { AgentState, Snapshot } from "../src/agent.ts";

async function fixture(t: TestContext) {
  const root = join(import.meta.dirname, "..");
  const parent = join(homedir(), ".local/state/tsuki/tests");
  await mkdir(parent, { recursive: true });
  const directory = await mkdtemp(join(parent, "persistence-server-"));
  t.after(() => rm(directory, { recursive: true, force: true }));
  for (const path of ["src", "public", "package.json"]) {
    await cp(join(root, path), join(directory, path), { recursive: true });
  }
  const seed = join(directory, "seed");
  await cp(join(import.meta.dirname, "fixtures/seed"), seed, { recursive: true });
  await symlink(join(root, "node_modules"), join(directory, "node_modules"), "dir");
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
  await writeFile(join(directory, "config.json"), JSON.stringify(config));
  const base = `http://127.0.0.1:${port}`;
  function start(args: string[] = []) {
    const child = spawn(process.execPath, ["--import", join(import.meta.dirname, "fixtures/evaluation-fetch.mjs"), "src/server.ts", "--seed-dir", seed, ...args], {
      cwd: directory, env: { ...process.env, OPENAI_API_KEY: "test-secret-never-record", ADMIN_AUTH_PASSWORD: testPassword }, stdio: ["ignore", "pipe", "pipe"],
    });
    let stderr = "";
    child.stderr.on("data", (chunk) => { stderr += chunk; });
    const exited = once(child, "exit");
    t.after(async () => { child.kill("SIGTERM"); await exited; });
    const logs: Record<string, any>[] = [];
    const waiters = new Set<(log: Record<string, any>) => void>();
    const lines = createInterface({ input: child.stdout });
    lines.on("line", (line) => {
      const log = JSON.parse(line);
      logs.push(log);
      for (const waiter of [...waiters]) waiter(log);
    });
    function waitLog(predicate: (log: Record<string, any>) => boolean): Promise<Record<string, any>> {
      const previous = logs.find(predicate);
      if (previous) return Promise.resolve(previous);
      return new Promise((resolve, reject) => {
        const fail = (code: number | null) => { waiters.delete(receive); reject(new Error(`server exited ${code}: ${stderr}`)); };
        const receive = (log: Record<string, any>) => {
          if (!predicate(log)) return;
          waiters.delete(receive);
          child.off("exit", fail);
          resolve(log);
        };
        waiters.add(receive);
        child.once("exit", fail);
      });
    }
    return { child, exited, logs, waitLog, stop: async (signal: NodeJS.Signals = "SIGTERM") => { child.kill(signal); await exited; } };
  }
  async function snapshot(): Promise<Snapshot> {
    const response = await authenticatedFetch(`${base}/events`);
    const reader = response.body!.getReader();
    const decoder = new TextDecoder();
    let buffer = "";
    try {
      while (true) {
        const { value, done } = await reader.read();
        if (done) throw new Error("missing snapshot");
        buffer += decoder.decode(value, { stream: true });
        let end: number;
        while ((end = buffer.indexOf("\n\n")) !== -1) {
          const frame = buffer.slice(0, end);
          buffer = buffer.slice(end + 2);
          const event = JSON.parse(frame.slice(6));
          if (event.type === "snapshot") return event.snapshot;
        }
      }
    } finally { await reader.cancel(); }
  }
  return { directory, seed, base, start, snapshot };
}

test("指定先へ更新時に保存し、強制終了後も同じ BDI・会話から再開する。指定なしは従来どおり", { timeout: 10000 }, async (t) => {
  const f = await fixture(t);
  const stateDirectory = join(f.directory, "agent data");
  const statePath = join(stateDirectory, "state.json");
  const first = f.start(["--data-dir", "agent data"]);
  const listening = await first.waitLog((log) => log.event === "listening");
  assert.equal(listening.stateFile, statePath);
  assert.equal(listening.logFile.startsWith(join(stateDirectory, "logs/")), true);
  assert.equal((await f.snapshot()).clock.canAdvance, false);
  assert.equal((await authenticatedFetch(`${f.base}/clock/advance`, { method: "POST", body: JSON.stringify({ seconds: 3600 }) })).status, 403);
  await authenticatedFetch(`${f.base}/input`, { method: "POST", body: JSON.stringify({ text: "GENERATE_REPLY 保存する会話" }) });
  await first.waitLog((log) => log.event === "evaluation_completed" && log.trace.context.observation?.type === "agent_utterance");
  const saved: AgentState = JSON.parse(await readFile(statePath, "utf8"));
  assert.equal(saved.version, 4);
  assert.equal(saved.activeIntentionId, saved.intentions[0].id);
  assert.ok(saved.beliefs.some((b) => b.source === "user" && b.text.includes("保存する会話")));
  assert.ok(saved.history.some((h) => h.type === "intention" && h.status === "completed" && h.output === "こんにちは"));
  await first.stop("SIGKILL");
  const second = f.start(["--data-dir", stateDirectory]);
  await second.waitLog((log) => log.event === "listening");
  const restored = await f.snapshot();
  assert.deepEqual(restored.beliefs, saved.beliefs);
  assert.deepEqual(restored.intentions, saved.intentions);
  assert.deepEqual(restored.history, saved.history);
  assert.equal(restored.activeIntentionId, saved.activeIntentionId);
  assert.equal(restored.execution, null);
  assert.equal(restored.clock.advancedMs, 0);
  assert.deepEqual(JSON.parse(await readFile(statePath, "utf8")).desires, saved.desires);
  assert.equal(second.logs.some((log) => log.event === "evaluation_start" || log.event === "generation_start"), false);
  await second.stop();
  const beforeDebug = await readFile(statePath, "utf8");
  const debug = f.start();
  const debugListening = await debug.waitLog((log) => log.event === "listening");
  assert.equal(debugListening.stateFile, null);
  assert.equal(debugListening.logFile.startsWith(join(homedir(), ".local/state/tsuki/logs/")), true);
  const fresh = await f.snapshot();
  assert.deepEqual(fresh.history, []);
  assert.equal(fresh.activeIntentionId, null);
  assert.ok(!fresh.beliefs.some((b) => b.text.includes("保存する会話")));
  assert.equal(fresh.clock.canAdvance, true);
  assert.equal((await authenticatedFetch(`${f.base}/clock/advance`, { method: "POST", body: JSON.stringify({ seconds: 60 }) })).status, 204);
  assert.equal((await f.snapshot()).clock.advancedMs, 60000);
  await debug.stop();
  assert.equal(await readFile(statePath, "utf8"), beforeDebug);
  const log = await readFile(listening.logFile, "utf8");
  assert.ok(log.includes("state_saved"));
  assert.ok(!log.includes("test-secret-never-record"));
});

test("破損した状態ファイルは起動エラーになり、元ファイルを保持する", { timeout: 10000 }, async (t) => {
  const f = await fixture(t);
  const stateDirectory = join(f.directory, "broken");
  await mkdir(stateDirectory);
  const statePath = join(stateDirectory, "state.json");
  await writeFile(statePath, "{broken");
  const server = f.start(["--data-dir", stateDirectory]);
  await server.waitLog((log) => log.event === "state_load_failed");
  const [code] = await server.exited;
  assert.equal(code, 1);
  assert.equal(await readFile(statePath, "utf8"), "{broken");
  assert.ok(!server.logs.some((log) => log.event === "listening"));
});

test("実行中に状態を書けなくなればログを残して終了し、未保存の入力を評価しない", { timeout: 10000 }, async (t) => {
  const f = await fixture(t);
  const stateDirectory = join(f.directory, "unwritable");
  const server = f.start(["--data-dir", stateDirectory]);
  await server.waitLog((log) => log.event === "listening");
  const statePath = join(stateDirectory, "state.json");
  await rm(statePath);
  await mkdir(statePath);
  const input = authenticatedFetch(`${f.base}/input`, { method: "POST", body: JSON.stringify({ text: "保存できない入力" }) }).catch(() => undefined);
  await server.waitLog((log) => log.event === "state_save_failed");
  const [code] = await server.exited;
  await input;
  assert.equal(code, 1);
  assert.ok(!server.logs.some((log) => log.event === "evaluation_start"));
});

test("画面がなくても設定どおりに tick し、最後の切断と再起動を越える", { timeout: 10000 }, async (t) => {
  const f = await fixture(t);
  const path = join(f.directory, "config.json");
  const config = JSON.parse(await readFile(path, "utf8"));
  config.tickIntervalSeconds = 1;
  const advance = () => authenticatedFetch(f.base + "/clock/advance", { method: "POST", body: '{"seconds":2}' });
  config.mode = "active";
  await writeFile(path, JSON.stringify(config));
  const active = f.start();
  await active.waitLog((log) => log.event === "listening");
  const ticks = () => active.logs.filter((log) => log.event === "tick_skipped").length;
  await advance();
  await active.waitLog((log) => log.event === "tick_skipped");
  assert.equal(active.logs.some((log) => log.event === "client_connected"), false);
  await f.snapshot();
  await active.waitLog((log) => log.event === "client_disconnected");
  const before = ticks();
  await advance();
  await active.waitLog((log) => log.event === "tick_skipped" && ticks() > before);
  await active.stop();

  config.mode = "passive";
  await writeFile(path, JSON.stringify(config));
  const passive = f.start();
  await passive.waitLog((log) => log.event === "listening" && log.mode === "passive");
  await f.snapshot();
  await advance();
  await authenticatedFetch(f.base + "/input", { method: "POST", body: '{"text":"passive input"}' });
  await passive.waitLog((log) => log.event === "evaluation_completed");
  assert.equal(passive.logs.some((log) => ["tick_started", "tick_skipped"].includes(log.event)), false);
  await passive.stop();
});

test("画面・イベント・操作は同じ認証を要求する", { timeout: 10000 }, async (t) => {
  const f = await fixture(t);
  const server = f.start();
  await server.waitLog((log) => log.event === "listening");
  for (const [method, route] of [["GET", "/"], ["GET", "/events"], ["GET", "/internal-events/00000000-0000-4000-8000-000000000000"], ["POST", "/input"], ["POST", "/clock/advance"]]) {
    const denied = await fetch(f.base + route, { method });
    assert.equal(denied.status, 401);
    assert.match(denied.headers.get("www-authenticate")!, /Basic/);
  }
  assert.equal((await fetch(f.base + "/", { headers: { authorization: "Basic invalid" } })).status, 401);
  assert.equal((await authenticatedFetch(f.base + "/")).status, 200);
  assert.equal((await authenticatedFetch(f.base + "/health")).status, 204);
  assert.equal((await authenticatedFetch(f.base + "/mode", { method: "POST", body: '{"mode":"active"}' })).status, 404);
  await server.stop();
});

test("通常起動と配備前チェックは初期 BDI ファイルがなくても保存状態から続く", { timeout: 10000 }, async (t) => {
  const f = await fixture(t);
  const args = ["--data-dir", "agent"];
  const first = f.start(args);
  await first.waitLog((log) => log.event === "listening");
  await authenticatedFetch(f.base + "/input", { method: "POST", body: '{"text":"保存した会話"}' });
  await first.waitLog((log) => log.event === "evaluation_completed");
  await first.stop();
  const stateFile = join(f.directory, "agent", "state.json");
  const saved = await readFile(stateFile, "utf8");
  await rm(join(f.seed, "state.json"));

  const check = f.start([...args, "--check-seed"]);
  assert.equal((await check.exited)[0], 0);
  assert.ok(check.logs.some((log) => log.event === "startup_check_passed" && log.source === "saved_state"));
  assert.equal(await readFile(stateFile, "utf8"), saved);
  const restarted = f.start(args);
  await restarted.waitLog((log) => log.event === "listening");
  assert.deepEqual((await f.snapshot()).history, JSON.parse(saved).history);
  await restarted.stop();

  await writeFile(join(f.seed, "identity.json"), '{"subject":"","counterpart":"訪問者"}');
  const badIdentity = f.start([...args, "--check-seed"]);
  assert.equal((await badIdentity.exited)[0], 1);
  assert.ok(badIdentity.logs.some((log) => log.event === "startup_failed" && log.message.includes("subject")));
});

test("初回は初期 BDI が必須で、旧状態の移行には初期の I だけを使う", { timeout: 10000 }, async (t) => {
  const f = await fixture(t);
  const args = ["--data-dir", "agent"];
  const seedPath = join(f.seed, "state.json");
  const first = f.start(args);
  await first.waitLog((log) => log.event === "listening");
  await first.stop();
  const stateFile = join(f.directory, "agent", "state.json");
  const saved = JSON.parse(await readFile(stateFile, "utf8"));
  const legacy = JSON.stringify({ ...saved, version: 3, intentions: saved.intentions.filter((i: { means: string }) => i.means === "speech") });
  await writeFile(stateFile, legacy);
  await rm(seedPath);
  const missing = f.start([...args, "--check-seed"]);
  assert.equal((await missing.exited)[0], 1);
  assert.equal(await readFile(stateFile, "utf8"), legacy);

  await writeFile(seedPath, JSON.stringify({ version: 2, intentions: saved.intentions }));
  const migrating = f.start(args);
  await migrating.waitLog((log) => log.event === "listening");
  assert.deepEqual((await f.snapshot()).intentions, saved.intentions);
  await migrating.stop();
  const fresh = f.start(["--data-dir", "fresh", "--check-seed"]);
  assert.equal((await fresh.exited)[0], 1);
  assert.ok(fresh.logs.some((log) => log.event === "startup_failed" && log.message.includes("beliefs")));
});
