import { readFileSync } from "node:fs";
import { randomUUID } from "node:crypto";
import { createServer, type IncomingMessage, type ServerResponse } from "node:http";
import { join, resolve } from "node:path";
import { parseArgs } from "node:util";
import { browsePage } from "./browser.ts";
import { Agent, type AgentEvent } from "./agent.ts";
import { Clock } from "./clock.ts";
import { loadConfig, saveMode } from "./config.ts";
import { loadPersona, loadSeedIntentions, loadSeedState } from "./data.ts";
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

const clients = new Set<ServerResponse>();
const send = (res: ServerResponse, event: ServerEvent) => {
  res.write(`data: ${JSON.stringify(event)}\n\n`);
};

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
    emit: (event) => {
      for (const res of clients) send(res, event);
    },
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
function readJson(req: IncomingMessage, done: (body: Record<string, unknown> | null, raw: string) => void): void {
  let raw = "";
  req.setEncoding("utf8");
  req.on("data", (chunk) => (raw += chunk));
  req.on("end", () => {
    let parsed: unknown;
    try {
      parsed = JSON.parse(raw);
    } catch {
      done(null, raw);
      return;
    }
    done(typeof parsed === "object" && parsed !== null ? (parsed as Record<string, unknown>) : null, raw);
  });
}

const guiAssets = new Map<string, [string, string]>([
  ["/gui", ["index.html", "text/html; charset=utf-8"]],
  ["/gui/chat.css", ["chat.css", "text/css; charset=utf-8"]],
  ["/gui/chat.js", ["chat.js", "text/javascript; charset=utf-8"]],
  ["/gui/tsuki_default.png", ["tsuki_default.png", "image/png"]],
  ["/gui/tsuki_blink.png", ["tsuki_blink.png", "image/png"]],
]);

const server = createServer((req, res) => {
  if (req.method === "POST" && req.headers["content-type"]?.split(";")[0].trim().toLowerCase() !== "application/json") {
    logger.log("unsupported_content_type", { method: req.method });
    res.writeHead(415).end("application/json required");
    return;
  }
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
  if (req.method === "GET" && req.url === "/events") {
    res.writeHead(200, {
      "content-type": "text/event-stream",
      "cache-control": "no-cache",
      connection: "keep-alive",
      "x-accel-buffering": "no",
    });
    clients.add(res);
    logger.log("client_connected", { clients: clients.size });
    send(res, { type: "internal_session", id: internalSession });
    send(res, { type: "snapshot", snapshot: agent.snapshot() });
    for (const record of agent.internalHistory()) send(res, { type: "internal", record });
    send(res, { type: "mode", mode: config.mode });
    req.on("close", () => {
      clients.delete(res);
      logger.log("client_disconnected", { clients: clients.size });
    });
    return;
  }
  if (req.method === "POST" && req.url === "/mode") {
    readJson(req, (body) => {
      const mode = body?.mode;
      if (mode !== "active" && mode !== "passive") {
        logger.log("bad_mode", {});
        res.writeHead(400).end("mode must be active or passive");
        return;
      }
      if (mode !== config.mode) {
        try {
          saveMode(configPath, mode);
        } catch (error) {
          logger.log("mode_save_failed", { mode, message: String(error) });
          res.writeHead(500).end("could not save mode");
          return;
        }
        applyMode(mode);
        logger.log("mode_changed", { mode });
        for (const client of clients) send(client, { type: "mode", mode });
      }
      res.writeHead(204).end();
    });
    return;
  }
  if (req.method === "POST" && req.url === "/input") {
    readJson(req, (body, raw) => {
      const text = body?.text;
      if (typeof text !== "string" || text.trim() === "") {
        logger.log("bad_input", { body: raw });
        res.writeHead(400).end("text is required");
        return;
      }
      agent.userMessage(text.trim());
      res.writeHead(204).end();
    });
    return;
  }
  if (req.method === "POST" && req.url === "/clock/advance") {
    if (!clock.canAdvance) {
      logger.log("clock_advance_rejected", { reason: "persistent_mode" });
      res.writeHead(403).end("clock advance requires dataDir: null");
      return;
    }
    readJson(req, (body, raw) => {
      const seconds = body?.seconds;
      if (typeof seconds !== "number" || !(seconds > 0)) {
        logger.log("bad_clock_advance", { body: raw });
        res.writeHead(400).end("seconds must be a positive number");
        return;
      }
      clock.advance(seconds * 1000);
      res.writeHead(204).end();
    });
    return;
  }
  res.writeHead(404).end();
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
