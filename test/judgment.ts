import type { JudgmentAnswer, JudgmentQuestion, SelectionContext } from "../src/agent.ts";

/** 判定のスタブ。wake なら問いのすべてで反応の検討を求め、defer なら問いのすべてで見送る */
export function judge(ctx: SelectionContext, action: "wake" | "defer"): JudgmentAnswer[] {
  const choice = action === "wake" ? "respond" : "skip";
  const questions: JudgmentQuestion[] = ctx.judgment.kind === "observation"
    ? ["social", "tsuki", "unaddressed"]
    : ctx.judgment.desireIds.map((id) => `desire:${id}` as const);
  return questions.map((question) => ({ question, choice, confidence: 1, probabilities: [{ choice, probability: 1 }] }));
}
