import { readFileSync } from "node:fs";
import { randomUUID } from "node:crypto";
import { createServer, type IncomingMessage, type ServerResponse } from "node:http";
import { WebSocket, WebSocketServer } from "ws";
import { join, resolve } from "node:path";
import { parseArgs } from "node:util";
import { browsePage } from "./browser.ts";
import { Agent, type AgentEvent, type Utterance } from "./agent.ts";
import { Clock } from "./clock.ts";
import { loadConfig, migrateSettings, saveSettings } from "./config.ts";
import { checkCommand, checkPreview, type Command } from "./contract.ts";
import { loadPersona, loadSeedState } from "./data.ts";
import { migrateConversationDesireConditions } from "./desire-migrations.ts";
import { FileLogger } from "./logger.ts";
import { McpConnections, parseMcpServers, type McpServerSetting } from "./mcp.ts";
import { McpEvents } from "./mcp-events.ts";
import { ImageRejectedError, IMAGE_LIMITS, MediaStore } from "./media-store.ts";
import { OpenAIModels, PreviewUnavailable } from "./openai-models.ts";
import { FcmSender, pushConfigFromEnv, PushTokens } from "./push.ts";
import { MemoryStore, StateStore } from "./state-store.ts";
import { TraceStore } from "./trace-store.ts";

const root = join(import.meta.dirname, "..");
const { configPath, config, dataDirectory, seedDirectory, checkSeed, logger } = (() => {
  try {
    const { values } = parseArgs({ options: {
      config: { type: "string", default: join(root, "config.json") },
      "seed-dir": { type: "string" }, "data-dir": { type: "string" }, "check-seed": { type: "boolean" },
    } });
    const configPath = resolve(values.config);
    // 事前確認では設定ファイルを書き換えない。
    const { settings, added: addedSettings } = migrateSettings(configPath, !values["check-seed"]);
    const config = loadConfig(configPath, settings);
    const seed = values["seed-dir"];
    const data = values["data-dir"];
    if (seed !== undefined && !seed.trim()) throw new Error("--seed-dir requires a path");
    if (data !== undefined && !data.trim()) throw new Error("--data-dir requires a path");
    const seedDirectory = seed === undefined ? config.seedDir : resolve(seed);
    // An explicit seed runs in isolation unless its own state directory is supplied.
    const dataDirectory = data !== undefined ? resolve(data) : seed === undefined ? config.dataDir : null;
    if (dataDirectory === seedDirectory) throw new Error("seedDir and dataDir must be different directories");
    const logger = new FileLogger(dataDirectory === null ? undefined : join(dataDirectory, "logs"), config.logRetentionDays);
    if (addedSettings.length) {
      logger.log("settings_migrated", { path: configPath, added: Object.fromEntries(addedSettings.map((key) => [key, config[key as keyof typeof config]])), written: !values["check-seed"] });
    }
    return { configPath, config, dataDirectory, seedDirectory, checkSeed: values["check-seed"], logger };
  } catch (error) {
    console.error(JSON.stringify({ at: new Date().toISOString(), event: "startup_failed", message: error instanceof Error ? error.message : String(error) }));
    process.exit(1);
  }
})();
const { persona, data, store, loaded, push } = (() => {
  try {
    const persona = loadPersona(seedDirectory);
    const seedPath = join(seedDirectory, "state.json");
    const store = dataDirectory === null ? undefined : new StateStore(dataDirectory, logger);
    // 事前確認では保存状態を移行しても書き戻さない。
    const loaded = store?.load({ write: !checkSeed });
    const data = loaded?.state ?? loadSeedState(seedPath, config.defaultDesireDynamics, logger);
    migrateConversationDesireConditions(data.desires, persona.counterpart, loaded ? "saved_state" : "seed", logger);
    const push = pushConfigFromEnv(process.env);
    if (checkSeed) {
      logger.log("startup_check_passed", { source: loaded ? "saved_state" : "seed", push: push !== null });
      process.exit(0);
    }
    return { persona, data, store, loaded, push };
  } catch (error) {
    logger.log("startup_failed", { message: error instanceof Error ? error.message : String(error) });
    process.exit(1);
  }
})();
// アプリケーション内の時間が実時間を読むのは、ここで渡す Date.now だけ
// 永続化する運用では実時間だけを使う。指定なしは従来のデバッグ時計を保つ。
const clock = new Clock(Date.now, dataDirectory === null);

const apiKey = process.env.OPENAI_API_KEY;
if (!apiKey) {
  logger.log("startup_failed", { message: "OPENAI_API_KEY is not set" });
  process.exit(1);
}

type ServerEvent = AgentEvent | { type: "mode"; mode: typeof config.mode } | { type: "internal_session"; id: string };
const internalSession = randomUUID();

const MAX_PAYLOAD = Math.ceil(IMAGE_LIMITS.maxImages * IMAGE_LIMITS.maxBytes * 4 / 3) + 1024 * 1024;
const sockets = new WebSocketServer({
  noServer: true,
  // 画像は base64 で 4/3 倍になる。上限いっぱいの画像と本文が収まる大きさ。
  maxPayload: MAX_PAYLOAD,
});
/** 接続ごとの、画面が見えているかの申告。申告の無い接続は見えていないものとして扱う */
const visible = new Map<WebSocket, boolean>();
let heartbeat: AbortController | undefined;
function syncHeartbeat(arousal: "low" | "high"): void {
  if (arousal === "low") {
    heartbeat?.abort();
    heartbeat = undefined;
  } else if (!heartbeat) {
    heartbeat = new AbortController();
    void runTimer(heartbeat.signal, config.heartbeatIntervalSeconds, () => agent.heartbeat());
  }
}
function broadcast(event: ServerEvent): void {
  if (event.type === "snapshot") syncHeartbeat(event.snapshot.arousal);
  if (!sockets.clients.size) return;
  const data = JSON.stringify(event);
  for (const socket of sockets.clients) {
    if (socket.readyState === WebSocket.OPEN) socket.send(data);
  }
}

const media = new MediaStore(dataDirectory === null ? null : join(dataDirectory, "media"), logger);
const traceStore = dataDirectory === null ? undefined : new TraceStore(join(dataDirectory, "traces"), config.traceRetentionDays, logger);
const journal = store ?? new MemoryStore();
const pushTokens = new PushTokens(dataDirectory, logger);
const fcm = push ? new FcmSender(push, logger) : null;
logger.log(fcm ? "push_enabled" : "push_disabled", fcm ? { projectId: push!.projectId, devices: pushTokens.list().length } : { reason: "FCM_PROJECT_ID and GCP_SERVICE_ACCOUNT_KEY are not set" });

/** 見ている画面が無いときに届いた発話を、登録された端末へ知らせる */
function notify(utterance: Utterance): void {
  if (!fcm) return;
  const viewers = [...visible.values()].filter(Boolean).length;
  const tokens = pushTokens.list();
  if (viewers || !tokens.length) {
    logger.log("push_skipped", { executionId: utterance.executionId, reason: viewers ? "client_visible" : "no_devices" });
    return;
  }
  for (const token of tokens) {
    fcm.send(token, persona.subject, utterance.text, "tsuki-message").then((result) => {
      if (result === "unregistered") pushTokens.remove(token, "unregistered");
      logger.log("push_sent", { executionId: utterance.executionId, result });
    }, (error: unknown) => {
      logger.log("push_failed", { executionId: utterance.executionId, message: error instanceof Error ? error.message : String(error) });
    });
  }
}

const mcp = new McpConnections(config.mcpServers, logger);
let agent: Agent;
let models: OpenAIModels;
let mcpEvents: McpEvents;
try {
  mcpEvents = new McpEvents({
    path: dataDirectory === null ? null : join(dataDirectory, "mcp-events.json"), logger,
    read: (uri, signal) => mcp.readForEvent(uri, signal),
    onChange: (change) => agent.resourceChanged(change),
  });
  models = new OpenAIModels({
    apiKey,
    decisionModel: config.decisionModel,
    response: config.responseModel,
    logger,
    persona,
    loadImage: (id) => {
      const image = media.get(id);
      if (!image) throw new Error(`image not found: ${id}`);
      return image;
    },
    offer: () => mcp.offer(),
  });
  agent = new Agent({
    clock,
    browse: browsePage,
    readMcp: (call, signal) => mcp.call(call, signal),
    models,
    logger,
    initialBeliefs: [...config.initialBeliefs, ...data.beliefs],
    initialDesires: data.desires,
    restoredState: loaded?.state,
    archivedBeliefs: loaded?.archive,
    store: journal,
    outputCharsPerSecond: config.outputCharsPerSecond,
    workingMemoryChars: config.workingMemoryChars,
    recallLimits: config.recall,
    traceLimit: config.traceLimit,
    emit: broadcast,
    recordTrace: traceStore ? (trace) => traceStore.write(trace) : undefined,
    onUtterance: notify,
  });
} catch (error) {
  logger.log("startup_failed", { message: error instanceof Error ? error.message : String(error) });
  process.exit(1);
}
store?.bind(() => agent.state(), (error) => {
  logger.log("persistence_failed", { message: error.message, cause: error.cause instanceof Error ? error.cause.message : String(error.cause) });
  process.exit(1);
});

if (traceStore) {
  const prune = () => traceStore.prune(Date.now()).catch((error: unknown) => {
    logger.log("trace_prune_failed", { message: error instanceof Error ? error.message : String(error) });
  });
  void prune();
  setInterval(prune, 24 * 60 * 60 * 1000).unref();
}

let ticker: AbortController | undefined;
function applyMode(mode: typeof config.mode): void {
  config.mode = mode;
  if (mode === "active" && !ticker) {
    ticker = new AbortController();
    void runTimer(ticker.signal, config.tickIntervalSeconds, () => agent.tick());
    logger.log("tick_started", { intervalSeconds: config.tickIntervalSeconds });
  } else if (mode === "passive" && ticker) {
    ticker.abort();
    ticker = undefined;
    logger.log("tick_stopped", {});
  }
  watchResources();
}

let watching: AbortController | undefined;
/** イベントに選んだリソースを、それぞれの間隔で確かめる。自発行動を止めている間は確かめない */
function watchResources(): void {
  watching?.abort();
  watching = undefined;
  const resources = config.mcpServers.flatMap((server) => server.resources);
  mcpEvents.retain(resources.filter((r) => r.eventIntervalSeconds !== null).map((r) => r.uri));
  if (config.mode !== "active") return;
  watching = new AbortController();
  const { signal } = watching;
  for (const { uri, eventIntervalSeconds } of resources) {
    if (eventIntervalSeconds === null) continue;
    const check = () => void mcpEvents.check(uri, signal);
    check();
    void runTimer(signal, eventIntervalSeconds, check);
  }
}
async function runTimer(signal: AbortSignal, intervalSeconds: number, fire: () => void): Promise<void> {
  while (!signal.aborted) {
    try {
      await clock.sleep(intervalSeconds * 1000, signal);
    } catch (error) {
      if (!signal.aborted) throw error;
      return;
    }
    if (!signal.aborted) fire();
  }
}
// Commands run synchronously so their effects and acknowledgement stay in order on a connection.
function runCommand(command: Command, client: WebSocket): string | undefined {
  switch (command.type) {
    case "input": {
      const text = command.text?.trim() ?? "";
      const images = command.images ?? [];
      if (!text && !images.length) return "text or images are required";
      let ids: string[];
      try {
        ids = images.map((image) => media.put(image.mimeType, image.data));
      } catch (error) {
        if (error instanceof ImageRejectedError) return error.message;
        throw error;
      }
      agent.userMessage(text, ids);
      return;
    }
    case "set_mode": {
      const mode = command.mode;
      if (mode === config.mode) return;
      try {
        saveSettings(configPath, { mode });
      } catch (error) {
        logger.log("mode_save_failed", { mode, message: String(error) });
        return "could not save mode";
      }
      applyMode(mode);
      logger.log("mode_changed", { mode });
      broadcast({ type: "mode", mode });
      return;
    }
    case "advance_clock": {
      if (!clock.canAdvance) return "clock advance requires dataDir: null";
      if (!Number.isFinite(new Date(clock.now() + command.seconds * 1000).getTime())) return "seconds is out of range";
      clock.advance(command.seconds * 1000);
      return;
    }
    case "presence": {
      visible.set(client, command.visible);
      logger.log("presence_changed", { visible: command.visible, visibleClients: [...visible.values()].filter(Boolean).length });
      return;
    }
    case "register_push": {
      if (!fcm) return "push notifications are not configured";
      pushTokens.add(command.token, new Date().toISOString());
      return;
    }
  }
}

const guiAssets = new Map<string, [string, string]>([
  ["/gui", ["index.html", "text/html; charset=utf-8"]],
  ["/playground", ["playground.html", "text/html; charset=utf-8"]],
  ["/gui/playground.js", ["playground.js", "text/javascript; charset=utf-8"]],
  ["/gui/playground.css", ["playground.css", "text/css; charset=utf-8"]],
  ["/gui/realtime.js", ["realtime.js", "text/javascript; charset=utf-8"]],
  ["/gui/chat.css", ["chat.css", "text/css; charset=utf-8"]],
  ["/gui/chat.js", ["chat.js", "text/javascript; charset=utf-8"]],
  ["/gui/mcp.js", ["mcp.js", "text/javascript; charset=utf-8"]],
  ["/gui/client-log.js", ["client-log.js", "text/javascript; charset=utf-8"]],
  ["/gui/tsuki_default.png", ["tsuki_default.png", "image/png"]],
  ["/gui/tsuki_blink.png", ["tsuki_blink.png", "image/png"]],
]);
const CSP = "default-src 'self'; img-src 'self' blob:; object-src 'none'; base-uri 'none'; frame-ancestors 'none'";

function json(res: ServerResponse, status: number, body: unknown): void {
  res.writeHead(status, { "content-type": "application/json; charset=utf-8", "cache-control": "no-store" });
  res.end(JSON.stringify(body));
}

function allowedOrigin(req: IncomingMessage): boolean {
  const { origin, host } = req.headers;
  const scheme = req.headers["x-forwarded-proto"] === "https" ? "https" : "http";
  return origin === undefined || origin === `${scheme}://${host}`;
}

async function readTrace(id: string) {
  return agent.internalTrace(id) ?? await traceStore?.read(id);
}

const previewModels = ["gpt-6.3-astra", "gpt-6.2-sol", "gpt-6.1-terra", "gpt-6-luna"];

async function playgroundModels(res: ServerResponse, signal: AbortSignal): Promise<string[] | null> {
  try {
    const available = await models.availableModels(signal);
    const names = previewModels.filter(name => available.includes(name));
    logger.log("playground_models_loaded", { count: names.length });
    return names;
  } catch (error) {
    logger.log("playground_models_failed", { message: error instanceof Error ? error.message : String(error) });
    if (!res.destroyed) json(res, 502, { error: "モデル一覧を取得できなかったよ。サーバーログを確認してね" });
    return null;
  }
}

/** 同じ画面から送られた JSON の本文だけを受け取る */
async function readJson(req: IncomingMessage): Promise<{ body: unknown } | { status: number; error: string }> {
  if (!allowedOrigin(req)) return { status: 403, error: "origin rejected" };
  if (req.headers["content-type"]?.split(";")[0].trim().toLowerCase() !== "application/json") {
    return { status: 415, error: "application/json required" };
  }
  const chunks: Buffer[] = [];
  let size = 0;
  for await (const chunk of req) {
    size += chunk.length;
    if (size > MAX_PAYLOAD) return { status: 413, error: "request too large" };
    chunks.push(chunk);
  }
  try {
    return { body: JSON.parse(Buffer.concat(chunks).toString("utf8")) };
  } catch (error) {
    return { status: 400, error: error instanceof Error ? error.message : String(error) };
  }
}

async function setMcpServers(req: IncomingMessage, res: ServerResponse): Promise<void> {
  const reject = (status: number, error: string) => {
    logger.log("mcp_settings_rejected", { status, error });
    json(res, status, { error });
  };
  const received = await readJson(req);
  if ("error" in received) return reject(received.status, received.error);
  let servers: McpServerSetting[];
  try {
    servers = parseMcpServers(received.body);
  } catch (error) {
    return reject(400, error instanceof Error ? error.message : String(error));
  }
  try {
    saveSettings(configPath, { mcpServers: servers });
  } catch (error) {
    return reject(500, `設定を保存できなかった: ${error instanceof Error ? error.message : String(error)}`);
  }
  config.mcpServers = servers;
  mcp.configure(servers);
  watchResources();
  logger.log("mcp_settings_changed", { servers });
  json(res, 200, await mcp.inspect());
}

async function preview(req: IncomingMessage, res: ServerResponse, id: string): Promise<void> {
  const reject = (status: number, error: string) => {
    logger.log("preview_rejected", { id, status, error });
    json(res, status, { error });
  };
  const received = await readJson(req);
  if ("error" in received) return reject(received.status, received.error);
  const checked = checkPreview(received.body);
  if (!checked.ok) return reject(400, checked.error);
  const trace = await readTrace(id);
  if (!trace) return reject(404, "生成記録が見つからない");
  if (trace.kind !== "generation" || trace.status !== "completed") return reject(409, "完了した生成記録が必要");
  const controller = new AbortController();
  res.once("close", () => controller.abort());
  if (!previewModels.includes(checked.edit.model)) return reject(400, "候補にないモデルは選べないよ");
  const available = await playgroundModels(res, controller.signal);
  if (!available) return;
  if (!available.includes(checked.edit.model)) return reject(400, "現在利用できないモデルだよ");
  if (res.destroyed) return;
  logger.log("preview_start", { id, model: checked.edit.model, reasoningEffort: checked.edit.reasoningEffort });
  try {
    const result = await models.preview(trace, checked.edit, controller.signal);
    logger.log("preview_completed", { id, tool: result.name });
    json(res, 200, result);
  } catch (error) {
    if (error instanceof PreviewUnavailable) return reject(409, error.message);
    logger.log("preview_failed", { id, message: error instanceof Error ? error.message : String(error) });
    if (!res.destroyed) json(res, 502, { error: "試行に失敗したよ。サーバーログで原因を確認してね" });
  }
}

async function handle(req: IncomingMessage, res: ServerResponse): Promise<void> {
  const url = new URL(req.url ?? "/", "http://localhost");
  const previewPath = url.pathname.match(/^\/internal-events\/([0-9a-f-]{36})\/preview$/);
  if (req.method === "POST" && previewPath && !url.search) return preview(req, res, previewPath[1]);
  if (req.method === "PUT" && req.url === "/mcp/servers") return setMcpServers(req, res);
  if (req.method !== "GET") {
    res.writeHead(404).end();
    return;
  }
  if (url.pathname === "/health" && !url.search) {
    res.writeHead(204).end();
    return;
  }
  if (req.url === "/mcp/servers") {
    json(res, 200, await mcp.inspect());
    return;
  }
  if (req.url === "/playground/models") {
    const controller = new AbortController();
    res.once("close", () => controller.abort());
    const available = await playgroundModels(res, controller.signal);
    if (available && !res.destroyed) json(res, 200, available);
    return;
  }
  if (req.url === "/") {
    res.writeHead(200, { "content-type": "text/html; charset=utf-8" });
    res.end(readFileSync(join(root, "public", "index.html")));
    return;
  }
  const asset = guiAssets.get(req.url ?? "");
  if (asset) {
    res.writeHead(200, { "content-type": asset[1], "content-security-policy": CSP });
    res.end(readFileSync(join(root, "public", "gui", asset[0])));
    return;
  }
  if (url.pathname === "/history") {
    const before = url.searchParams.get("before");
    const limit = Number(url.searchParams.get("limit") ?? "50");
    if ((before !== null && !Number.isFinite(Date.parse(before))) || !Number.isSafeInteger(limit) || limit < 1 || limit > 200) {
      json(res, 400, { error: "before must be an ISO time and limit an integer from 1 to 200" });
      return;
    }
    const view = url.searchParams.get("view");
    const rawSkipAt = url.searchParams.get("skipAt");
    const skipAt = rawSkipAt === null ? undefined : Number.parseInt(rawSkipAt, 10);
    if ((view !== null && view !== "messages") || (skipAt !== undefined && (before === null || !Number.isSafeInteger(skipAt) || String(skipAt) !== rawSkipAt || skipAt < 0))) {
      json(res, 400, { error: "view must be messages and skipAt requires before and a nonnegative integer" });
      return;
    }
    json(res, 200, { entries: await journal.readHistory(before, limit, { messagesOnly: view === "messages", skipAt }) });
    return;
  }
  const mediaPath = url.pathname.match(/^\/media\/([0-9a-f]{64})$/);
  if (mediaPath && !url.search) {
    const image = media.get(mediaPath[1]);
    if (!image) {
      json(res, 404, { error: "image not found" });
      return;
    }
    res.writeHead(200, {
      "content-type": image.mimeType, "cache-control": "private, max-age=31536000, immutable",
      "x-content-type-options": "nosniff", "content-security-policy": "default-src 'none'",
    });
    res.end(image.data);
    return;
  }
  const internalPath = url.pathname.match(/^\/internal-events\/([0-9a-f-]{36})$/);
  if (internalPath && !url.search) {
    const trace = await readTrace(internalPath[1]);
    json(res, trace ? 200 : 404, trace ?? { error: "event not found" });
    return;
  }
  res.writeHead(404).end();
}

const server = createServer((req, res) => {
  handle(req, res).catch((error: unknown) => {
    logger.log("http_error", { path: req.url, message: error instanceof Error ? error.message : String(error) });
    if (!res.headersSent) json(res, 500, { error: "internal error" });
    else res.destroy();
  });
});

server.on("upgrade", (req, socket, head) => {
  if (req.url !== "/ws") {
    socket.end("HTTP/1.1 404 Not Found\r\nConnection: close\r\n\r\n");
    return;
  }
  if (!allowedOrigin(req)) {
    logger.log("websocket_origin_rejected", {});
    socket.end("HTTP/1.1 403 Forbidden\r\nConnection: close\r\n\r\n");
    return;
  }
  sockets.handleUpgrade(req, socket, head, (client) => sockets.emit("connection", client));
});

sockets.on("connection", (client) => {
  visible.set(client, false);
  client.on("error", error => logger.log("websocket_error", { message: error.message }));
  client.on("close", (code) => {
    visible.delete(client);
    logger.log("client_disconnected", { clients: sockets.clients.size, code });
  });
  logger.log("client_connected", { clients: sockets.clients.size });

  const send = (event: ServerEvent) => client.send(JSON.stringify(event));
  send({ type: "internal_session", id: internalSession });
  send({ type: "snapshot", snapshot: agent.snapshot() });
  for (const record of agent.internalHistory()) send({ type: "internal", record });
  send({ type: "mode", mode: config.mode });

  client.on("message", (data, binary) => {
    if (client.readyState !== WebSocket.OPEN) return;
    if (binary) {
      client.close(1003, "unsupported binary message");
      return;
    }
    let raw: unknown;
    try {
      raw = JSON.parse(data.toString());
    } catch {
      client.close(1007, "invalid JSON");
      return;
    }
    const id = (raw as { id?: unknown } | null)?.id;
    if (typeof id !== "number" || !Number.isSafeInteger(id) || id < 1) {
      client.close(1008, "positive integer id required");
      return;
    }
    const checked = checkCommand(raw);
    const error = checked.ok ? runCommand(checked.command, client) : checked.error;
    if (error) logger.log("command_rejected", { id, type: (raw as { type?: unknown }).type, message: error });
    client.send(JSON.stringify({ type: "result", id, ok: !error, ...(error ? { error } : {}) }));
  });
});

let stopping = false;
for (const signal of ["SIGTERM", "SIGINT"] as const) {
  process.once(signal, () => {
    if (stopping) return;
    stopping = true;
    heartbeat?.abort();
    ticker?.abort();
    watching?.abort();
    logger.log("shutdown", { signal });
    store?.requestSave("now");
    Promise.all([journal.flush(), traceStore?.flush()]).then(() => process.exit(0), (error: unknown) => {
      logger.log("shutdown_flush_failed", { message: error instanceof Error ? error.message : String(error) });
      process.exit(1);
    });
  });
}

server.on("error", (error) => {
  logger.log("server_error", { message: error.message });
  process.exit(1);
});

server.listen(config.port, config.host, () => {
  syncHeartbeat(agent.arousal);
  applyMode(config.mode);
  void mcp.connectMissing();
  // 起動順や再起動で届かなかったサーバーへ、届くまでつなぎ直す。
  setInterval(() => void mcp.connectMissing(), 60 * 1000).unref();
  logger.log("listening", {
    mode: config.mode,
    url: `http://${config.host}:${config.port}/`,
    logFile: logger.path,
    stateFile: store?.path ?? null,
    decisionModel: config.decisionModel,
    responseModel: config.responseModel,
    workingMemoryChars: config.workingMemoryChars, heartbeatIntervalSeconds: config.heartbeatIntervalSeconds,
  });
});
