import { pageUrl } from "./browser.ts";
import type { FunctionTool } from "openai/resources/responses/responses";

/** いつでも使えるツール。read_resource は読めるリソースがあるときだけ加える */
export const TOOL_NAMES = ["emit_message", "browse_page", "recall", "reflect", "wait_for_input", "end_activity"] as const;
type BuiltInTool = (typeof TOOL_NAMES)[number] | "read_resource";
/** MCP サーバーのツールは `<サーバー名>__<ツール名>` で呼ぶ */
export type McpToolName = `${string}__${string}`;
export const MCP_TOOL_NAME = /^[a-z0-9-]+__[A-Za-z0-9_-]+$/;
export type ToolName = BuiltInTool | McpToolName;
export type McpCall =
  | { name: "read_resource"; arguments: { uri: string } }
  | { name: McpToolName; arguments: { uri: string; [key: string]: unknown } };
export type ToolCall =
  | { name: "emit_message"; arguments: { text: string } }
  | { name: "browse_page"; arguments: { url: string } }
  | { name: "reflect"; arguments: { beliefs: string[]; archive: string[] } }
  | { name: "recall"; arguments: { query: string } }
  | { name: "wait_for_input" | "end_activity"; arguments: Record<string, never> }
  | McpCall;

const definitions: Record<BuiltInTool, FunctionTool> = {
  wait_for_input: {
    type: "function", name: "wait_for_input", description: "高覚醒のまま入力や heartbeat を待つ。実行中の操作は続ける。", strict: true,
    parameters: { type: "object", properties: {}, required: [], additionalProperties: false },
  },
  end_activity: {
    type: "function", name: "end_activity", description: "用件を終え、低覚醒へ戻る。", strict: true,
    parameters: { type: "object", properties: {}, required: [], additionalProperties: false },
  },
  emit_message: {
    type: "function", name: "emit_message", description: "会話相手へメッセージを届ける。", strict: true,
    parameters: { type: "object", properties: { text: { type: "string", minLength: 1 } }, required: ["text"], additionalProperties: false },
  },
  browse_page: {
    type: "function", name: "browse_page", description: "公開 HTTPS ページを開き、本文・出典・リンクを観測する。渡された URL や読んだページのリンクを使う。", strict: true,
    parameters: { type: "object", properties: { url: { type: "string" } }, required: ["url"], additionalProperties: false },
  },
  read_resource: {
    type: "function", name: "read_resource", description: "resources にあるリソースの今の内容を読む。", strict: true,
    parameters: { type: "object", properties: { uri: { type: "string", minLength: 1 } }, required: ["uri"], additionalProperties: false },
  },
  reflect: {
    type: "function", name: "reflect", strict: true,
    description: "理解・気づきを短い B として beliefs に記録し、役目を終えた B の ref を archive で長期記憶へ移す。片方は空でもよい。",
    parameters: {
      type: "object", additionalProperties: false, required: ["beliefs", "archive"],
      properties: {
        beliefs: { type: "array", items: { type: "string", minLength: 1 } },
        archive: { type: "array", items: { type: "string", pattern: "^b[1-9][0-9]*$" } },
      },
    },
  },
  recall: {
    type: "function", name: "recall", strict: true,
    description: "作業記憶に無い過去の B を思い出す。本文か keys に query を含む B を新しい順に作業記憶へ戻す。query は文字列としてそのまま照合するので、正規表現や複数語の組み合わせは使わず、含まれていそうな短い語句を1つ渡す。見つからなければ別の語で試す。",
    parameters: { type: "object", properties: { query: { type: "string", minLength: 1 } }, required: ["query"], additionalProperties: false },
  },
};

export function toolDefinitions(names: readonly BuiltInTool[]): FunctionTool[] {
  return names.map((name) => definitions[name]);
}

/** モデルや外部入力の引数を、実行する前に必ず検証する */
export function parseToolCall(name: string, value: unknown): ToolCall {
  const fail = (): never => { throw new Error(`invalid arguments for tool: ${name}`); };
  if (!value || typeof value !== "object" || Array.isArray(value)) return fail();
  const args = value as Record<string, unknown>;
  if ((name === "wait_for_input" || name === "end_activity") && Object.keys(args).length === 0) return { name, arguments: {} };
  const nonempty = (v: unknown): v is string => typeof v === "string" && v.trim() !== "";
  if (name === "emit_message" && Object.keys(args).length === 1 && nonempty(args.text)) {
    return { name, arguments: { text: args.text } };
  }
  if (name === "browse_page" && Object.keys(args).length === 1 && nonempty(args.url)) {
    return { name, arguments: { url: pageUrl(args.url).href } };
  }
  if (name === "reflect" && Object.keys(args).length === 2) {
    const { beliefs, archive } = args;
    if (!Array.isArray(beliefs) || !beliefs.every(nonempty) || !Array.isArray(archive)
      || !archive.every((ref) => nonempty(ref) && /^b[1-9][0-9]*$/.test(ref))
      || new Set(archive).size !== archive.length || !(beliefs.length || archive.length)) return fail();
    return { name, arguments: { beliefs: beliefs.map((text) => text.trim()), archive } };
  }
  if (name === "recall" && Object.keys(args).length === 1 && nonempty(args.query)) {
    return { name, arguments: { query: args.query.trim() } };
  }
  if (name === "read_resource" && Object.keys(args).length === 1 && nonempty(args.uri)) return { name, arguments: { uri: args.uri } };
  // 期間などの引数はサーバーが検証する。ここでは読む先が示されていることを確かめる。
  if (MCP_TOOL_NAME.test(name) && nonempty(args.uri)) return { name: name as McpToolName, arguments: { ...args, uri: args.uri } };
  return fail();
}

export function isMcpCall(call: ToolCall): call is McpCall {
  return call.name === "read_resource" || MCP_TOOL_NAME.test(call.name);
}
