import assert from "node:assert/strict";
import { generateKeyPairSync } from "node:crypto";
import { mkdir, readFile, writeFile } from "node:fs/promises";
import { ADDED_SETTINGS } from "../src/config.ts";
import { join } from "node:path";
import { test } from "node:test";
import { contractViolation } from "../src/contract.ts";
import { command, connect } from "./realtime-client.ts";
import { fixture } from "./server-fixture.ts";

// 中身は検証しないが、PNG として扱える最小の先頭
const png = Buffer.concat([Buffer.from([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a]), Buffer.from("tsuki-test-image")]);

/** 接続中に届いたイベントをすべて契約と照合する */
async function watch(base: string) {
  const { socket, events } = await connect(base);
  const received: Record<string, any>[] = [];
  const violations: string[] = [];
  const done = (async () => {
    for await (const event of events) {
      received.push(event);
      const violation = contractViolation("events.schema.json", event);
      if (violation) violations.push(`${event.type}: ${violation}`);
    }
  })();
  return {
    socket, received, violations,
    send: (fields: Record<string, unknown>, id: number) => socket.send(JSON.stringify({ id, ...fields })),
    close: async () => { socket.close(); await done; },
  };
}

test("画像付きの入力を保存して認識し、画像と履歴を HTTP で取得できる。不正な画像は理由を返して拒否する", { timeout: 15000 }, async (t) => {
  const f = await fixture(t);
  const server = f.start("agent");
  await server.waitLog((log) => log.event === "listening");
  const watcher = await watch(f.base);
  const data = png.toString("base64");
  assert.equal((await command(f.base, { type: "input", text: "これ見て", images: [{ mimeType: "image/png", data }] })).ok, true);
  const perceived = await server.waitLog((log) => log.event === "perception_completed");
  assert.deepEqual(perceived.descriptions, ["机の上の小さな鉢植え1"]);
  await server.waitLog((log) => log.event === "evaluation_completed" && log.trace.context.observation?.type === "user_message");
  const snapshot = await f.snapshot();
  const entry = snapshot.history.find((h) => h.type === "user_input");
  assert.ok(entry?.type === "user_input" && entry.images?.length === 1);
  const id = entry.images![0];
  assert.ok(snapshot.beliefs.some((b) => b.text === "ユーザーは「これ見て」と発言し、画像を1枚見せた。画像1: 机の上の小さな鉢植え1"));
  const image = await fetch(`${f.base}/media/${id}`);
  assert.equal(image.status, 200);
  assert.equal(image.headers.get("content-type"), "image/png");
  assert.equal(image.headers.get("x-content-type-options"), "nosniff");
  assert.deepEqual(Buffer.from(await image.arrayBuffer()), png);
  assert.equal((await fetch(`${f.base}/media/${"0".repeat(64)}`)).status, 404);

  const jpegAsPng = Buffer.from([0xff, 0xd8, 0xff, 0x00]).toString("base64");
  assert.equal((await command(f.base, { type: "input", images: [{ mimeType: "image/png", data: jpegAsPng }] })).error, "image data does not match image/png");
  assert.match((await command(f.base, { type: "input", images: [{ mimeType: "image/bmp", data }] })).error, /mimeType/);
  assert.match((await command(f.base, { type: "input", images: Array(5).fill({ mimeType: "image/png", data }) })).error, /images/);
  assert.equal((await command(f.base, { type: "input", text: "  " })).error, "text or images are required");
  assert.equal((await command(f.base, { type: "register_push", token: "device" })).error, "push notifications are not configured");

  const history = await (await fetch(`${f.base}/history?limit=10`)).json();
  assert.equal(contractViolation("http.schema.json#/$defs/History", history), null);
  assert.deepEqual(history.entries.find((h: { type: string }) => h.type === "user_input"), entry);
  assert.equal((await fetch(`${f.base}/history?before=yesterday`)).status, 400);

  await watcher.close();
  assert.deepEqual(watcher.violations, []);
  assert.ok(watcher.received.some((event) => event.type === "snapshot"));
  await server.stop();
  const log = await readFile(join(f.directory, "agent", "logs", (await import("node:fs")).readdirSync(join(f.directory, "agent", "logs"))[0]), "utf8");
  assert.ok(!log.includes(data), "image bytes must not be logged");
  assert.ok(log.includes("bytes omitted"));
});

test("見ている画面が無いときの発話を登録端末へ通知し、無効になった端末を外す。見ている間は通知しない", { timeout: 15000 }, async (t) => {
  const f = await fixture(t);
  const { privateKey } = generateKeyPairSync("rsa", { modulusLength: 2048 });
  const key = JSON.stringify({
    type: "service_account", client_email: "push@test-project.example", token_uri: "https://oauth2.example.test/token",
    private_key: privateKey.export({ type: "pkcs8", format: "pem" }),
  });
  const half = f.start("agent", true, { FCM_PROJECT_ID: "test-project" });
  assert.equal((await half.exited)[0], 1);
  assert.ok(half.logs.some((log) => log.event === "startup_failed" && log.message === "FCM_PROJECT_ID and GCP_SERVICE_ACCOUNT_KEY must be set together"));
  const server = f.start("agent", false, { FCM_PROJECT_ID: "test-project", GCP_SERVICE_ACCOUNT_KEY: key });
  await server.waitLog((log) => log.event === "push_enabled");
  await server.waitLog((log) => log.event === "listening");
  for (const token of ["device-1", "expired-device"]) assert.equal((await command(f.base, { type: "register_push", token })).ok, true);

  assert.equal((await command(f.base, { type: "input", text: "GENERATE_REPLY 誰も見ていない" })).ok, true);
  await server.waitLog((log) => log.event === "push_token_removed" && log.reason === "unregistered");
  await server.waitLog((log) => log.event === "push_sent" && log.result === "sent");
  const tokens = JSON.parse(await readFile(join(f.directory, "agent", "push-tokens.json"), "utf8"));
  assert.deepEqual(tokens.tokens.map((item: { token: string }) => item.token), ["device-1"]);

  const viewer = await watch(f.base);
  viewer.send({ type: "presence", visible: true }, 1);
  await server.waitLog((log) => log.event === "presence_changed" && log.visible === true);
  assert.equal((await command(f.base, { type: "input", text: "GENERATE_REPLY 見ている" })).ok, true);
  await server.waitLog((log) => log.event === "push_skipped" && log.reason === "client_visible");
  assert.equal(server.logs.filter((log) => log.event === "push_sent").length, 2);
  await viewer.close();
  assert.deepEqual(viewer.violations, []);
  await server.stop();
  assert.ok(!(await readFile(server.logs.find((log) => log.event === "listening")!.logFile, "utf8")).includes("push-access-token"));
});

test("契約に合わないコマンドは理由を返して拒否し、接続は保つ", { timeout: 10000 }, async (t) => {
  const f = await fixture(t);
  const server = f.start();
  await server.waitLog((log) => log.event === "listening");
  const watcher = await watch(f.base);
  watcher.send({ type: "unknown" }, 1);
  watcher.send({ type: "presence", visible: "yes" }, 2);
  watcher.send({ type: "set_mode", mode: "passive", extra: true }, 3);
  watcher.send({ type: "advance_clock", seconds: -1 }, 4);
  while (watcher.received.filter((event) => event.type === "result").length < 4) await new Promise((resolve) => setTimeout(resolve, 10));
  const results = watcher.received.filter((event) => event.type === "result");
  assert.deepEqual(results.map((r) => r.ok), [false, false, false, false]);
  assert.match(results[0].error, /\/type/);
  assert.match(results[1].error, /\/visible/);
  assert.match(results[2].error, /extra/);
  assert.match(results[3].error, /\/seconds/);
  assert.equal(watcher.socket.readyState, watcher.socket.OPEN);
  await watcher.close();
  assert.deepEqual(watcher.violations, []);
});

test("会話画面で画像を添付して送り、内部の記録を会話に並べ、端末ログを検索でき、前の会話を読める", { timeout: 20000 }, async (t) => {
  const f = await fixture(t);
  const journal = join(f.directory, "agent", "journal");
  await mkdir(journal, { recursive: true });
  const at = "2025-01-01T00:00:00.000Z";
  const entries = Array.from({ length: 55 }, (_, i) => [
    { type: "user_input", at, text: `古い話題${i}` },
    { type: "execution", id: `silent-${i}`, at, endedAt: at, status: "completed", call: null, output: "", trigger: { type: "belief_update" } },
  ]).flat();
  await writeFile(join(journal, "2025-01.jsonl"), entries.map((entry) => JSON.stringify({ entry }) + "\n").join(""));
  const server = f.start("agent");
  await server.waitLog((log) => log.event === "listening");
  for (let i = 55; i < 77; i++) {
    assert.equal((await command(f.base, { type: "input", text: `古い話題${i}` })).ok, true);
  }
  const { chromium } = await import("playwright-core");
  const browser = await chromium.launch();
  t.after(() => browser.close());
  const page = await browser.newPage({ viewport: { width: 700, height: 400 } });
  await page.goto(f.base + "/gui", { waitUntil: "domcontentloaded" });
  await page.locator("#connection:empty").waitFor({ state: "attached" });
  await server.waitLog((log) => log.event === "presence_changed" && log.visible === true);

  const history = page.getByLabel("会話履歴");
  const messages = history.locator(".message");
  const topics = Array.from({ length: 77 }, (_, i) => `古い話題${i}`);
  await page.getByText("古い話題76", { exact: true }).waitFor();
  assert.deepEqual(await messages.allTextContents(), topics.slice(-20));
  for (const start of [37, 17, 0]) {
    const previous = messages.first();
    const previousText = await previous.textContent();
    const previousTop = await history.evaluate((el) => {
      el.scrollTop = 0;
      return el.querySelector(".message")!.getBoundingClientRect().top;
    });
    await page.getByText(topics[start], { exact: true }).waitFor();
    assert.deepEqual(await messages.allTextContents(), topics.slice(start));
    const anchoredTop = await history.evaluate((el, text) => [...el.querySelectorAll(".message")].find((row) => row.textContent === text)!.getBoundingClientRect().top, previousText);
    assert.ok(Math.abs(previousTop - anchoredTop) <= 1, `row moved from ${previousTop} to ${anchoredTop}`);
  }

  const pixel = Buffer.from("iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg==", "base64");
  await page.getByLabel("画像を添付").setInputFiles({ name: "photo.png", mimeType: "image/png", buffer: pixel });
  await page.getByRole("img", { name: "添付する画像 1" }).waitFor();
  await page.getByRole("textbox", { name: "メッセージ" }).fill("GENERATE_REPLY これ見て");
  await page.getByRole("button", { name: "送信" }).click();
  await page.getByRole("img", { name: "見せた画像" }).waitFor();
  assert.equal(await page.getByRole("img", { name: "添付する画像 1" }).count(), 0);
  await page.getByText("こんにちは", { exact: true }).waitFor();
  const stored = await server.waitLog((log) => log.event === "image_stored");
  assert.equal(stored.mimeType, "image/jpeg");

  assert.equal(await page.locator(".message.internal").count(), 0);
  await page.getByLabel("内部").check();
  await page.locator(".message.internal").first().waitFor();
  const evaluation = page.locator(".message.internal", { hasText: "判断" }).last();
  await evaluation.locator("summary").click();
  await evaluation.locator("pre", { hasText: '"kind": "evaluation"' }).waitFor();
  await page.reload({ waitUntil: "domcontentloaded" });
  await page.locator(".message.internal").first().waitFor();

  assert.equal(await messages.count(), 20);
  await page.getByRole("button", { name: "ログ" }).click();
  const list = page.getByRole("list", { name: "ログ一覧" });
  await list.getByText(/INFO ws connected/).first().waitFor();
  await page.getByRole("searchbox", { name: "ログを検索" }).fill("image prepared");
  assert.equal(await list.locator("li").count(), 1);
  await page.getByRole("searchbox", { name: "ログを検索" }).fill("(");
  await page.getByText("正規表現として読めないため、文字列として検索している").waitFor();
});

test("後から加えた設定項目が無ければ、起動時に書き足して記録し、事前確認では書き換えない", { timeout: 15000 }, async (t) => {
  const f = await fixture(t);
  const example = JSON.parse(await readFile(join(import.meta.dirname, "..", "config.example.json"), "utf8"));
  for (const [key, value] of Object.entries(ADDED_SETTINGS)) assert.deepEqual(example[key], value);
  const configPath = join(f.directory, "config.json");
  const current = JSON.parse(await readFile(configPath, "utf8"));
  for (const key of Object.keys(ADDED_SETTINGS)) delete current[key];
  await writeFile(configPath, JSON.stringify(current));
  const check = f.start("agent", true);
  assert.equal((await check.exited)[0], 0);
  const checked = JSON.parse(await readFile(configPath, "utf8"));
  for (const key of Object.keys(ADDED_SETTINGS)) assert.equal(key in checked, false);
  assert.equal(check.logs.find((log) => log.event === "settings_migrated")?.written, false);

  const server = f.start("agent");
  await server.waitLog((log) => log.event === "listening");
  const migrated = JSON.parse(await readFile(configPath, "utf8"));
  for (const [key, value] of Object.entries(ADDED_SETTINGS)) assert.deepEqual(migrated[key], value);
  assert.equal(migrated.mode, current.mode);
  await server.waitLog((log) => log.event === "state_saved");
  await server.stop();

  // 保存した状態から再開しても、二重に加えない。
  const again = f.start("agent");
  await again.waitLog((log) => log.event === "listening");
  assert.equal(again.logs.some((log) => ["intention_migrated", "settings_migrated"].includes(log.event)), false);
  await again.stop();
});
