import type { Snapshot, Intention, IntentionEntry, Input } from "./agent.ts";

/** 沈黙の長さは判断に必要な時間の観測。起動からの経過時間や生の入力は渡さない */
export function inputForModel(input: Input) {
  return input.type === "tick" ? {
    type: input.type,
    secondsSinceUserInput: input.secondsSinceUserInput,
    secondsSinceAgentOutput: input.secondsSinceAgentOutput,
    ...(input.idleReviewAfterSeconds === undefined ? {} : { idleReviewAfterSeconds: input.idleReviewAfterSeconds }),
  } : input.type === "user_message" && input.images ? { type: input.type, images: input.images.length } : { type: input.type };
}

export function intentionForModel(intention: Intention) {
  return { text: intention.text, means: intention.means, tools: [...intention.tools], modes: structuredClone(intention.modes) };
}

/** LLM 境界の許可リスト。ログ・UI用の Snapshot や履歴は、そのまま渡さない */
export function stateForModel(ctx: Snapshot & { now: string }) {
  const active = ctx.intentions.find((i) => i.id === ctx.activeIntentionId);
  const executing = ctx.intentions.find((i) => i.id === ctx.execution?.intentionId);
  const call = ctx.execution?.call;
  const last = active && ctx.history.findLast((entry): entry is IntentionEntry =>
    entry.type === "intention" && entry.intentionId === active.id);
  return {
    now: ctx.now,
    beliefs: ctx.beliefs.map((b) => b.text),
    desires: ctx.desires.map((d) => ({
      text: d.text, baseline: d.baseline, level: d.level,
      activatedBy: d.activatedBy, satisfiedBy: d.satisfiedBy,
    })),
    intentions: ctx.intentions.map(intentionForModel),
    ...(last ? { last_step: {
      tool: last.call?.name ?? null, status: last.status,
      observations: ctx.beliefs.filter((b) => b.metadata?.executionId === last.id).map((b) => b.text),
    } } : {}),
    active_intention: active ? intentionForModel(active) : null,
    current_execution: executing ? {
      intention: intentionForModel(executing),
      tool: call?.name ?? null,
      // 未配信の発話本文を、聞こえた発話として参照させない。
    } : null,
  };
}
