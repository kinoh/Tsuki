import { isDeepStrictEqual } from "node:util";
import type { DesireConfig, Logger } from "./agent.ts";

/** 旧会話Dの条件だけを移行する。水準・数値パラメータ・個別に編集された条件は保持する。 */
export function migrateConversationDesireConditions(
  desires: DesireConfig[],
  counterpart: string,
  source: "seed" | "saved_state",
  logger: Logger,
): void {
  const previous = {
    activatedBy: [],
    satisfiedBy: [
      { when: `${counterpart}が続きを返す`, amount: 0.1 },
      { when: `${counterpart}と話したかったことを十分にやり取りできた`, amount: 0.4 },
    ],
  };
  for (const desire of desires) {
    if (desire.text !== "会話したい"
      || !isDeepStrictEqual({ activatedBy: desire.activatedBy, satisfiedBy: desire.satisfiedBy }, previous)) continue;
    desire.activatedBy = [`${counterpart}から話しかけられる`];
    desire.satisfiedBy = [
      { when: `自分が相手に届けた発話に対して、${counterpart}からその内容を受けた返事が届いた`, amount: 0.1 },
      { ...previous.satisfiedBy[1] },
    ];
    logger.log("desire_conditions_migrated", {
      migration: "conversation-call-and-reply", source, desireId: desire.id,
      before: previous,
      after: { activatedBy: desire.activatedBy, satisfiedBy: desire.satisfiedBy },
    });
  }
}
