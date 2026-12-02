import assert from "node:assert/strict";
import { test } from "node:test";
import { Clock } from "../src/clock.ts";

/** 待機が終わったかを、時間の経過を待たずに確かめる */
async function settled(promise: Promise<unknown>): Promise<boolean> {
  let done = false;
  void promise.then(() => (done = true));
  await new Promise((resolve) => setImmediate(resolve));
  return done;
}

test("時間を進めると現在時刻が進み、進めた量が積み上がる", () => {
  const clock = new Clock(() => 1_000);

  clock.advance(3_600_000);
  clock.advance(60_000);

  assert.equal(clock.now(), 1_000 + 3_660_000);
  assert.equal(clock.advancedMs(), 3_660_000);
  assert.equal(clock.iso(), new Date(3_661_000).toISOString());
});

test("時間は戻せない", () => {
  const clock = new Clock(() => 0);

  assert.throws(() => clock.advance(-1));
  assert.throws(() => clock.advance(0));
});

test("運用の時計は実時間に同期し、デバッグ用の時刻操作を受け付けない", () => {
  let real = 1_000;
  const clock = new Clock(() => real, false);
  assert.equal(clock.now(), real);
  assert.throws(() => clock.advance(60_000), /debug mode/);
  real += 500;
  assert.equal(clock.now(), real);
  assert.equal(clock.advancedMs(), 0);
});

test("待機は、時間を進めて期限を過ぎるとその場で終わる", async () => {
  const clock = new Clock(Date.now);
  const wait = clock.sleep(3_600_000);

  clock.advance(1_800_000);
  assert.equal(await settled(wait), false);

  clock.advance(1_800_000);
  assert.equal(await settled(wait), true);
});

test("待機は、時間を進めなくても実時間の経過で終わる", async () => {
  const clock = new Clock(Date.now);

  await clock.sleep(5);
});

test("待機は signal で中断できる", async () => {
  const clock = new Clock(Date.now);
  const abort = new AbortController();
  const wait = clock.sleep(3_600_000, abort.signal);

  abort.abort(new Error("stopped"));

  await assert.rejects(wait, /stopped/);
});

test("所要時間の計測は、時間を進めても実際にかかった時間のまま", () => {
  let real = 0;
  const clock = new Clock(() => real);
  const elapsed = clock.stopwatch();

  real = 120;
  clock.advance(3_600_000);

  assert.equal(elapsed(), 120);
});
