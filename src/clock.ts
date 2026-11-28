type Waiter = {
  dueAt: number;
  timer: NodeJS.Timeout;
  resolve: () => void;
};

/**
 * エージェントの時間の唯一の出どころ。
 * 現在時刻・待機・経過の計測はすべてここを通す。advance で時間を進められる
 */
export class Clock {
  private readonly source: () => number;
  readonly canAdvance: boolean;
  private offsetMs = 0;
  private readonly waiters = new Set<Waiter>();
  private readonly listeners = new Set<(advancedMs: number) => void>();

  /** source は実時間（ミリ秒）の出どころ。本番では Date.now を渡す */
  constructor(source: () => number, canAdvance = true) {
    this.source = source;
    this.canAdvance = canAdvance;
  }

  /** エージェントにとっての現在時刻（ミリ秒）。進めた分を含む */
  now(): number {
    return this.source() + this.offsetMs;
  }

  iso(): string {
    return new Date(this.now()).toISOString();
  }

  /** これまでに進めた量（ミリ秒） */
  advancedMs(): number {
    return this.offsetMs;
  }

  /** 時間を進める。期限を過ぎた待機はその場で終わり、残りは新しい時刻から数え直す */
  advance(ms: number): void {
    if (!this.canAdvance) throw new Error("clock advance is only available in debug mode");
    if (!(ms > 0)) throw new Error(`clock can only move forward: ${ms}`);
    this.offsetMs += ms;
    const now = this.now();
    for (const waiter of [...this.waiters]) {
      clearTimeout(waiter.timer);
      if (waiter.dueAt <= now) {
        this.waiters.delete(waiter);
        waiter.resolve();
      } else {
        waiter.timer = setTimeout(() => this.finish(waiter), waiter.dueAt - now);
      }
    }
    for (const listener of this.listeners) listener(ms);
  }

  onAdvance(listener: (advancedMs: number) => void): void {
    this.listeners.add(listener);
  }

  /** この時計で ms 経つまで待つ。signal で中断されると signal.reason で失敗する */
  sleep(ms: number, signal?: AbortSignal): Promise<void> {
    return new Promise((resolve, reject) => {
      if (signal?.aborted) {
        reject(signal.reason);
        return;
      }
      const waiter: Waiter = {
        dueAt: this.now() + ms,
        timer: setTimeout(() => this.finish(waiter), ms),
        resolve: () => {
          signal?.removeEventListener("abort", onAbort);
          resolve();
        },
      };
      const onAbort = () => {
        clearTimeout(waiter.timer);
        this.waiters.delete(waiter);
        reject(signal?.reason);
      };
      signal?.addEventListener("abort", onAbort, { once: true });
      this.waiters.add(waiter);
    });
  }

  /** 実際にかかった時間（ミリ秒）を測る。advance の影響を受けない */
  stopwatch(): () => number {
    const startedAt = this.source();
    return () => this.source() - startedAt;
  }

  private finish(waiter: Waiter): void {
    this.waiters.delete(waiter);
    waiter.resolve();
  }
}
