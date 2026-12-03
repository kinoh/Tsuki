import { readFileSync } from "node:fs";
import { randomUUID } from "node:crypto";
import { createServer } from "node:http";
import { WebSocket, WebSocketServer } from "ws";
import { join, resolve } from "node:path";
import { parseArgs } from "node:util";
import { browsePage } from "./browser.ts";
import { Agent, type AgentEvent } from "./agent.ts";
import { Clock } from "./clock.ts";
import { loadConfig, saveMode } from "./config.ts";
import { loadPersona, loadSeedIntentions, loadSeedState } from "./data.ts";
import { migrateConversationDesireConditions } from "./desire-migrations.ts";
import { FileLogger } from "./logger.ts";
import { OpenAIModels } from "./openai-models.ts";
import { StateStore } from "./state-store.ts";

const root = join(import.meta.dirname, "..");
const { configPath, config, dataDirectory, seedDirectory, checkSeed, logger } = (() => {
  try {
    const { values } = parseArgs({ options: {
      config: { type: "string", default: join(root, "config.json") },
      "seed-dir": { type: "string" }, "data-dir": { type: "string" }, "check-seed": { type: "boolean" },
    } });
    const configPath = resolve(values.config);
    const config = loadConfig(configPath);
    const seed = values["seed-dir"];
    const data = values["data-dir"];
    if (seed !== undefined && !seed.trim()) throw new Error("--seed-dir requires a path");
    if (data !== undefined && !data.trim()) throw new Error("--data-dir requires a path");
    const seedDirectory = seed === undefined ? config.seedDir : resolve(seed);
    // An explicit seed runs in isolation unless its own state directory is supplied.
    const dataDirectory = data !== undefined ? resolve(data) : seed === undefined ? config.dataDir : null;
    if (dataDirectory === seedDirectory) throw new Error("seedDir and dataDir must be different directories");
    return { configPath, config, dataDirectory, seedDirectory, checkSeed: values["check-seed"], logger: new FileLogger(dataDirectory === null ? undefined : join(dataDirectory, "logs")) };
  } catch (error) {
    console.error(JSON.stringify({ at: new Date().toISOString(), event: "startup_failed", message: error instanceof Error ? error.message : String(error) }));
    process.exit(1);
  }
})();
const { persona, data, store, restoredState } = (() => {
  try {
    const persona = loadPersona(seedDirectory);
    const seedPath = join(seedDirectory, "state.json");
    const store = dataDirectory === null ? undefined : new StateStore(dataDirectory, logger);
    const restoredState = store?.load(() => loadSeedIntentions(seedPath));
    const data = restoredState ?? loadSeedState(seedPath, config.defaultDesireDynamics, logger);
    migrateConversationDesireConditions(data.desires, persona.counterpart, restoredState ? "saved_state" : "seed", logger);
    if (checkSeed) {
      logger.log("startup_check_passed", { source: restoredState ? "saved_state" : "seed" });
      process.exit(0);
    }
    return { persona, data, store, restoredState };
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

const sockets = new WebSocketServer({ noServer: true });
function broadcast(event: ServerEvent): void {
  if (!sockets.clients.size) return;
  const data = JSON.stringify(event);
  for (const socket of sockets.clients) {
    if (socket.readyState === WebSocket.OPEN) socket.send(data);
  }
}

let agent: Agent;
try {
  agent = new Agent({
    clock,
    browse: browsePage,
    models: new OpenAIModels({
      apiKey,
      decisionModel: config.decisionModel,
      response: config.responseModel,
      logger,
      persona,
    }),
    logger,
    initialBeliefs: [...config.initialBeliefs, ...data.beliefs],
    initialDesires: data.desires,
    initialIntentions: data.intentions,
    restoredState,
    idleIntentionReviewSeconds: config.idleIntentionReviewSeconds,
    saveState: store ? (state) => store.save(state) : undefined,
    outputCharsPerSecond: config.outputCharsPerSecond,
    emit: broadcast,
  });
} catch (error) {
  logger.log("startup_failed", { message: error instanceof Error ? error.message : String(error) });
  process.exit(1);
}

let ticker: AbortController | undefined;
function applyMode(mode: typeof config.mode): void {
  config.mode = mode;
  if (mode === "active" && !ticker) {
    ticker = new AbortController();
    void runTicker(ticker.signal);
    logger.log("tick_started", { intervalSeconds: config.tickIntervalSeconds });
  } else if (mode === "passive" && ticker) {
    ticker.abort();
    ticker = undefined;
    logger.log("tick_stopped", {});
  }
}
async function runTicker(signal: AbortSignal): Promise<void> {
  while (!signal.aborted) {
    try {
      await clock.sleep(config.tickIntervalSeconds * 1000, signal);
    } catch (error) {
      if (!signal.aborted) throw error;
      return;
    }
    if (!signal.aborted) agent.tick();
  }
}
// Commands run synchronously so their effects and acknowledgement stay in order on a connection.
function runCommand(command: Record<string, unknown>): string | undefined {
  switch (command.type) {
    case "input": {
      if (typeof command.text !== "string" || !command.text.trim()) return "text is required";
      agent.userMessage(command.text.trim());
      return;
    }
    case "set_mode": {
      const mode = command.mode;
      if (mode !== "active" && mode !== "passive") return "mode must be active or passive";
      if (mode === config.mode) return;
      try {
        saveMode(configPath, mode);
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
      const seconds = command.seconds;
      if (typeof seconds !== "number" || !Number.isFinite(new Date(clock.now() + seconds * 1000).getTime()) || seconds <= 0) {
        return "seconds must be a finite positive number";
      }
      clock.advance(seconds * 1000);
      return;
    }
    default: return "unknown command";
  }
}

const guiAssets = new Map<string, [string, string]>([
  ["/gui", ["index.html", "text/html; charset=utf-8"]],
  ["/gui/realtime.js", ["realtime.js", "text/javascript; charset=utf-8"]],
  ["/gui/chat.css", ["chat.css", "text/css; charset=utf-8"]],
  ["/gui/chat.js", ["chat.js", "text/javascript; charset=utf-8"]],
  ["/gui/tsuki_default.png", ["tsuki_default.png", "image/png"]],
  ["/gui/tsuki_blink.png", ["tsuki_blink.png", "image/png"]],
]);

const server = createServer((req, res) => {
  if (req.method === "GET" && req.url === "/health") {
    res.writeHead(204).end();
    return;
  }
  if (req.method === "GET" && req.url === "/") {
    res.writeHead(200, { "content-type": "text/html; charset=utf-8" });
    res.end(readFileSync(join(root, "public", "index.html")));
    return;
  }
  const asset = guiAssets.get(req.url ?? "");
  if (req.method === "GET" && asset) {
    res.writeHead(200, {
      "content-type": asset[1],
      "content-security-policy": "default-src 'self'; object-src 'none'; base-uri 'none'; frame-ancestors 'none'",
    });
    res.end(readFileSync(join(root, "public", "gui", asset[0])));
    return;
  }
  const internalPath = req.url?.match(/^\/internal-events\/([0-9a-f-]{36})$/);
  if (req.method === "GET" && internalPath) {
    const trace = agent.internalTrace(internalPath[1]);
    res.writeHead(trace ? 200 : 404, {
      "content-type": "application/json; charset=utf-8", "cache-control": "no-store",
    });
    res.end(JSON.stringify(trace ?? { error: "event not found" }));
    return;
  }
  res.writeHead(404).end();
});

server.on("upgrade", (req, socket, head) => {
  const { origin, host } = req.headers;
  if (req.url !== "/ws") {
    socket.end("HTTP/1.1 404 Not Found\r\nConnection: close\r\n\r\n");
    return;
  }
  const scheme = req.headers["x-forwarded-proto"] === "https" ? "https" : "http";
  if (origin !== undefined && origin !== `${scheme}://${host}`) {
    logger.log("websocket_origin_rejected", {});
    socket.end("HTTP/1.1 403 Forbidden\r\nConnection: close\r\n\r\n");
    return;
  }
  sockets.handleUpgrade(req, socket, head, (client) => sockets.emit("connection", client));
});

sockets.on("connection", (client) => {
  client.on("error", error => logger.log("websocket_error", { message: error.message }));
  client.on("close", (code) => logger.log("client_disconnected", { clients: sockets.clients.size, code }));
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
    let command: Record<string, unknown> | null;
    try {
      command = JSON.parse(data.toString());
    } catch {
      client.close(1007, "invalid JSON");
      return;
    }
    if (typeof command?.id !== "number" || !Number.isSafeInteger(command.id) || command.id < 1) {
      client.close(1008, "positive integer id required");
      return;
    }
    const error = runCommand(command);
    if (error) logger.log("command_rejected", { id: command.id, message: error });
    client.send(JSON.stringify({ type: "result", id: command.id, ok: !error, error }));
  });
});

for (const signal of ["SIGTERM", "SIGINT"] as const) {
  process.once(signal, () => {
    ticker?.abort();
    logger.log("shutdown", { signal });
    store?.save(agent.state());
    process.exit(0);
  });
}

server.on("error", (error) => {
  logger.log("server_error", { message: error.message });
  process.exit(1);
});

server.listen(config.port, config.host, () => {
  applyMode(config.mode);
  logger.log("listening", {
    mode: config.mode,
    url: `http://${config.host}:${config.port}/`,
    logFile: logger.path,
    stateFile: store?.path ?? null,
    decisionModel: config.decisionModel,
    responseModel: config.responseModel,
  });
});
