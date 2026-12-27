import assert from "node:assert/strict";
import { test } from "node:test";
import { chromium } from "playwright-core";
import { command } from "./realtime-client.ts";
import { fixture } from "./server-fixture.ts";

test("生成記録からフォームで条件を変え、差分と試行結果を比較して再利用できる", { timeout: 15000 }, async (t) => {
  const f = await fixture(t);
  const server = f.start("agent");
  await server.waitLog(l => l.event === "listening");
  await command(f.base, { type: "input", text: "おはよう" });
  const { trace } = await server.waitLog(l => l.event === "generation_ended");
  const browser = await chromium.launch();
  t.after(() => browser.close());
  const page = await browser.newPage();
  page.setDefaultTimeout(3000);
  const errors: string[] = [];
  page.on("pageerror", error => errors.push(error.message));
  const sent: Record<string, any>[] = [];
  page.on("request", request => {
    if (request.method() === "POST") sent.push(request.postDataJSON());
  });

  await page.goto(f.base);
  const row = page.locator(`#event-${trace.id}`);
  await row.locator("summary").click();
  const target = `/playground#${trace.id}`;
  assert.equal(await row.getByRole("link", { name: /返答を試す/ }).getAttribute("href"), target);
  await page.goto(f.base + "/gui");
  await page.locator("#show-internal").check();
  await page.locator(".internal.completed").filter({ hasText: "生成" }).locator("summary").click();
  await page.getByRole("link", { name: "返答を試す" }).click();
  await page.waitForURL(f.base + target);

  const original = JSON.parse(trace.request.input);
  const button = (name: string | RegExp) => page.getByRole("button", { name, exact: typeof name === "string" });
  const field = (path: string) => page.getByLabel(path, { exact: true });
  const open = async (path: string) => {
    const details = page.locator(`details[data-path="${path}"]`);
    if (!await details.evaluate(node => (node as HTMLDetailsElement).open)) await details.locator("summary").first().click();
  };
  assert.equal(await page.locator("#instructions").textContent(), trace.request.instructions);
  assert.equal(await page.locator("#input").textContent(), JSON.stringify(original, null, 2));
  assert.equal(await page.locator("#model").inputValue(), trace.request.model);
  await open("beliefs[0]");
  assert.equal(await field("beliefs[0].ref").inputValue(), original.beliefs[0].ref);
  assert.equal(await field("beliefs[0].text").inputValue(), original.beliefs[0].text);
  assert.equal(sent.length, 0);
  const belief = '朝は "紅茶"\n夜はミルク';
  await button("beliefs に追加").click();
  await page.locator("#apply").click();
  const index = original.beliefs.length;
  await open(`beliefs[${index}]`);
  for (const [key, value] of [["ref", "b-new"], ["text", belief]] as const) {
    await button(`beliefs[${index}] に追加`).click();
    await page.locator("#key").fill(key);
    await page.locator("#apply").click();
    await field(`beliefs[${index}].${key}`).fill(value);
  }
  await button(`beliefs[${index}] を上へ`).click();
  await button(`beliefs[${index}] を削除`).click();
  await button(/^願望/).click();
  await field("desires[0].level").fill("0.75");
  await button("＋ 項目を追加").click();
  await page.locator("#key").fill("test_flag");
  await page.locator("#kind").selectOption("boolean");
  await page.locator("#apply").click();
  await field("test_flag").check();
  await button("指示文").click();
  await field("instructions").fill("朝の挨拶");
  await button(/^メッセージ/).click();
  await field("messages[0].text").fill("GENERATE_REPLY");
  const models = await (await fetch(f.base + "/playground/models")).json() as string[];
  assert.deepEqual(models, ["gpt-6.3-astra", "gpt-6.2-sol", "gpt-6.1-terra", "gpt-6-luna"]);
  const alternative = models.find(name => name !== trace.request.model);
  assert.ok(alternative);
  assert.deepEqual(await page.locator("#model option").allTextContents(), models);
  await page.locator("#model").selectOption(alternative);
  await page.locator("#effort").selectOption("high");
  assert.equal(await page.locator("#instructions").textContent(), "朝の挨拶");
  const preview = await page.locator("#input").textContent();
  const size = await page.locator("#size").textContent();
  await page.locator("#changes").click();
  assert.ok((await page.locator("#diff").innerText()).includes(belief));
  await page.locator("#run").click();
  const results = page.locator("#trials article");
  assert.equal(await results.first().locator(".answer").innerText(), "こんにちは");
  const expected = structuredClone(original);
  expected.beliefs[index - 1] = { ref: "b-new", text: belief };
  expected.desires[0].level = 0.75;
  expected.test_flag = true;
  expected.messages[0].text = "GENERATE_REPLY";
  assert.equal(preview, JSON.stringify(expected, null, 2));
  assert.equal(size, `${("朝の挨拶".length + JSON.stringify(expected).length).toLocaleString()} 文字`);
  assert.ok((await results.first().innerText()).includes(`${alternative} · 推論 high`));
  assert.deepEqual(sent, [{ model: alternative, reasoningEffort: "high", instructions: "朝の挨拶", input: expected }]);
  await button("元の条件に戻す").click();
  assert.equal(await page.locator("#model").inputValue(), trace.request.model);
  assert.equal(await page.locator("#effort").inputValue(), trace.request.reasoning?.effort ?? "");
  assert.equal(await field("messages[0].text").inputValue(), "おはよう");
  await page.locator("#run").click();
  await results.nth(1).waitFor();
  assert.equal(await results.first().locator(".answer").innerText(), "入力を待つ");
  await results.nth(1).getByRole("button", { name: "この条件で編集" }).click();
  assert.equal(await field("messages[0].text").inputValue(), "GENERATE_REPLY");
  assert.equal(await page.locator("#model").inputValue(), alternative);
  assert.equal(await page.locator("#effort").inputValue(), "high");
  await page.setViewportSize({ width: 390, height: 844 });
  assert.equal(await page.evaluate("document.body.scrollWidth <= innerWidth"), true);
  await page.route(`**/internal-events/${trace.id}`, route => route.fulfill({
    json: { ...trace, request: { ...trace.request, model: "gpt-6-sol" } },
  }));
  await page.reload();
  await page.locator("#model:enabled").waitFor();
  assert.equal(await page.locator("#model").inputValue(), "");
  assert.deepEqual(await page.locator("#model option:enabled").allTextContents(), models);
  await page.locator("#run").click();
  assert.equal(sent.length, 2);
  assert.deepEqual(errors, []);
});

test("再起動後も同じ本文の過去の返答を区別し、選んだ生成だけを試せる", { timeout: 15000 }, async (t) => {
  const f = await fixture(t);
  const server = f.start("agent");
  await server.waitLog(l => l.event === "listening");
  const replies = [];
  for (const text of ["GENERATE_REPLY 朝", "GENERATE_REPLY 夜"]) {
    await command(f.base, { type: "input", text });
    const { trace } = await server.waitLog(l => l.event === "generation_ended" &&
      l.trace.result?.name === "emit_message" && JSON.parse(l.trace.request.input).messages[0].text === text);
    await server.waitLog(l => l.event === "tool_end" && l.trace.id === trace.executionId);
    replies.push(trace);
  }
  await server.stop();
  const restarted = f.start("agent");
  await restarted.waitLog(l => l.event === "listening");

  const browser = await chromium.launch();
  t.after(() => browser.close());
  const page = await browser.newPage({ viewport: { width: 390, height: 844 } });
  page.setDefaultTimeout(3000);
  const [morning, evening] = replies;
  await page.goto(f.base + "/gui");
  const chatLinks = page.getByRole("link", { name: "返答を試す" });
  await chatLinks.nth(1).click();
  const message = page.getByLabel("messages[0].text", { exact: true });
  await page.getByRole("button", { name: /^メッセージ/ }).click();
  assert.equal(await message.inputValue(), "GENERATE_REPLY 夜");
  assert.equal(await page.locator("#choose").getAttribute("href"), "/playground");

  await page.goto(f.base + "/playground");
  const list = page.locator("#past-list a");
  assert.equal(await list.first().getAttribute("href"), `#reply/${evening.executionId}`);
  await list.nth(1).click();
  await page.getByRole("button", { name: /^メッセージ/ }).click();
  assert.equal(await message.inputValue(), "GENERATE_REPLY 朝");
  assert.equal(await page.locator("#original .answer").innerText(), "こんにちは");
  assert.ok(!restarted.logs.some(l => l.event === "preview_start"));
  await message.fill("またね");
  await page.locator("#run").click();
  assert.equal(await page.locator("#trials .answer").innerText(), "入力を待つ");
  assert.deepEqual(restarted.logs.filter(l => l.event === "preview_start").map(l => l.id), [morning.id]);

  await page.route(`**/internal-events/${morning.id}`, route => route.fulfill({ status: 404, json: { error: "event not found" } }));
  await page.reload();
  await page.getByRole("alert").waitFor();
  assert.match(await page.getByRole("alert").innerText(), /記録が見つからない/);
  assert.ok(await page.locator("#run").isDisabled());
});
