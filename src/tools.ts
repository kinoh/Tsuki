import { pageUrl } from "./browser.ts";
import type { FunctionTool } from "openai/resources/responses/responses";

export const TOOL_NAMES = ["emit_message", "browse_page", "recall", "wait_for_input", "end_activity"] as const;
export type ToolName = (typeof TOOL_NAMES)[number];
export type ToolCall =
  | { name: "emit_message"; arguments: { text: string } }
  | { name: "browse_page"; arguments: { url: string } }
  | { name: "recall"; arguments: { query: string } }
  | { name: "wait_for_input" | "end_activity"; arguments: Record<string, never> };

const definitions: Record<ToolName, FunctionTool> = {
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
  recall: {
    type: "function", name: "recall", strict: true,
    description: "作業記憶に無い過去の B を思い出す。本文か keys に query を含む B を新しい順に作業記憶へ戻す。query は文字列としてそのまま照合するので、正規表現や複数語の組み合わせは使わず、含まれていそうな短い語句を1つ渡す。見つからなければ別の語で試す。",
    parameters: { type: "object", properties: { query: { type: "string", minLength: 1 } }, required: ["query"], additionalProperties: false },
  },
};

export function toolDefinitions(names: readonly ToolName[]): FunctionTool[] {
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
  if (name === "recall" && Object.keys(args).length === 1 && nonempty(args.query)) {
    return { name, arguments: { query: args.query.trim() } };
  }
  return fail();
}
