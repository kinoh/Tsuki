import assert from "node:assert/strict";
import { test } from "node:test";
import type { DesireConfig } from "../src/agent.ts";
import { migrateConversationDesireConditions } from "../src/desire-migrations.ts";

const counterpart = "相手";
function legacy() {
  return {
    id: "conversation", text: "会話したい", baseline: 0.5, returnSeconds: 3600,
    tickThreshold: 0.65, induceAmount: 0.3, satisfyAmount: 0.4,
    activatedBy: [],
    satisfiedBy: [
      { when: "相手が続きを返す", amount: 0.1 },
      { when: "相手と話したかったことを十分にやり取りできた", amount: 0.4 },
    ],
  } satisfies DesireConfig;
}

test("旧会話Dの条件を移行しても水準と数値を保持し、再起動時には再適用しない", () => {
  const desire = { ...legacy(), level: 0.6161234, updatedAt: 1796226244863 };
  const before = structuredClone(desire);
  const logs: { event: string; data: Record<string, unknown> }[] = [];
  const logger = { log: (event: string, data: Record<string, unknown>) => logs.push({ event, data }) };
  migrateConversationDesireConditions([desire], counterpart, "saved_state", logger);
  assert.deepEqual(desire, {
    ...before, activatedBy: ["相手から話しかけられる"],
    satisfiedBy: [
      { when: "自分が相手に届けた発話に対して、相手からその内容を受けた返事が届いた", amount: 0.1 },
      before.satisfiedBy[1],
    ],
  });
  assert.equal(logs.length, 1);
  assert.equal(logs[0].event, "desire_conditions_migrated");
  assert.equal(logs[0].data.source, "saved_state");
  assert.equal(logs[0].data.desireId, before.id);
  const migrated = structuredClone(desire);
  migrateConversationDesireConditions([desire], counterpart, "saved_state", logger);
  assert.deepEqual(desire, migrated);
  assert.equal(logs.length, 1);
});

test("個別に編集されたDや他の願望を旧会話Dとして上書きしない", () => {
  const variants: DesireConfig[] = [
    { ...legacy(), text: "知識を広げたい" },
    { ...legacy(), activatedBy: ["質問された"] },
    { ...legacy(), activatedBy: undefined },
    { ...legacy(), satisfiedBy: ["相手が続きを返す"] },
    { ...legacy(), satisfiedBy: [{ when: "相手が続きを返す", amount: 0.2 }, legacy().satisfiedBy[1]] },
    { ...legacy(), satisfiedBy: [legacy().satisfiedBy[0], { when: "相手と話したかったことを十分にやり取りできた", amount: 0.3 }] },
    { ...legacy(), satisfiedBy: [...legacy().satisfiedBy, "別の充足条件"] },
  ];
  const before = structuredClone(variants);
  migrateConversationDesireConditions(variants, counterpart, "seed", { log: () => assert.fail("unexpected migration") });
  assert.deepEqual(variants, before);
});
