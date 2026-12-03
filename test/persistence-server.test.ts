import assert from "node:assert/strict";
import { WebSocket } from "ws";
import { command, connect } from "./realtime-client.ts";
import { readFileSync, writeFileSync } from "node:fs";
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
  const config = JSON.parse(await readFile(join(root, "config.example.json"), "utf8"));
  config.host = "127.0.0.1";
  config.port = port;
  config.tickIntervalSeconds = 3600;
  config.outputCharsPerSecond = 10000;
  await writeFile(join(directory, "config.json"), JSON.stringify(config));
  const base = `http://127.0.0.1:${port}`;
  function start(dataDir: string | null = null, checkSeed = false) {
    const path = join(directory, "config.json");
    const settings = JSON.parse(readFileSync(path, "utf8"));
    writeFileSync(path, JSON.stringify({ ...settings, seedDir: seed, dataDir }));
    const args = checkSeed ? ["--check-seed"] : [];
    const child = spawn(process.execPath, ["--import", join(import.meta.dirname, "fixtures/evaluation-fetch.mjs"), "src/server.ts", ...args], {
      cwd: directory, env: { ...process.env, OPENAI_API_KEY: "test-secret-never-record" }, stdio: ["ignore", "pipe", "pipe"],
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
    for await (const event of (await connect(base)).events) {
      if (event.type === "snapshot") return event.snapshot;
    }
    throw new Error("connection closed before snapshot");
  }
  return { directory, seed, base, start, snapshot };
}

test("指定先へ更新時に保存し、強制終了後も同じ BDI・会話から再開する。指定なしは従来どおり", { timeout: 10000 }, async (t) => {
  const f = await fixture(t);
  const stateDirectory = join(f.directory, "agent data");
  const statePath = join(stateDirectory, "state.json");
  const first = f.start("agent data");
  const listening = await first.waitLog((log) => log.event === "listening");
  assert.equal(listening.stateFile, statePath);
  assert.equal(listening.logFile.startsWith(join(stateDirectory, "logs/")), true);
  assert.equal((await f.snapshot()).clock.canAdvance, false);
  assert.equal((await command(f.base, { type: "advance_clock", seconds: 3600 })).error, "clock advance requires dataDir: null");
  await command(f.base, { type: "input", text: "GENERATE_REPLY 保存する会話" });
  await first.waitLog((log) => log.event === "evaluation_completed" && log.trace.context.observation?.type === "agent_utterance");
  const saved: AgentState = JSON.parse(await readFile(statePath, "utf8"));
  assert.equal(saved.version, 4);
  assert.equal(saved.activeIntentionId, saved.intentions[0].id);
  assert.ok(saved.beliefs.some((b) => b.source === "user" && b.text.includes("保存する会話")));
  assert.ok(saved.history.some((h) => h.type === "intention" && h.status === "completed" && h.output === "こんにちは"));
  await first.stop("SIGKILL");
  const second = f.start(stateDirectory);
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
  assert.equal((await command(f.base, { type: "advance_clock", seconds: 60 })).ok, true);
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
  const server = f.start(stateDirectory);
  await server.waitLog((log) => log.event === "state_load_failed");
  const [code] = await server.exited;
  assert.equal(code, 1);
  assert.equal(await readFile(statePath, "utf8"), "{broken");
  assert.ok(!server.logs.some((log) => log.event === "listening"));
});

test("旧会話Dを初期化と復元で移行し、事前確認では保存せず会話と水準を保持する", { timeout: 10000 }, async (t) => {
  const f = await fixture(t);
  const seedPath = join(f.seed, "state.json");
  const seed = JSON.parse(await readFile(seedPath, "utf8"));
  const { counterpart } = JSON.parse(await readFile(join(f.seed, "identity.json"), "utf8"));
  const oldConditions = {
    activatedBy: [],
    satisfiedBy: [
      { when: `${counterpart}が続きを返す`, amount: 0.1 },
      { when: `${counterpart}と話したかったことを十分にやり取りできた`, amount: 0.4 },
    ],
  };
  Object.assign(seed.desires[0], oldConditions);
  const seedContents = JSON.stringify(seed);
  await writeFile(seedPath, seedContents);
  const stateDirectory = join(f.directory, "agent");
  const statePath = join(stateDirectory, "state.json");
  const first = f.start(stateDirectory);
  await first.waitLog((log) => log.event === "listening");
  assert.equal(first.logs.find((log) => log.event === "desire_conditions_migrated")?.source, "seed");
  await command(f.base, { type: "input", text: "GENERATE_REPLY 移行前の会話" });
  await first.waitLog((log) => log.event === "evaluation_completed" && log.trace.context.observation?.type === "agent_utterance");
  await first.stop();
  const saved: AgentState = JSON.parse(await readFile(statePath, "utf8"));
  assert.deepEqual(saved.desires[0].activatedBy, [`${counterpart}から話しかけられる`]);
  const newConditions = { activatedBy: saved.desires[0].activatedBy, satisfiedBy: saved.desires[0].satisfiedBy };
  assert.ok(saved.history.some((h) => h.type === "intention" && h.output === "こんにちは"));
  Object.assign(saved.desires[0], oldConditions, { level: 0.6161234 });
  const previous = JSON.stringify(saved);
  await writeFile(statePath, previous);
  const check = f.start(stateDirectory, true);
  const [code] = await check.exited;
  assert.equal(code, 0);
  assert.equal(check.logs.find((log) => log.event === "desire_conditions_migrated")?.source, "saved_state");
  assert.equal(await readFile(statePath, "utf8"), previous);
  const second = f.start(stateDirectory);
  await second.waitLog((log) => log.event === "listening");
  await second.stop();
  const migrated: AgentState = JSON.parse(await readFile(statePath, "utf8"));
  Object.assign(saved.desires[0], newConditions);
  assert.deepEqual({ ...migrated, savedAt: saved.savedAt }, saved);
  assert.equal(second.logs.some((log) => log.event === "evaluation_start"), false);
  const third = f.start(stateDirectory);
  await third.waitLog((log) => log.event === "listening");
  await third.stop();
  assert.equal(third.logs.some((log) => log.event === "desire_conditions_migrated"), false);
  assert.equal(await readFile(seedPath, "utf8"), seedContents);
});

test("実行中に状態を書けなくなればログを残して終了し、未保存の入力を評価しない", { timeout: 10000 }, async (t) => {
  const f = await fixture(t);
  const stateDirectory = join(f.directory, "unwritable");
  const server = f.start(stateDirectory);
  await server.waitLog((log) => log.event === "listening");
  const statePath = join(stateDirectory, "state.json");
  await rm(statePath);
  await mkdir(statePath);
  const input = command(f.base, { type: "input", text: "保存できない入力" }).catch(() => undefined);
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
  const advance = () => command(f.base, { type: "advance_clock", seconds: 2 });
  config.mode = "active";
  await writeFile(path, JSON.stringify(config));
  const active = f.start();
  await active.waitLog((log) => log.event === "listening");
  const ticks = () => active.logs.filter((log) => log.event === "tick_skipped").length;
  await active.waitLog((log) => log.event === "tick_skipped");
  assert.equal(active.logs.some((log) => log.event === "client_connected"), false);
  await f.snapshot();
  await active.waitLog((log) => log.event === "client_disconnected");
  const before = ticks();
  await advance();
  await active.waitLog((log) => log.event === "tick_skipped" && ticks() > before);
  const change = (mode: string) => command(f.base, { type: "set_mode", mode });
  assert.equal((await change("passive")).ok, true);
  const paused = ticks();
  await advance();
  assert.equal(ticks(), paused);
  assert.equal((await change("active")).ok, true);
  assert.equal((await change("active")).ok, true);
  await advance();
  await active.waitLog((log) => log.event === "tick_skipped" && ticks() > paused);
  assert.equal(active.logs.filter(log => log.event === "tick_started").length, 2);
  assert.equal((await change("passive")).ok, true);
  await active.stop();
  assert.equal(JSON.parse(await readFile(path, "utf8")).mode, "passive");

  const passive = f.start();
  await passive.waitLog((log) => log.event === "listening" && log.mode === "passive");
  await f.snapshot();
  await advance();
  await command(f.base, { type: "input", text: "passive input" });
  await passive.waitLog((log) => log.event === "evaluation_completed");
  assert.equal(passive.logs.some((log) => ["tick_started", "tick_skipped"].includes(log.event)), false);
  await passive.stop();
});

test("ローカル画面を認証なしで開け、不正なモードは設定を変えない", { timeout: 10000 }, async (t) => {
  const f = await fixture(t);
  const server = f.start();
  await server.waitLog((log) => log.event === "listening");
  const page = await fetch(f.base);
  assert.equal(page.status, 200);
  assert.equal(page.headers.get("www-authenticate"), null);
  assert.equal((await fetch(f.base + "/health")).status, 204);
  const path = join(f.directory, "config.json");
  const original = await readFile(path, "utf8");
  assert.equal((await command(f.base, { type: "set_mode", mode: "invalid" })).error, "mode must be active or passive");
  assert.equal(await readFile(path, "utf8"), original);
  const current = JSON.parse(original).mode;
  const next = current === "active" ? "passive" : "active";
  await rm(path);
  const result = await command(f.base, { type: "set_mode", mode: next });
  assert.equal(result.error, "could not save mode");
  await server.waitLog(log => log.event === "mode_save_failed");
  assert.equal(server.logs.some(log => log.event === "mode_changed"), false);
  await server.stop();
});

test("WebSocket は同一 Origin で接続し、未対応のフレームを明示的に拒む", { timeout: 10000 }, async (t) => {
  const f = await fixture(t);
  const server = f.start();
  await server.waitLog(log => log.event === "listening");
  const url = new URL("/ws", f.base.replace("http:", "ws:"));
  const foreign = new WebSocket(url, { origin: "https://other.example" });
  const [error] = await once(foreign, "error");
  assert.match(error.message, /403/);
  for (const [payload, code] of [[Buffer.from([1]), 1003], ["{", 1007], ['{"type":"input"}', 1008]] as const) {
    const socket = new WebSocket(url, { origin: f.base });
    await once(socket, "open");
    const closed = once(socket, "close");
    socket.send(payload);
    assert.equal((await closed)[0], code);
  }
});

test("通常起動と配備前チェックは初期 BDI ファイルがなくても保存状態から続く", { timeout: 10000 }, async (t) => {
  const f = await fixture(t);
  const first = f.start("agent");
  await first.waitLog((log) => log.event === "listening");
  await command(f.base, { type: "input", text: "保存した会話" });
  await first.waitLog((log) => log.event === "evaluation_completed");
  await first.stop();
  const stateFile = join(f.directory, "agent", "state.json");
  const saved = await readFile(stateFile, "utf8");
  await rm(join(f.seed, "state.json"));

  const check = f.start("agent", true);
  assert.equal((await check.exited)[0], 0);
  assert.ok(check.logs.some((log) => log.event === "startup_check_passed" && log.source === "saved_state"));
  assert.equal(await readFile(stateFile, "utf8"), saved);
  const restarted = f.start("agent");
  await restarted.waitLog((log) => log.event === "listening");
  assert.deepEqual((await f.snapshot()).history, JSON.parse(saved).history);
  await restarted.stop();

  await writeFile(join(f.seed, "identity.json"), '{"subject":"","counterpart":"訪問者"}');
  const badIdentity = f.start("agent", true);
  assert.equal((await badIdentity.exited)[0], 1);
  assert.ok(badIdentity.logs.some((log) => log.event === "startup_failed" && log.message.includes("subject")));
});

test("初回は初期 BDI が必須で、旧状態の移行には初期の I だけを使う", { timeout: 10000 }, async (t) => {
  const f = await fixture(t);
  const seedPath = join(f.seed, "state.json");
  const first = f.start("agent");
  await first.waitLog((log) => log.event === "listening");
  await first.stop();
  const stateFile = join(f.directory, "agent", "state.json");
  const saved = JSON.parse(await readFile(stateFile, "utf8"));
  const legacy = JSON.stringify({ ...saved, version: 3, intentions: saved.intentions.filter((i: { means: string }) => i.means === "speech") });
  await writeFile(stateFile, legacy);
  await rm(seedPath);
  const missing = f.start("agent", true);
  assert.equal((await missing.exited)[0], 1);
  assert.equal(await readFile(stateFile, "utf8"), legacy);

  await writeFile(seedPath, JSON.stringify({ version: 2, intentions: saved.intentions }));
  const migrating = f.start("agent");
  await migrating.waitLog((log) => log.event === "listening");
  assert.deepEqual((await f.snapshot()).intentions, saved.intentions);
  await migrating.stop();
  const fresh = f.start("fresh", true);
  assert.equal((await fresh.exited)[0], 1);
  assert.ok(fresh.logs.some((log) => log.event === "startup_failed" && log.message.includes("beliefs")));
});

test("会話画面は小窓と携帯で同じ発話を受け取り、送信失敗時は下書きを残す", { timeout: 10000 }, async (t) => {
  const f = await fixture(t);
  const server = f.start();
  await server.waitLog(log => log.event === "listening");
  const { chromium } = await import("playwright-core");
  const browser = await chromium.launch();
  try {
    const desktop = await browser.newPage({ viewport: { width: 700, height: 250 } });
    const mobile = await browser.newPage({ viewport: { width: 360, height: 640 } });
    let dropNext = true;
    await desktop.routeWebSocket("**/ws", route => {
      const serverSide = route.connectToServer();
      route.onMessage(message => {
        if (dropNext) {
          dropNext = false;
          route.close({ code: 1000 });
          serverSide.close();
        } else {
          serverSide.send(message);
        }
      });
    });
    for (const page of [desktop, mobile]) {
      await page.goto(f.base + "/gui", { waitUntil: "domcontentloaded" });
      await page.locator("#connection:empty").waitFor({ state: "attached" });
      assert.equal(await page.locator(".portrait").isVisible(), true);
      assert.ok(await page.getByRole("textbox").evaluate(el => el.getBoundingClientRect().bottom <= window.innerHeight));
    }
    const draft = desktop.getByRole("textbox");
    await draft.fill("GENERATE_REPLY 会話アプリ");
    await draft.press("Enter");
    await desktop.getByRole("alert").waitFor();
    assert.equal(await draft.inputValue(), "GENERATE_REPLY 会話アプリ");
    await desktop.locator("#connection:empty").waitFor({ state: "attached" });
    await draft.press("Enter");
    for (const page of [desktop, mobile]) {
      await page.getByText("こんにちは", { exact: true }).waitFor();
    }
    await mobile.getByRole("link", { name: "設定・状態" }).click();
    await mobile.getByRole("link", { name: "会話画面" }).click();
    await mobile.getByText("こんにちは", { exact: true }).waitFor();
  } finally {
    await browser.close();
  }
});
