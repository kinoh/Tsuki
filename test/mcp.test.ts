import assert from "node:assert/strict";
import { readFile } from "node:fs/promises";
import { join } from "node:path";
import { test } from "node:test";
import { contractViolation } from "../src/contract.ts";
import { changedSections } from "../src/mcp-events.ts";
import { parseMcpServers } from "../src/mcp.ts";
import { mcpServer } from "./mcp-server.ts";
import { command } from "./realtime-client.ts";
import { fixture } from "./server-fixture.ts";

const resource = (uri: string, fields = {}) => ({ uri, name: uri.slice("test://".length), visible: false, eventIntervalSeconds: null, ...fields });

function client(base: string) {
  const request = async (init?: RequestInit) => {
    const response = await fetch(`${base}/mcp/servers`, init);
    const body = await response.json();
    if (response.ok) assert.equal(contractViolation("http.schema.json#/$defs/McpServers", body), null);
    return { status: response.status, body };
  };
  return {
    get: () => request(),
    put: (servers: unknown, headers = {}) => request({ method: "PUT", headers: { "content-type": "application/json", ...headers }, body: JSON.stringify(servers) }),
  };
}

test("見せると選んだリソースだけを読める。選んでいないものは、ツールに URI を直接渡してもサーバーへ送らない", { timeout: 15000 }, async (t) => {
  const f = await fixture(t);
  const mcp = await mcpServer(t);
  const server = f.start();
  await server.waitLog((l) => l.event === "listening");
  const settings = client(f.base);
  assert.deepEqual((await settings.get()).body, []);
  const added = await settings.put([{ id: "test", url: mcp.url, resources: [] }]);
  assert.deepEqual(added.body, [{ id: "test", url: mcp.url, error: null, resources: [
    { ...resource("test://alert"), available: true }, { ...resource("test://secret"), available: true },
  ] }]);

  let seen = 0;
  const say = async (text: string) => {
    await command(f.base, { type: "input", text });
    const generation = await server.waitLog((l) => l.event === "generation_ended" && server.logs.indexOf(l) >= seen);
    const tool = await server.waitLog((l) => l.event === "tool_end" && server.logs.indexOf(l) >= seen);
    // 結果を受けた次の一手が決まるまで待ち、次の発言と混ざらないようにする。
    await server.waitLog((l) => l.event === "response_control" && server.logs.indexOf(l) > server.logs.indexOf(tool));
    seen = server.logs.length;
    return { request: generation.trace.request, tool: tool.trace };
  };
  const hidden = await say('MCP read_resource {"uri":"test://alert"}');
  assert.equal(hidden.tool.status, "failed");
  assert.ok(!hidden.request.tools.some((tool: any) => tool.name === "read_resource" || tool.name.includes("__")));

  await settings.put([{ id: "test", url: mcp.url, resources: [resource("test://alert", { visible: true })] }]);
  const read = await say('MCP read_resource {"uri":"test://alert"}');
  assert.deepEqual(read.tool.result, { uri: "test://alert", name: "alert", text: "# 在庫不足\n状態: 正常", truncated: false });
  assert.deepEqual(JSON.parse(read.request.input).resources, [{ uri: "test://alert", name: "alert" }]);
  // 読む先を確かめられないツールと、書き込みうるツールは渡さない。
  assert.deepEqual(read.request.tools.map((tool: any) => tool.name).filter((name: string) => name.includes("__")), ["test__read_range"]);
  const ranged = await say('MCP test__read_range {"uri":"test://alert","from":"now-7d"}');
  assert.equal(ranged.tool.result.text, "now-7d からの test://alert");

  const before = mcp.reads().length;
  for (const call of ['read_resource {"uri":"test://secret"}', 'test__read_range {"uri":"test://secret"}', 'test__delete_item {"uri":"test://alert"}']) {
    assert.equal((await say(`MCP ${call}`)).tool.status, "failed", call);
  }
  assert.equal(mcp.reads().length, before);
  assert.ok((await f.snapshot()).beliefs.some((b) => b.text === "「alert」（test://alert）の読んだ内容:\n# 在庫不足\n状態: 正常"));
});

test("イベントに選んだリソースは変わったときだけ届き、止まっていた間の変化も次の起動で届く", { timeout: 15000 }, async (t) => {
  const f = await fixture(t);
  const mcp = await mcpServer(t);
  const first = f.start("data");
  await first.waitLog((l) => l.event === "listening");
  await client(f.base).put([{ id: "test", url: mcp.url, resources: [resource("test://alert", { eventIntervalSeconds: 60 })] }]);
  await first.waitLog((l) => l.event === "mcp_event_checked" && l.result === "baseline");
  assert.ok(!first.logs.some((l) => l.event === "observation"));
  await first.stop();

  mcp.texts.set("test://alert", "# 在庫不足\n状態: 発火中");
  const second = f.start("data");
  const observed = await second.waitLog((l) => l.event === "observation" && l.observation.type === "resource_changed");
  assert.equal(observed.observation.reading.text, "# 在庫不足\n状態: 発火中");
  // 会話していなくても、判定が求めれば応答側を起こす。
  await second.waitLog((l) => l.event === "decision" && l.decision.action === "wake");
  await second.waitLog((l) => l.event === "response_control");
  await second.stop();

  const third = f.start("data");
  await third.waitLog((l) => l.event === "mcp_completed" && l.operation === "resources/read");
  assert.ok(!third.logs.some((l) => l.event === "observation"));
});

test("自発行動を止めている間はイベントを確かめない", { timeout: 15000 }, async (t) => {
  const f = await fixture(t);
  const mcp = await mcpServer(t);
  const server = f.start();
  await server.waitLog((l) => l.event === "listening");
  await command(f.base, { type: "set_mode", mode: "passive" });
  await client(f.base).put([{ id: "test", url: mcp.url, resources: [resource("test://alert", { eventIntervalSeconds: 60 })] }]);
  await command(f.base, { type: "advance_clock", seconds: 61 });
  assert.equal(mcp.reads().length, 0);
  await command(f.base, { type: "set_mode", mode: "active" });
  await server.waitLog((l) => l.event === "mcp_event_checked");
});

test("届かないサーバーがあっても会話と設定は使え、選んだリソースを残す。不正な設定は保存しない", { timeout: 15000 }, async (t) => {
  const f = await fixture(t);
  const mcp = await mcpServer(t);
  await mcp.close();
  const server = f.start();
  await server.waitLog((l) => l.event === "listening");
  const settings = client(f.base);
  const servers = [{ id: "test", url: mcp.url, resources: [resource("test://alert", { visible: true })] }];
  const { body } = await settings.put(servers);
  assert.ok(body[0].error);
  assert.deepEqual(body[0].resources, [{ ...servers[0].resources[0], available: true }]);
  await command(f.base, { type: "input", text: "GENERATE_REPLY" });
  await server.waitLog((l) => l.event === "tool_end" && l.trace.status === "completed");

  assert.equal((await settings.put([...servers, ...servers])).status, 400);
  assert.equal((await settings.put([], { origin: "https://example.com" })).status, 403);
  assert.deepEqual(JSON.parse(await readFile(join(f.directory, "config.json"), "utf8")).mcpServers, servers);
  for (const url of ["file:///etc/passwd", "https://user:secret@example.com/mcp"]) assert.throws(() => parseMcpServers([{ id: "a", url, resources: [] }]));
});

test("変わった節を見出しと列名ごと返し、消えただけの節では何も返さない", () => {
  const before = "# 集計\n期間: now-24h 〜 now\n\n## 入荷\n今日 100\n\n## 出荷\n時刻\t個数\n01:00\t1";
  assert.equal(changedSections(before, before), "");
  assert.equal(changedSections(before, before.replace("01:00\t1", "01:00\t1\n02:00\t1")), "## 出荷\n時刻\t個数\n01:00\t1\n02:00\t1");
  assert.equal(changedSections(before, before.slice(0, before.indexOf("\n\n## 出荷"))), "");
});
