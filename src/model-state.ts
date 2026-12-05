import type { Snapshot, Input } from "./agent.ts";

/** 沈黙の長さは判断に必要な時間の観測。起動からの経過時間や生の入力は渡さない */
export function inputForModel(input: Input) {
  return (input.type === "tick" || input.type === "heartbeat") ? {
    type: input.type,
    secondsSinceUserInput: input.secondsSinceUserInput,
    secondsSinceAgentOutput: input.secondsSinceAgentOutput,
    secondsSinceFeedback: input.secondsSinceFeedback,
  } : input.type === "user_message" && input.images ? { type: input.type, images: input.images.length } : { type: input.type };
}

/** LLM 境界の許可リスト。ログ・UI用の Snapshot や履歴は、そのまま渡さない */
export function stateForModel(ctx: Snapshot & { now: string }) {
  return {
    now: ctx.now,
    beliefs: ctx.beliefs.map((b) => b.text),
    desires: ctx.desires.map((d) => ({
      text: d.text, baseline: d.baseline, level: d.level,
      activatedBy: d.activatedBy, satisfiedBy: d.satisfiedBy,
    })),
    arousal: ctx.arousal,
    current_execution: ctx.execution?.call?.name ?? null,
  };
}
