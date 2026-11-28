import { pageUrl } from "./browser.ts";
import type { FunctionTool } from "openai/resources/responses/responses";

export const TOOL_NAMES = ["emit_message", "browse_page"] as const;
export type ToolName = (typeof TOOL_NAMES)[number];
export type ToolCall =
  | { name: "emit_message"; arguments: { text: string } }
  | { name: "browse_page"; arguments: { url: string } };

const definitions: Record<ToolName, FunctionTool> = {
  emit_message: {
    type: "function", name: "emit_message", description: "会話相手へメッセージを届ける。", strict: true,
    parameters: { type: "object", properties: { text: { type: "string", minLength: 1 } }, required: ["text"], additionalProperties: false },
  },
  browse_page: {
    type: "function", name: "browse_page", description: "公開 HTTPS ページを開き、本文・出典・リンクを観測する。渡された URL や読んだページのリンクを使う。", strict: true,
    parameters: { type: "object", properties: { url: { type: "string" } }, required: ["url"], additionalProperties: false },
  },
};

export function toolDefinitions(names: ToolName[]): FunctionTool[] {
  return names.map((name) => definitions[name]);
}

/** モデルや外部入力の引数を、実行する前に必ず検証する */
export function parseToolCall(name: string, value: unknown): ToolCall {
  const fail = (): never => { throw new Error(`invalid arguments for tool: ${name}`); };
  if (!value || typeof value !== "object" || Array.isArray(value)) return fail();
  const args = value as Record<string, unknown>;
  const nonempty = (v: unknown): v is string => typeof v === "string" && v.trim() !== "";
  if (name === "emit_message" && Object.keys(args).length === 1 && nonempty(args.text)) {
    return { name, arguments: { text: args.text } };
  }
  if (name === "browse_page" && Object.keys(args).length === 1 && nonempty(args.url)) {
    return { name, arguments: { url: pageUrl(args.url).href } };
  }
  return fail();
}
