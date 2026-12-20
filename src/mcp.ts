import { Client, StreamableHTTPClientTransport, type Tool } from "@modelcontextprotocol/client";
import type { FunctionTool } from "openai/resources/responses/responses";
import type { Logger } from "./agent.ts";
import { contractViolation } from "./contract.ts";
import { MCP_TOOL_NAME, type McpCall } from "./tools.ts";

/** 管理画面で選んだリソース。visible はモデルに読ませるか、eventIntervalSeconds は変化を確かめる間隔 */
export type McpResourceSetting = { uri: string; name: string; visible: boolean; eventIntervalSeconds: number | null };
export type McpServerSetting = { id: string; url: string; resources: McpResourceSetting[] };

/** サーバーの今の一覧と設定を合わせた、管理画面用の形 */
export type McpServerView = {
  id: string; url: string; error: string | null;
  /** available が false のものは、設定に残っているがサーバーの一覧に無い */
  resources: (McpResourceSetting & { available: boolean })[];
};

export type McpReading = { uri: string; name: string; text: string; truncated: boolean };
/** モデルに渡す、読んでよいリソースとツール */
export type McpOffer = { resources: { uri: string; name: string }[]; tools: FunctionTool[] };

/** 1 回の読み取りで B に入れる文字数。ブラウザで読む本文と同じ */
const MAX_TEXT = 12000;
const LIST_TIMEOUT_MS = 10000;
const READ_TIMEOUT_MS = 30000;

/** 設定ファイルと管理画面の入力を、使う前に必ず検証する */
export function parseMcpServers(value: unknown): McpServerSetting[] {
  const violation = contractViolation("http.schema.json#/$defs/McpServerSettings", value);
  if (violation) throw new Error(violation);
  const servers = value as McpServerSetting[];
  const ids = new Set<string>();
  const uris = new Set<string>();
  for (const server of servers) {
    if (ids.has(server.id)) throw new Error(`サーバー名 ${server.id} が重複している`);
    ids.add(server.id);
    const url = URL.parse(server.url);
    if (!url || !["http:", "https:"].includes(url.protocol)) throw new Error(`${server.id} の URL は http か https にする`);
    if (url.username || url.password) throw new Error(`${server.id} の URL に認証情報は入れられない`);
    for (const { uri } of server.resources) {
      // URI だけで読み先が決まるようにする。
      if (uris.has(uri)) throw new Error(`リソース ${uri} が重複している`);
      uris.add(uri);
    }
  }
  return servers;
}

/** 読む先を uri で示し、読み取り専用と宣言したツールだけを使う。それ以外は、選んだリソースに収まるか確かめられない */
function restrictable(tool: Tool): boolean {
  return tool.annotations?.readOnlyHint === true && tool.inputSchema.required?.includes("uri") === true
    && tool.inputSchema.properties?.uri !== undefined;
}

export class McpConnections {
  private servers: McpServerSetting[];
  private readonly logger: Logger;
  /** 一覧を取れたサーバーのツール。取れていないサーバーは含まない */
  private readonly tools = new Map<string, FunctionTool[]>();

  constructor(servers: McpServerSetting[], logger: Logger) {
    this.servers = servers;
    this.logger = logger;
  }

  configure(servers: McpServerSetting[]): void {
    for (const previous of this.servers) {
      if (!servers.some((s) => s.id === previous.id && s.url === previous.url)) this.tools.delete(previous.id);
    }
    this.servers = servers;
  }

  /** 全サーバーの一覧を取り直す。1 台の失敗は、そのサーバーの error に留める */
  inspect(): Promise<McpServerView[]> {
    return Promise.all(this.servers.map((server) => this.list(server)));
  }

  /** まだ一覧を取れていないサーバーへつなぎ直す */
  async connectMissing(): Promise<void> {
    await Promise.all(this.servers.filter((s) => !this.tools.has(s.id)).map((s) => this.list(s)));
  }

  offer(): McpOffer {
    const shown = this.servers.map((s) => ({ id: s.id, resources: s.resources.filter((r) => r.visible) })).filter((s) => s.resources.length);
    return {
      resources: shown.flatMap((s) => s.resources.map(({ uri, name }) => ({ uri, name }))),
      tools: shown.flatMap((s) => this.tools.get(s.id) ?? []),
    };
  }

  /** モデルが選んだ読み取り。見せると選んだリソースでなければ、サーバーへ送らずに失敗させる */
  async call(call: McpCall, signal: AbortSignal): Promise<McpReading> {
    const uri = call.arguments.uri;
    const name = call.name === "read_resource" ? null : call.name.split("__");
    const found = this.find(uri, (server, resource) => resource.visible && (name === null || server.id === name[0]));
    if (!found) {
      this.logger.log("mcp_call_rejected", { tool: call.name, uri, reason: "resource_not_visible" });
      throw new Error(`${uri} は読めるリソースに無い`);
    }
    if (name === null) return this.read(found.server, found.resource, signal);
    if (!this.tools.get(found.server.id)?.some((t) => t.name === call.name)) {
      this.logger.log("mcp_call_rejected", { tool: call.name, uri, reason: "tool_not_offered" });
      throw new Error(`${call.name} は使えるツールに無い`);
    }
    return this.use(found.server, READ_TIMEOUT_MS, { operation: "tools/call", tool: call.name, uri }, async (client, deadline) => {
      const result = await client.callTool({ name: name.slice(1).join("__"), arguments: call.arguments }, { signal: deadline, timeout: READ_TIMEOUT_MS });
      const text = result.content.flatMap((part) => part.type === "text" ? [part.text] : []).join("\n");
      if (result.isError) throw new Error(text || `${call.name} failed`);
      return reading(found.resource, text);
    }, signal);
  }

  /** 変化の確認のための読み取り。イベントにすると選んだリソースだけを読む */
  async readForEvent(uri: string, signal: AbortSignal): Promise<McpReading> {
    const found = this.find(uri, (_, resource) => resource.eventIntervalSeconds !== null);
    if (!found) throw new Error(`${uri} はイベントにするリソースに無い`);
    return this.read(found.server, found.resource, signal);
  }

  private find(uri: string, allowed: (server: McpServerSetting, resource: McpResourceSetting) => boolean) {
    for (const server of this.servers) {
      const resource = server.resources.find((r) => r.uri === uri && allowed(server, r));
      if (resource) return { server, resource };
    }
    return null;
  }

  private read(server: McpServerSetting, resource: McpResourceSetting, signal: AbortSignal): Promise<McpReading> {
    return this.use(server, READ_TIMEOUT_MS, { operation: "resources/read", uri: resource.uri }, async (client, deadline) => {
      const { contents } = await client.readResource({ uri: resource.uri }, { signal: deadline, timeout: READ_TIMEOUT_MS, cacheMode: "bypass" });
      return reading(resource, contents.flatMap((part) => "text" in part ? [part.text] : []).join("\n"));
    }, signal);
  }

  private async list(server: McpServerSetting): Promise<McpServerView> {
    const { id, url } = server;
    const saved = (available: (uri: string) => boolean) => server.resources.map((r) => ({ ...r, available: available(r.uri) }));
    try {
      const { resources, tools } = await this.use(server, LIST_TIMEOUT_MS, { operation: "list" }, async (client, signal) => {
        const options = { signal, timeout: LIST_TIMEOUT_MS };
        const [resources, tools] = await Promise.all([client.listResources(undefined, options), client.listTools(undefined, options)]);
        return { resources: resources.resources, tools: tools.tools };
      });
      const usable: FunctionTool[] = [];
      const skipped: string[] = [];
      for (const tool of tools) {
        const name = `${id}__${tool.name}`;
        if (!restrictable(tool) || !MCP_TOOL_NAME.test(name) || name.length > 64) { skipped.push(tool.name); continue; }
        usable.push({ type: "function", name, description: tool.description, strict: false, parameters: tool.inputSchema as Record<string, unknown> });
      }
      // 待つ間に設定が変わっていたら、古い接続先のツールを残さない。
      if (this.servers.some((s) => s.id === id && s.url === url)) this.tools.set(id, usable);
      this.logger.log("mcp_listed", { server: id, resources: resources.length, tools: usable.map((t) => t.name), skippedTools: skipped });
      const listed = new Set(resources.map((r) => r.uri));
      const chosen = new Map(saved((uri) => listed.has(uri)).map((r) => [r.uri, r]));
      return { id, url, error: null, resources: [
        ...resources.map((r) => ({
          uri: r.uri, visible: false, eventIntervalSeconds: null, available: true, ...chosen.get(r.uri), name: r.title || r.name || r.uri,
        })),
        ...[...chosen.values()].filter((r) => !r.available),
      ] };
    } catch (error) {
      // 一覧を取れないだけで、選んだリソースが消えたとは見なさない。
      return { id, url, error: message(error), resources: saved(() => true) };
    }
  }

  /** 操作ごとに接続し、終わったらセッションを閉じる。サーバーの再起動をまたぐ状態を持たない */
  private async use<T>(server: McpServerSetting, timeoutMs: number, context: Record<string, unknown>,
    run: (client: Client, signal: AbortSignal) => Promise<T>, signal?: AbortSignal): Promise<T> {
    const startedAt = performance.now();
    const deadline = AbortSignal.any([AbortSignal.timeout(timeoutMs), ...(signal ? [signal] : [])]);
    const client = new Client({ name: "tsuki", version: "1.0.0" });
    const transport = new StreamableHTTPClientTransport(new URL(server.url));
    const latencyMs = () => Math.round(performance.now() - startedAt);
    try {
      await client.connect(transport, { signal: deadline, timeout: timeoutMs });
      const result = await run(client, deadline);
      this.logger.log("mcp_completed", { server: server.id, ...context, latencyMs: latencyMs() });
      return result;
    } catch (error) {
      this.logger.log(signal?.aborted ? "mcp_interrupted" : "mcp_failed", { server: server.id, ...context, latencyMs: latencyMs(), message: message(error) });
      throw error;
    } finally {
      // 読み取りの結果は確定しているため、後始末を待たせず、失敗は記録だけする。
      void (transport.sessionId ? transport.terminateSession() : Promise.resolve()).finally(() => client.close()).catch((error: unknown) => {
        this.logger.log("mcp_close_failed", { server: server.id, message: message(error) });
      });
    }
  }
}

function reading({ uri, name }: McpResourceSetting, text: string): McpReading {
  if (!text.trim()) throw new Error(`${uri} に読める文章が無い`);
  return { uri, name, text: text.slice(0, MAX_TEXT), truncated: text.length > MAX_TEXT };
}

function message(error: unknown): string {
  if (!(error instanceof Error)) return String(error);
  return error.cause instanceof Error ? `${error.message}: ${error.cause.message}` : error.message;
}
