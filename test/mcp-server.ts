import { once } from "node:events";
import { createServer } from "node:http";
import type { TestContext } from "node:test";

/** 手元で動かす最小の MCP サーバー（Streamable HTTP）。届いた要求を記録する */
export async function mcpServer(t: TestContext, port = 0) {
  const texts = new Map([["test://alert", "# 在庫不足\n状態: 正常"], ["test://secret", "見せない内容"]]);
  const calls: { method: string; params: any }[] = [];
  const uri = { type: "object", properties: { uri: { type: "string" }, from: { type: "string" } }, required: ["uri"] };
  const tools = [
    { name: "read_range", description: "期間を指定して読む", inputSchema: uri, annotations: { readOnlyHint: true } },
    { name: "delete_item", description: "消す", inputSchema: uri },
    { name: "query", description: "何でも読む", inputSchema: { type: "object", properties: { sql: { type: "string" } } }, annotations: { readOnlyHint: true } },
  ];
  const handlers: Record<string, (params: any) => unknown> = {
    initialize: (params) => ({ protocolVersion: params.protocolVersion, capabilities: { resources: {}, tools: {} }, serverInfo: { name: "test", version: "1" } }),
    "resources/list": () => ({ resources: [...texts.keys()].map((uri) => ({ uri, name: uri.slice("test://".length) })) }),
    "tools/list": () => ({ tools }),
    "resources/read": ({ uri }) => ({ contents: [{ uri, mimeType: "text/plain", text: texts.get(uri) }] }),
    "tools/call": (params) => ({ content: [{ type: "text", text: `${params.arguments.from} からの ${params.arguments.uri}` }] }),
  };
  const server = createServer(async (req, res) => {
    if (req.method !== "POST") { res.writeHead(405).end(); return; }
    const chunks: Buffer[] = [];
    for await (const chunk of req) chunks.push(chunk);
    const message = JSON.parse(Buffer.concat(chunks).toString());
    if (message.id === undefined) { res.writeHead(202).end(); return; }
    calls.push({ method: message.method, params: message.params });
    const handler = handlers[message.method];
    res.writeHead(200, { "content-type": "application/json" });
    res.end(JSON.stringify({ jsonrpc: "2.0", id: message.id, ...(handler ? { result: handler(message.params) } : { error: { code: -32601, message: "unknown method" } }) }));
  });
  server.listen(port, "127.0.0.1");
  await once(server, "listening");
  const close = () => new Promise<void>((resolve) => { server.close(() => resolve()); server.closeAllConnections(); });
  t.after(close);
  const address = server.address();
  if (!address || typeof address === "string") throw new Error("no address");
  return { url: `http://127.0.0.1:${address.port}/mcp`, port: address.port, texts, calls, close, reads: () => calls.filter((c) => c.method === "resources/read" || c.method === "tools/call") };
}
