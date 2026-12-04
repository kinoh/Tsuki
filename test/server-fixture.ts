import assert from "node:assert/strict";
import { readFileSync, writeFileSync } from "node:fs";
import { spawn } from "node:child_process";
import { once } from "node:events";
import { cp, mkdir, mkdtemp, readFile, rm, symlink, writeFile } from "node:fs/promises";
import { createServer } from "node:net";
import { homedir } from "node:os";
import { join } from "node:path";
import { createInterface } from "node:readline";
import type { TestContext } from "node:test";
import type { Snapshot } from "../src/agent.ts";
import { connect } from "./realtime-client.ts";

/** 公開用の初期データと疑似 API で、サーバーを別プロセスとして起動する */
export async function fixture(t: TestContext) {
  const root = join(import.meta.dirname, "..");
  const parent = join(homedir(), ".local/state/tsuki/tests");
  await mkdir(parent, { recursive: true });
  const directory = await mkdtemp(join(parent, "persistence-server-"));
  t.after(() => rm(directory, { recursive: true, force: true }));
  for (const path of ["src", "public", "api-specs", "package.json"]) {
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
  function start(dataDir: string | null = null, checkSeed = false, env: Record<string, string> = {}) {
    const path = join(directory, "config.json");
    const settings = JSON.parse(readFileSync(path, "utf8"));
    writeFileSync(path, JSON.stringify({ ...settings, seedDir: seed, dataDir }));
    const args = checkSeed ? ["--check-seed"] : [];
    const child = spawn(process.execPath, ["--import", join(import.meta.dirname, "fixtures/evaluation-fetch.mjs"), "src/server.ts", ...args], {
      cwd: directory, env: { ...process.env, FCM_PROJECT_ID: "", GCP_SERVICE_ACCOUNT_KEY: "", OPENAI_API_KEY: "test-secret-never-record", ...env }, stdio: ["ignore", "pipe", "pipe"],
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

