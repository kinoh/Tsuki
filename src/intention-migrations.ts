import { randomUUID } from "node:crypto";
import type { Intention, Logger } from "./agent.ts";

/**
 * 作業記憶から外れた B を思い出す I が無い初期データ・保存状態へ、思い出す I を一度だけ加える。
 * 文面は人格に依らない一般的なもので、初期データに recall の I があればそちらを使う。
 */
export function addRecallIntention(intentions: Intention[], source: "seed" | "saved_state", logger: Logger): void {
  if (intentions.some((intention) => intention.tools.includes("recall"))) return;
  const intention: Intention = {
    id: randomUUID(), means: "recall", text: "前に見聞きしたことを思い出す", tools: ["recall"],
    modes: [{ value: "記憶を探す", when: "覚えているはずのことが作業記憶に見当たらない" }],
  };
  intentions.push(intention);
  logger.log("intention_migrated", { migration: "add-recall", source, intention });
}
