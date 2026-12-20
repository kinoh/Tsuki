import type { BrowserReading, browsePage } from "./browser.ts";
import { randomUUID } from "node:crypto";
import type { Clock } from "./clock.ts";
import type { AgentStore } from "./state-store.ts";
import type { McpReading } from "./mcp.ts";
import { isMcpCall, parseToolCall, type McpCall, type ToolName, type ToolCall } from "./tools.ts";

export type Belief = {
  id: string;
  text: string;
  source: "initial" | "action" | "user" | "external" | "reflection";
  /** 分析用。LLM には渡さない */
  metadata?: { executionId?: string; activationId?: string };
  recordedAt?: string;
  keys?: string[];
};
export type DesireDynamics = {
  /** 基本水準（0〜1）。イベントが無ければ level はここへ回帰する */
  baseline: number;
  /** 回帰の時定数。この秒数で baseline との差が 1/e になる */
  returnSeconds: number;
  /** B 更新直後の行動閾値。B が変わらない間は指数的に下がる */
  tickThreshold: number;
  /** 個別の量を持たない充足条件で level から引く量 */
  satisfyAmount: number;
  /** 観測が「誘起」と判定されたときに level へ足す量（判定の確率を掛ける） */
  induceAmount: number;
};

export type SatisfactionCondition = string | { when: string; amount: number };

export type DesireConfig = DesireDynamics & {
  id?: string;
  text: string;
  activatedBy?: string[];
  satisfiedBy?: SatisfactionCondition[];
};

/** D と突き合わせる観測。tick は観測を運ばないので含めない */
export type Observation =
  | { type: "user_message"; text: string; images?: string[] }
  | {
      type: "agent_utterance";
      executionId: string;
      status: Exclude<ExecutionStatus, "running">;
      /** ユーザーに届いた分の発話 */
      output: string;
    }
  | { type: "page_read"; executionId: string; page: BrowserReading }
  | { type: "reflected"; executionId: string }
  | { type: "recalled"; executionId: string; recall: RecallResult }
  | { type: "resource_read"; executionId: string; reading: McpReading }
  /** 行動の結果ではなく、外から届いたリソースの変化。reading は変わった部分 */
  | { type: "resource_changed"; reading: McpReading }
  | { type: "execution_ended"; executionId: string; call: ToolCall | null; error?: string; status: "failed" | "interrupted" };

export type DesireEffect = "satisfied" | "induced" | "none";
export type AppraisalChoice = { effect: DesireEffect; conditionIndex?: number };

/** 1 つの D について、観測がその D をどう動かすかの判定 */
export type DesireAppraisal = AppraisalChoice & {
  desireId: string;
  confidence: number;
  probabilities: (AppraisalChoice & { probability: number })[];
};

/** 観測時点の D。level は今の水準（0〜1） */
export type Desire = {
  id: string;
  text: string;
  baseline: number;
  level: number;
  tickThreshold: number;
  actionThreshold: number;
  eligible: boolean;
  activatedBy?: string[];
  satisfiedBy?: SatisfactionCondition[];
};

export type TickSkipReason = "decision_in_flight" | "desires_below_threshold" | "no_new_threshold_crossing";

type DesireState = DesireConfig & { id: string; level: number; updatedAt: number };

/** 思い出した結果。beliefIds は作業記憶へ戻した B */
export type RecallResult = { query: string; total: number; beliefIds: string[] };

/** 復元用の状態。画面用の丸めた D やデバッグ時計のオフセットは保存しない */
export type AgentState = {
  version: 6;
  savedAt: string;
  lastBeliefChangeAt: number;
  /** 作業記憶にある B。長期記憶へ移った B は含まない */
  beliefs: Belief[];
  desires: DesireState[];
  activationId: string | null;
  pendingMessages: UserInputEntry[];
  /** 直近の履歴。確定した履歴はジャーナルにも残る */
  history: HistoryEntry[];
  lastUserInputAt: number | null;
  lastAgentOutputAt: number | null;
};

/** 保存失敗をモデル・ツールの失敗として処理して運転を続けない */
export class StateSaveError extends Error {}

export type ExecutionStatus = "running" | "completed" | "interrupted" | "failed";

/** images は保存した画像の ID。画像だけの入力では text が空になる */
export type UserInputEntry = { type: "user_input"; at: string; text: string; images?: string[] };
export type ExecutionEntry = {
  type: "execution";
  /** 実行の ID */
  id: string;
  /** 同じ覚醒期間の手順を結ぶ。旧履歴には存在しない */
  activationId?: string;
  at: string;
  endedAt: string | null;
  /** この一手を始めさせた入力。発話の内容は実行系がここから決める */
  trigger: Input;
  call: ToolCall | null;
  status: ExecutionStatus;
  /** ユーザーに届いた分の発話 */
  output: string;
};
export type HistoryEntry = UserInputEntry | ExecutionEntry;

export type Input =
  | { type: "belief_update" }
  | { type: "user_message"; text: string; images?: string[] }
  | {
      type: "tick" | "heartbeat";
      secondsSinceStart: number;
      secondsSinceUserInput: number | null;
      secondsSinceAgentOutput: number | null;
      secondsSinceFeedback?: number;
    };

/** 各観点から、応答側に反応を検討させるべきか */
export type JudgmentChoice = "respond" | "skip";
/**
 * 判定の問い。新しい B には観点ごとに（社会通念・tsuki・まだ応じていないか）、
 * 閾値を越えた D には D ごとに「取れる行動がありそうか」を問う
 */
export type JudgmentQuestion = "social" | "tsuki" | "unaddressed" | `desire:${string}`;
export type JudgmentAnswer = {
  question: JudgmentQuestion;
  choice: JudgmentChoice;
  confidence: number;
  probabilities: { choice: JudgmentChoice; probability: number }[];
};
/** 判定のきっかけ。新しい B か、閾値を新たに越えた D */
export type Judgment = { kind: "observation" } | { kind: "desires"; desireIds: string[] };

export type Decision = { action: "wake" | "defer"; answers: JudgmentAnswer[] };

export type Snapshot = {
  /** この状態を観測した時刻と、それまでに時間を進めた量 */
  clock: { now: string; advancedMs: number; canAdvance: boolean };
  /** 作業記憶にある B */
  beliefs: Belief[];
  /** 作業記憶の使用量と、長期記憶にある B の件数 */
  memory: { workingMemoryChars: number; usedChars: number; archivedBeliefs: number };
  desires: Desire[];
  arousal: "low" | "high";
  execution: { id: string; call: ToolCall | null } | null;
  history: HistoryEntry[];
};

export type EvaluationContext = Snapshot & {
  now: string;
  observation: Observation | null;
  observedBeliefs: Belief[];
  input: Input;
};

export type SelectionContext = EvaluationContext & { judgment: Judgment };

/** UI・ログ専用。LLM に渡す状態には含めない */
export type ModelIO = { request: unknown; response: unknown; httpStatus: number | null };
type TraceBase = {
  id: string;
  at: string;
  status: ExecutionStatus;
  error: { name: string; message: string; status?: number; body?: unknown } | null;
  latencyMs: number | null;
};
/**
 * 記録に残す評価の状況。B と履歴の全体はモデルへの入力（calls）に実際に渡した分だけを残し、ここでは複製しない
 */
export type EvaluationTraceContext = Pick<EvaluationContext, "now" | "desires" | "arousal" | "execution" | "observation" | "observedBeliefs" | "input">;
export type GenerationTraceContext = Pick<ExecutionContext, "now" | "trigger"> & {
  /** 保留分を含め、モデルに渡した順の保存済み画像。本文はトレースに残さない */
  imageIds?: string[];
};
export type EvaluationTrace = TraceBase & {
  kind: "evaluation";
  context: EvaluationTraceContext;
  calls: Partial<Record<"appraisal" | "wake", ModelIO>>;
  gate: { lastBeliefChangeAt: number; desires: Desire[] } | null;
  decision: DecisionRecord | null;
  appraisal: AppraisalRecord | null;
  /** 観測元と、この評価が開始した実行。分析専用 */
  causeExecutionId: string | null;
  generationId: string | null;
  executionId: string | null;
};
export type GenerationTrace = TraceBase & ModelIO & {
  kind: "generation";
  evaluationId: string;
  executionId: string;
  context: GenerationTraceContext;
  result: ToolCall | null;
};
export type ToolTrace = TraceBase & ModelIO & {
  kind: "tool";
  evaluationId: string;
  generationId: string;
  executionId: string;
  result: { output: string } | { beliefIds: string[]; archivedIds: string[] } | BrowserReading | McpReading | (RecallResult & { beliefs: { id: string; text: string }[] }) | null;
};
export type InternalTrace = EvaluationTrace | GenerationTrace | ToolTrace;
/** 本文は詳細取得で返す。更新は同じ ID の行へ反映する */
export type InternalRecord = {
  id: string;
  revision: number;
  kind: InternalTrace["kind"];
  at: string;
  status: ExecutionStatus;
  latencyMs: number | null;
  title: string;
  error: string | null;
  waiting?: boolean;
  decision?: DecisionRecord;
  appraisal?: AppraisalRecord;
  tool?: ToolName;
};
export type ExecutionContext = Snapshot & { now: string; trigger: Input; messages: UserInputEntry[]; feedback: Observation | null };

export interface Models {
  /** 画像ごとの説明。ids は保存した画像の ID */
  perceive(input: { text: string; images: string[] }, capture?: (io: ModelIO) => void): Promise<string[]>;
  appraise(ctx: EvaluationContext, capture?: (io: ModelIO) => void): Promise<DesireAppraisal[]>;
  /** judgment の問いすべてに答える。答えの組み合わせから起こすかを決めるのは Agent */
  decide(ctx: SelectionContext, capture?: (io: ModelIO) => void, signal?: AbortSignal): Promise<JudgmentAnswer[]>;
  act(ctx: ExecutionContext, signal: AbortSignal, capture?: (io: ModelIO) => void): Promise<ToolCall>;
}

export interface Logger {
  log(event: string, data: Record<string, unknown>): void;
}

export type DecisionRecord = {
  id: string;
  at: string;
  input: Input;
  decision: Decision;
  latencyMs: number;
  /** 判定の開始時に進行中だった一手 */
  executionAtDecision: string | null;
  staleExecution: boolean;
  superseded: boolean;
};

export type AppraisalRecord = {
  id: string;
  at: string;
  observation: Observation;
  latencyMs: number;
  results: (DesireAppraisal & { before: number; after: number })[];
};

export type AgentEvent =
  | { type: "internal"; record: InternalRecord }
  | { type: "snapshot"; snapshot: Snapshot }
  | { type: "delta"; executionId: string; delta: string }
  | { type: "tick_skipped"; at: string; reason: TickSkipReason };

/** 作業記憶の外から思い出すときの上限 */
export type RecallLimits = { maxBeliefs: number; maxChars: number };

/** 発話の実行が終わり、届いた分が確定したことの通知。通知の配信を担う側が受け取る */
export type Utterance = { executionId: string; status: Exclude<ExecutionStatus, "running">; text: string; at: string };

export type AgentOptions = {
  /** 時間の唯一の出どころ */
  clock: Clock;
  models: Models;
  browse: typeof browsePage;
  readMcp: (call: McpCall, signal: AbortSignal) => Promise<McpReading>;
  logger: Logger;
  initialBeliefs: (string | Omit<Belief, "source">)[];
  initialDesires: DesireConfig[];
  restoredState?: AgentState;
  /** 長期記憶にある B。作業記憶と同じ ID の B は作業記憶を優先する */
  archivedBeliefs?: Belief[];
  /** 永続化先。省略するとプロセスの中だけで動く */
  store?: AgentStore;
  /** 発話をユーザーに届ける速度。中断できる時間幅を作る */
  outputCharsPerSecond: number;
  /** モデルへ毎回渡す B（作業記憶）の本文の合計文字数の上限 */
  workingMemoryChars: number;
  recallLimits: RecallLimits;
  /** メモリに保持するトレースの件数。確定した古いものから外す */
  traceLimit: number;
  emit: (event: AgentEvent) => void;
  /** 確定したトレース。保存を担う側が受け取る */
  recordTrace?: (trace: InternalTrace) => void;
  onUtterance?: (utterance: Utterance) => void;
};

/** 最新の履歴だけを state と画面に残す件数。古い履歴はジャーナルから読む */
export const HISTORY_TAIL = 50;

/** 実行中の記録を残し、確定した古い記録から外す */
export function trimHistory(history: HistoryEntry[]): HistoryEntry[] {
  const result = [...history];
  for (let i = 0; result.length > HISTORY_TAIL && i < result.length;) {
    const entry = result[i];
    if (entry.type === "execution" && entry.status === "running") i++;
    else result.splice(i, 1);
  }
  return result;
}

/** B の観測と時間経過を、同じキューで順に処理する */
/** desireIds は tick で閾値を新たに越えた D */
type Task = { pendingMessage?: UserInputEntry; activationId?: string | null; observation: Observation | null; observedBeliefs: Belief[]; input: Input; desireIds?: string[] };

type Running = { entry: ExecutionEntry; abort: AbortController; done: Promise<void>; deliveryBelief?: Belief };

export class Agent {
  private readonly models: Models;
  private readonly browse: typeof browsePage;
  private readonly readMcp: AgentOptions["readMcp"];
  private readonly logger: Logger;
  private readonly emit: (event: AgentEvent) => void;
  private readonly charIntervalMs: number;
  private readonly clock: Clock;
  private readonly startedAt: number;
  private readonly store: AgentStore | undefined;
  private readonly workingMemoryChars: number;
  private readonly recallLimits: RecallLimits;
  private readonly traceLimit: number;
  private readonly recordTrace: AgentOptions["recordTrace"];
  private readonly onUtterance: AgentOptions["onUtterance"];

  /** 作業記憶。記録した順・思い出した順に並び、先頭から長期記憶へ移る */
  private beliefs: Belief[] = [];
  /** 長期記憶。作業記憶へ移った順に並ぶ */
  private readonly archive = new Map<string, Belief>();
  private desires: DesireState[] = [];
  private history: HistoryEntry[] = [];
  private current: Running | null = null;
  private activationId: string | null;
  private pendingMessages: UserInputEntry[] = [];
  private readonly responses: { trace: EvaluationTrace; task: Task; activationId: string; message: UserInputEntry | null }[] = [];
  private generating: { id: string; abort: AbortController; done: Promise<void> } | null = null;
  private appraising: Promise<void> = Promise.resolve();
  private readonly traces = new Map<string, InternalTrace>();
  private readonly internalRecords = new Map<string, InternalRecord>();

  private queue: Task[] = [];
  /** 判断中の観測。その B は判断が終わるまで作業記憶に残す */
  private evaluating: Task | null = null;
  private deciding: AbortController | null = null;
  private draining: Promise<void> | null = null;
  /** 画像の認識を待つ入力。後から届いた入力もこの順に観測する */
  private inputs: Promise<void> = Promise.resolve();
  private perceiving = 0;
  private lastBeliefChangeAt: number;
  private lastUserInputAt: number | null = null;
  private lastAgentOutputAt: number | null = null;
  /**
   * 閾値を越えてから判定を済ませた D。閾値を下回ったら外し、再び越えたときにまた判定する。
   * 判定の繰り返しを防ぐ制御のためだけの記録で、B にも保存にも含めない
   */
  private readonly judgedDesireIds = new Set<string>();

  constructor(options: AgentOptions) {
    if (!(options.outputCharsPerSecond > 0)) {
      throw new Error(`outputCharsPerSecond must be positive: ${options.outputCharsPerSecond}`);
    }
    for (const [name, value] of [
      ["workingMemoryChars", options.workingMemoryChars], ["recallLimits.maxBeliefs", options.recallLimits.maxBeliefs],
      ["recallLimits.maxChars", options.recallLimits.maxChars], ["traceLimit", options.traceLimit],
    ] as const) {
      if (!Number.isSafeInteger(value) || value <= 0) throw new Error(`${name} must be a positive integer: ${value}`);
    }
    this.clock = options.clock;
    this.startedAt = this.clock.now();
    this.lastBeliefChangeAt = options.restoredState?.lastBeliefChangeAt ?? this.startedAt;
    this.clock.onAdvance((advancedMs) => {
      this.log("clock_advanced", { advancedMs, totalAdvancedMs: this.clock.advancedMs() });
      this.emitSnapshot();
    });
    this.models = options.models;
    this.browse = options.browse;
    this.readMcp = options.readMcp;
    this.logger = options.logger;
    this.emit = options.emit;
    this.store = options.store;
    this.workingMemoryChars = options.workingMemoryChars;
    this.recallLimits = options.recallLimits;
    this.traceLimit = options.traceLimit;
    this.recordTrace = options.recordTrace;
    this.onUtterance = options.onUtterance;
    this.charIntervalMs = 1000 / options.outputCharsPerSecond;
    const restored = options.restoredState && structuredClone(options.restoredState);
    this.activationId = restored?.activationId ?? null;
    if (restored) {
      this.beliefs = restored.beliefs;
      this.desires = restored.desires;
      this.history = restored.history;
      this.pendingMessages = restored.pendingMessages;
      this.lastUserInputAt = restored.lastUserInputAt;
      this.lastAgentOutputAt = restored.lastAgentOutputAt;
      // プロセスをまたいで生成や外部ツールを再実行しない。配信済みの本文だけを残す。
      for (const entry of this.history) {
        if (entry.type !== "execution" || entry.status !== "running") continue;
        this.lastBeliefChangeAt = this.clock.now();
        entry.status = "interrupted";
        entry.endedAt = this.clock.iso();
        const delivered = this.beliefs.find((b) => b.source === "action" && b.metadata?.executionId === entry.id);
        if (delivered && entry.call?.name === "emit_message") delivered.text = actionBelief(entry);
        else {
          this.addBelief("行動の実行はプロセスの停止により中断した。", "action",
            { executionId: entry.id, activationId: entry.activationId });
        }
        this.store?.appendHistory(entry);
        this.log("execution_recovered", { executionId: entry.id, activationId: entry.activationId, status: entry.status, output: entry.output });
      }
    } else {
      for (const belief of options.initialBeliefs) {
        if (typeof belief === "string") this.addBelief(belief, "initial");
        else this.beliefs.push({ ...belief, source: "initial" });
      }
      for (const desire of options.initialDesires) {
        this.desires.push({
          ...desire,
          id: desire.id ?? randomUUID(),
          level: desire.baseline,
          updatedAt: this.clock.now(),
        });
      }
    }
    const working = new Set(this.beliefs.map((b) => b.id));
    for (const belief of options.archivedBeliefs ?? []) {
      if (!working.has(belief.id)) this.archive.set(belief.id, structuredClone(belief));
    }
    this.enforceWorkingMemory();
    this.checkpoint();
    if (!this.activationId) this.resumePendingInput();
  }

  state(): AgentState {
    return structuredClone({
      version: 6, savedAt: this.clock.iso(), lastBeliefChangeAt: this.lastBeliefChangeAt,
      beliefs: this.beliefs, desires: this.desires,
      activationId: this.activationId, pendingMessages: this.pendingMessages, history: this.history,
      lastUserInputAt: this.lastUserInputAt, lastAgentOutputAt: this.lastAgentOutputAt,
    } satisfies AgentState);
  }

  private checkpoint(mode: "now" | "throttled" = "now"): void {
    this.store?.requestSave(mode);
  }

  /** 観測や実行の前に、それまでの変化が永続化されたことを確かめる */
  private async persisted(): Promise<void> {
    await this.store?.flush();
  }

  private desireLevels(now: number): Desire[] {
    return this.desires.map((d) => {
      const level = levelAt(d, now);
      const actionThreshold = thresholdAt(d, now, this.lastBeliefChangeAt);
      return {
        id: d.id, text: d.text, baseline: d.baseline, level: round(level),
        tickThreshold: d.tickThreshold, actionThreshold, eligible: level > 0 && level >= actionThreshold,
        activatedBy: d.activatedBy, satisfiedBy: d.satisfiedBy,
      };
    });
  }

  snapshot(): Snapshot {
    return structuredClone({
      clock: { now: this.clock.iso(), advancedMs: this.clock.advancedMs(), canAdvance: this.clock.canAdvance },
      beliefs: this.beliefs,
      memory: { workingMemoryChars: this.workingMemoryChars, usedChars: beliefChars(this.beliefs), archivedBeliefs: this.archive.size },
      desires: this.desireLevels(this.clock.now()),
      arousal: this.arousal,
      execution: this.current ? { id: this.current.entry.id, call: this.current.entry.call }
        : this.generating ? { id: this.generating.id, call: null } : null,
      history: this.history,
    });
  }

  internalTrace(id: string): InternalTrace | undefined {
    const trace = this.traces.get(id);
    return trace ? structuredClone(trace) : undefined;
  }

  internalHistory(): InternalRecord[] {
    return structuredClone([...this.internalRecords.values()]);
  }

  /** images は保存済みの画像の ID。画像は認識してから観測するため、後続の入力もその後に観測する */
  userMessage(text: string, images: string[] = []): void {
    if (!this.activationId) this.deciding?.abort();
    this.lastUserInputAt = this.clock.now();
    const entry: UserInputEntry = { type: "user_input", at: this.clock.iso(), text, ...(images.length ? { images } : {}) };
    this.addHistory(entry);
    this.log("user_input", { text, images });
    const input: Input = { type: "user_message", text, ...(images.length ? { images } : {}) };
    if (!images.length && !this.perceiving) {
      this.observe({ type: "user_message", text }, input);
      return;
    }
    this.perceiving++;
    this.checkpoint();
    this.inputs = this.inputs.then(async () => {
      try {
        if (!images.length) {
          this.observe({ type: "user_message", text }, input);
          return;
        }
        const belief = await this.perceive(text, images);
        this.observe({ type: "user_message", text, images }, input, [belief]);
      } finally {
        this.perceiving--;
      }
    });
  }

  /** イベントに選んだリソースが変わった。反応するかは、ほかの観測と同じ判定で決める */
  resourceChanged(reading: McpReading): void {
    this.observe({ type: "resource_changed", reading }, { type: "belief_update" });
  }

  private async perceive(text: string, images: string[]): Promise<Belief> {
    const said = text ? `「${text}」と発言し、画像を${images.length}枚見せた` : `画像を${images.length}枚見せた`;
    this.log("perception_start", { images });
    try {
      await this.persisted();
      const descriptions = await this.models.perceive({ text, images }, (io) => this.log("perception_io", { images, ...io }));
      if (descriptions.length !== images.length) throw new Error(`perception returned ${descriptions.length} descriptions for ${images.length} images`);
      this.log("perception_completed", { images, descriptions });
      return this.addBelief(`ユーザーは${said}。${descriptions.map((d, i) => `画像${i + 1}: ${d}`).join(" ")}`, "user");
    } catch (error) {
      if (error instanceof StateSaveError) throw error;
      this.log("perception_failed", { images, message: errorMessage(error) });
      return this.addBelief(`ユーザーは${said}が、画像の内容を認識できなかった。`, "user");
    }
  }

  get arousal(): "low" | "high" {
    return this.activationId === null ? "low" : "high";
  }

  /** D が閾値を新たに越えたかだけを確かめ、越えた D があるときだけ判定に回す */
  tick(): void {
    if (this.activationId !== null) return;
    const desires = this.desireLevels(this.clock.now());
    for (const d of desires) if (!d.eligible) this.judgedDesireIds.delete(d.id);
    const crossed = desires.filter((d) => d.eligible && !this.judgedDesireIds.has(d.id)).map((d) => d.id);
    const reason: TickSkipReason | null = this.draining ? "decision_in_flight"
      : !desires.some((d) => d.eligible) ? "desires_below_threshold"
      : !crossed.length ? "no_new_threshold_crossing" : null;
    if (reason) {
      this.log("tick_skipped", { reason, desires });
      this.emit({ type: "tick_skipped", at: this.clock.iso(), reason });
      this.emitSnapshot();
      return;
    }
    for (const id of crossed) this.judgedDesireIds.add(id);
    this.enqueueClock("tick", crossed);
  }

  heartbeat(): void {
    if (!this.activationId) return;
    if (this.queue.some((task) => task.input.type === "heartbeat") || this.responses.some((r) => r.task.input.type === "heartbeat")) return;
    this.deciding?.abort();
    this.enqueueClock("heartbeat");
  }

  private enqueueClock(type: "tick" | "heartbeat", desireIds?: string[]): void {
    const now = this.clock.now();
    const since = (time: number) => Math.round((now - time) / 1000);
    this.enqueue({ observation: null, observedBeliefs: [], activationId: this.activationId, input: {
      type, secondsSinceStart: since(this.startedAt), secondsSinceFeedback: since(this.lastBeliefChangeAt),
      secondsSinceUserInput: this.lastUserInputAt === null ? null : since(this.lastUserInputAt),
      secondsSinceAgentOutput: this.lastAgentOutputAt === null ? null : since(this.lastAgentOutputAt),
    }, ...(desireIds ? { desireIds } : {}) });
  }

  async idle(): Promise<void> {
    do {
      await this.inputs;
      await this.draining;
      await this.generating?.done;
      await this.current?.done;
      await this.appraising;
    } while (this.perceiving || this.draining || this.generating || this.current);
  }

  /** 休止への遷移と入力到着が重なったとき、未配送の入力で再び起床する。 */
  private resumePendingInput(): void {
    const message = this.pendingMessages.at(-1);
    if (!message) return;
    this.enqueue({ input: { type: "user_message", text: message.text, ...(message.images ? { images: message.images } : {}) },
      observation: null, observedBeliefs: [], pendingMessage: message });
  }

  private enqueue(task: Task): void {
    // 外から届いた変化は、判定中の入力への応答を兼ねないため、その判定を止めない。
    if (task.input.type === "belief_update" && task.observation && task.observation.type !== "resource_changed" && !("status" in task.observation && task.observation.status === "interrupted")
      && !(task.observation.type === "execution_ended" && !task.observation.call)) {
      this.deciding?.abort();
    }
    this.queue.push(task);
    this.startDrain();
  }

  private startDrain(): void {
    // 永続化に失敗したら判断を再開しない。失敗は idle() の呼び出し元とストアの通知先へ伝わる。
    this.draining ??= Promise.resolve().then(() => this.drain()).finally(() => {
      this.draining = null;
    }).then(() => {
      if (this.queue.length) this.startDrain();
    });
  }

  private async drain(): Promise<void> {
    while (this.queue.length) {
      // 永続化していない観測をもとに、判断や行動へ進まない。
      await this.persisted();
      const task = this.queue.shift()!;
      this.evaluating = task;
      try {
        await this.evaluate(task);
      } finally {
        this.evaluating = null;
      }
    }
  }

  private async evaluate(task: Task): Promise<void> {
    const { observation, input } = task;
    if (task.pendingMessage && !this.pendingMessages.includes(task.pendingMessage)) return;
    if (input.type === "tick" && (this.perceiving || this.queue.some((t) => t.input.type === "user_message"))) return;
    if ((input.type === "heartbeat" || input.type === "tick") && task.activationId !== this.activationId) return;
    const id = randomUUID();
    const elapsed = this.clock.stopwatch();
    const context: EvaluationContext = { ...this.snapshot(), now: this.clock.iso(), ...structuredClone(task) };
    const trace: EvaluationTrace = {
      id, kind: "evaluation", at: context.now, status: "running", context: evaluationTraceContext(context),
      decision: null, appraisal: null, gate: null, calls: {}, executionId: null, generationId: null,
      causeExecutionId: observation && "executionId" in observation ? observation.executionId : null,
      error: null, latencyMs: null,
    };
    this.rememberTrace(trace);
    this.publishTrace(trace);
    this.log("evaluation_start", { id, context: trace.context });
    const capture = (stage: "appraisal" | "wake") => (io: ModelIO) => {
      trace.calls[stage] = structuredClone(io);
      this.log("evaluation_io", { id, stage, ...io });
      this.publishTrace(trace);
    };

    // 願望の更新は観測順。失敗や応答時間でユーザー入力の配送を止めない。
    const appraisal = observation && task.observedBeliefs.length && this.desires.length ? this.appraising.then(async () => {
      try {
        const ctx = { ...context, desires: this.desireLevels(this.clock.now()) };
        const results = await this.models.appraise(ctx, capture("appraisal"));
        trace.appraisal = this.applyAppraisals(id, observation, results, elapsed());
      } catch (error) {
        this.log("appraisal_failed", { id, message: errorMessage(error) });
        trace.error = traceError(error);
      }
    }) : null;
    if (appraisal) this.appraising = appraisal;

    try {
      const message: UserInputEntry | null = task.pendingMessage ?? (input.type === "user_message"
        ? { type: "user_input", at: context.now, text: input.text, ...(input.images ? { images: input.images } : {}) } : null);
      if (message && !task.pendingMessage) {
        this.pendingMessages.push(message);
        this.checkpoint();
      }
      const respond = await this.shouldRespond(task, context, trace, capture("wake"));
      if (respond && (!message || this.pendingMessages.includes(message))) {
        if (!this.activationId) {
          this.activationId = randomUUID();
          this.log("arousal_changed", { arousal: "high", activationId: this.activationId, trigger: input.type });
          this.emitSnapshot();
        }
        if (input.type === "user_message") this.generating?.abort.abort();
        this.responses.push({ trace, task, activationId: this.activationId, message });
        this.startNextResponse();
      }
      trace.status = "completed";
    } catch (error) {
      if (error instanceof StateSaveError) throw error;
      trace.status = "failed";
      trace.error = traceError(error);
    }
    const complete = () => {
      if (trace.error) trace.status = "failed";
      trace.latencyMs = elapsed();
      this.log(trace.status === "failed" ? "evaluation_failed" : "evaluation_completed", { id, trace });
      this.publishTrace(trace);
      this.emitSnapshot();
    };
    if (appraisal) this.appraising = appraisal.then(complete);
    else complete();
  }

  private async shouldRespond(task: Task, context: EvaluationContext, trace: EvaluationTrace, capture: (io: ModelIO) => void): Promise<boolean> {
    switch (task.input.type) {
      case "heartbeat": return true;
      case "belief_update": {
        const feedback = task.observation;
        if (feedback?.type === "resource_changed") break;
        if (!this.activationId || task.activationId !== this.activationId || !feedback) return false;
        if (feedback.type === "execution_ended") return feedback.status === "failed" && feedback.call !== null;
        return feedback.type !== "agent_utterance" || feedback.status !== "interrupted";
      }
      case "user_message":
        if (!this.activationId) return true;
        break;
      case "tick": break;
    }

    const judgment: Judgment = task.input.type === "tick" ? { kind: "desires", desireIds: task.desireIds ?? [] } : { kind: "observation" };
    if (judgment.kind === "desires" && !judgment.desireIds.length) throw new Error("tick reached the decision without crossed desires");
    trace.gate = { lastBeliefChangeAt: this.lastBeliefChangeAt, desires: context.desires };
    const controller = new AbortController();
    this.deciding = controller;
    const elapsed = this.clock.stopwatch();
    try {
      const decision = decisionFrom(judgment, await this.models.decide({ ...context, judgment }, capture, controller.signal));
      trace.decision = { id: trace.id, at: this.clock.iso(), input: task.input, decision, latencyMs: elapsed(),
        executionAtDecision: context.execution?.id ?? null, staleExecution: context.execution?.id !== this.snapshot().execution?.id,
        superseded: controller.signal.aborted };
      this.log("decision", trace.decision);
      return !controller.signal.aborted && decision.action === "wake";
    } catch (error) {
      if (!controller.signal.aborted) throw error;
      this.log("wake_check_superseded", { id: trace.id, trigger: task.input.type });
      return false;
    } finally {
      this.deciding = null;
    }
  }

  private applyAppraisals(
    id: string,
    observation: Observation,
    appraisals: DesireAppraisal[],
    latencyMs: number,
  ): AppraisalRecord {
    const now = this.clock.now();
    const results: AppraisalRecord["results"] = [];
    for (const appraisal of appraisals) {
      const desire = this.desires.find((d) => d.id === appraisal.desireId);
      if (!desire) {
        this.log("unknown_desire_id", { evaluationId: id, desireId: appraisal.desireId });
        continue;
      }
      const before = levelAt(desire, now);
      let delta = 0;
      for (const choice of appraisal.probabilities) {
        if (choice.effect === "induced") delta += desire.induceAmount * choice.probability;
        if (choice.effect === "satisfied") {
          const condition = choice.conditionIndex === undefined ? undefined : desire.satisfiedBy?.[choice.conditionIndex];
          if (choice.conditionIndex !== undefined && condition === undefined) throw new Error("unknown satisfaction condition");
          if (condition === undefined && desire.satisfiedBy?.some((c) => typeof c !== "string")) throw new Error("missing satisfaction condition");
          const amount = typeof condition === "object" ? condition.amount : desire.satisfyAmount;
          delta -= amount * choice.probability;
        }
      }
      desire.level = Math.min(1, Math.max(0, before + delta));
      desire.updatedAt = now;
      results.push({ ...appraisal, before: round(before), after: round(desire.level) });
    }
    const record: AppraisalRecord = { id, at: this.clock.iso(), observation, latencyMs, results };
    this.log("appraisal", record);
    this.checkpoint();
    return record;
  }

  /** 判定キューは生成を待たない。応答の生成だけを直列化する。 */
  private startNextResponse(): void {
    if (this.generating) return;
    let next = this.responses.shift();
    while (next && (next.activationId !== this.activationId || (next.message && !this.pendingMessages.includes(next.message)))) {
      next = this.responses.shift();
    }
    if (!next) return;
    const run = { id: randomUUID(), abort: new AbortController(), done: Promise.resolve() };
    this.generating = run;
    run.done = this.respond(next.trace, next.task, run.id, run.abort).finally(() => {
      this.generating = null;
      this.emitSnapshot();
      this.startNextResponse();
    });
  }

  private async respond(trace: EvaluationTrace, task: Task, executionId: string, abort: AbortController): Promise<void> {
    const activationId = this.activationId!;
    const evaluationId = trace.id;
    const elapsed = this.clock.stopwatch();
    const ctx: ExecutionContext = { ...this.snapshot(), now: this.clock.iso(), trigger: task.input,
      messages: [...this.pendingMessages], feedback: task.observation };
    const imageIds = ctx.messages.flatMap((m) => m.images ?? []);
    const generation: GenerationTrace = {
      id: randomUUID(), kind: "generation", evaluationId, executionId, at: ctx.now, status: "running",
      context: { now: ctx.now, trigger: ctx.trigger, ...(imageIds.length ? { imageIds } : {}) },
      request: null, response: null, httpStatus: null, result: null, error: null, latencyMs: null,
    };
    this.rememberTrace(generation);
    trace.generationId = generation.id;
    trace.executionId = executionId;
    this.publishTrace(trace);
    this.log("generation_start", { trace: generation });
    this.publishTrace(generation);
    let call: ToolCall;
    try {
      const selected = await this.models.act(ctx, abort.signal, (io) => {
        Object.assign(generation, structuredClone(io));
        this.log("generation_io", { id: generation.id, ...io });
        this.publishTrace(generation);
      });
      abort.signal.throwIfAborted();
      call = parseToolCall(selected.name, selected.arguments);
      generation.result = call;
      generation.status = "completed";
    } catch (error) {
      generation.status = abort.signal.aborted ? "interrupted" : "failed";
      generation.error = abort.signal.aborted ? null : traceError(error);
      const entry: ExecutionEntry = { type: "execution", id: executionId, activationId, at: ctx.now,
        endedAt: this.clock.iso(), trigger: task.input, call: null, status: generation.status, output: "" };
      this.addHistory(entry);
      this.store?.appendHistory(entry);
      this.observe({ type: "execution_ended", executionId, call: null, status: generation.status,
        ...(generation.error ? { error: generation.error.message } : {}) }, { type: "belief_update" });
      return;
    } finally {
      generation.latencyMs = elapsed();
      this.log("generation_ended", { trace: generation });
      this.publishTrace(generation);
    }
    // 待機を選んだ割り込みは、すでに配信・取得中の操作を続ける。
    if (call.name !== "wait_for_input" && this.current) {
      this.current.abort.abort();
      await this.current.done;
    }
    if (abort.signal.aborted) return;
    this.pendingMessages.splice(0, ctx.messages.length);
    const entry: ExecutionEntry = { type: "execution", id: executionId, activationId, at: this.clock.iso(),
      endedAt: null, trigger: task.input, call, status: "running", output: "" };
    this.addHistory(entry);
    if (call.name === "wait_for_input" || call.name === "end_activity") {
      if (call.name === "end_activity") {
        this.activationId = null;
        this.log("arousal_changed", { arousal: "low", activationId, executionId });
      }
      entry.status = "completed";
      entry.endedAt = this.clock.iso();
      this.store?.appendHistory(entry);
      this.log("response_control", { activationId, executionId, call });
      this.emitSnapshot();
      if (call.name === "end_activity") this.resumePendingInput();
      return;
    }
    const running: Running = { entry, abort: new AbortController(), done: Promise.resolve() };
    this.current = running;
    this.checkpoint();
    running.done = this.execute(running, generation, ctx.beliefs);
  }

  private async execute(running: Running, generation: GenerationTrace, shown: Belief[]): Promise<void> {
    const { entry, abort } = running;
    const call = entry.call!;
    const evaluationId = generation.evaluationId;
    const signal = abort.signal;
    const elapsed = this.clock.stopwatch();
    let failure: string | null = null;
    let page: BrowserReading | null = null;
    let resource: McpReading | null = null;
    let reflected: { beliefs: Belief[]; archivedIds: string[] } | null = null;
    let recalled: { result: RecallResult; beliefs: Belief[] } | null = null;
    const tool: ToolTrace = {
      id: entry.id, kind: "tool", evaluationId, generationId: generation.id, executionId: entry.id,
      at: this.clock.iso(), status: "running", request: structuredClone(call), response: null,
      httpStatus: null, result: null, error: null, latencyMs: null,
    };
    try {
      this.rememberTrace(tool);
      this.publishTrace(tool);
      this.log("tool_start", { executionId: entry.id, activationId: entry.activationId, call });
      this.emitSnapshot();
      // 外部へ作用する前に、実行の開始を永続化する。
      await this.persisted();
      signal.throwIfAborted();
      if (call.name === "browse_page") {
        const reading = await this.browse(call.arguments.url, signal);
        signal.throwIfAborted();
        page = reading;
      } else if (isMcpCall(call)) {
        const reading = await this.readMcp(call, signal);
        signal.throwIfAborted();
        resource = reading;
      } else if (call.name === "reflect") {
        reflected = this.reflect(call.arguments, shown, entry);
      } else if (call.name === "recall") {
        recalled = this.recall(call.arguments.query);
      } else if (call.name === "emit_message") {
        for (const char of call.arguments.text) {
          await this.clock.sleep(this.charIntervalMs, signal);
          signal.throwIfAborted();
          entry.output += char;
          this.lastAgentOutputAt = this.clock.now();
          this.lastBeliefChangeAt = this.lastAgentOutputAt;
          // 実行中の発話も、届いた部分だけを B として判断可能にする。
          const text = `自分は現在「${entry.output}」まで発話している`;
          if (running.deliveryBelief) running.deliveryBelief.text = text;
          else running.deliveryBelief = this.addBelief(text, "action", { executionId: entry.id, activationId: entry.activationId });
          // 届いた分の保存は間引く。停止時に失うのは最後の保存以降の分だけ。
          this.checkpoint("throttled");
          this.emit({ type: "delta", executionId: entry.id, delta: char });
        }
      }
    } catch (error) {
      if (error instanceof StateSaveError) throw error;
      if (!signal.aborted) failure = errorMessage(error);
      tool.error = signal.aborted ? null : traceError(error);
    }

    entry.status = signal.aborted ? "interrupted" : failure === null ? "completed" : "failed";
    entry.endedAt = this.clock.iso();
    tool.status = entry.status;
    tool.latencyMs = elapsed();
    tool.result = entry.call?.name === "browse_page" ? page
      : entry.call && isMcpCall(entry.call) ? resource
      : entry.call?.name === "reflect" ? (reflected ? { beliefIds: reflected.beliefs.map((b) => b.id), archivedIds: reflected.archivedIds } : null)
      : entry.call?.name === "recall" ? (recalled ? { ...recalled.result, beliefs: recalled.beliefs.map((b) => ({ id: b.id, text: b.text })) } : null)
      : { output: entry.output };
    tool.response = tool.result;
    this.log("tool_end", { trace: tool });
    this.publishTrace(tool);
    this.log("execution_end", {
      id: entry.id, activationId: entry.activationId, call: entry.call, status: entry.status,
      output: entry.output, latencyMs: elapsed(), ...(failure === null ? {} : { message: failure }),
    });
    if (this.current === running) this.current = null;
    this.store?.appendHistory(entry);
    if (entry.call?.name === "emit_message" && entry.output) {
      this.onUtterance?.({ executionId: entry.id, status: entry.status as Utterance["status"], text: entry.output, at: entry.endedAt });
    }

    const identity = { executionId: entry.id };
    if (running.deliveryBelief) {
      running.deliveryBelief.text = actionBelief(entry);
      this.log("belief_updated", { belief: running.deliveryBelief });
      this.observe({ type: "agent_utterance", ...identity, status: entry.status, output: entry.output },
        { type: "belief_update" }, [running.deliveryBelief]);
    } else if (page && entry.status === "completed") {
      this.observe({ type: "page_read", ...identity, page }, { type: "belief_update" });
    } else if (resource && entry.status === "completed") {
      this.observe({ type: "resource_read", ...identity, reading: resource }, { type: "belief_update" });
    } else if (reflected && entry.status === "completed") {
      this.observe({ type: "reflected", ...identity }, { type: "belief_update" }, reflected.beliefs);
    } else if (recalled && entry.status === "completed") {
      this.observe({ type: "recalled", ...identity, recall: recalled.result }, { type: "belief_update" }, undefined, recalled.beliefs);
    } else {
      this.observe({ type: "execution_ended", ...identity, call: entry.call, ...(failure ? { error: failure } : {}),
        status: entry.status === "interrupted" ? "interrupted" : "failed" }, { type: "belief_update" });
    }
  }

  /**
   * 長期記憶から、本文か keys に語句を含む B を新しい順に探し、上限まで作業記憶へ戻す。
   * 語句は大文字・小文字と全角・半角を区別せず、文字列として照合する。
   */
  private reflect(args: Extract<ToolCall, { name: "reflect" }>["arguments"], shown: Belief[], entry: ExecutionEntry) {
    // ref は生成時の並びにだけ有効。全件を確認してから作業記憶を変更する。
    const protectedIds = this.protectedBeliefIds();
    const current = new Map(this.beliefs.map((b) => [b.id, b]));
    const archived = args.archive.map((ref) => {
      const original = shown[Number(ref.slice(1)) - 1];
      const belief = original && current.get(original.id);
      if (!belief || belief.text !== original.text) throw new Error(`reflect: unknown or stale ref ${ref}`);
      if (protectedIds.has(belief.id)) throw new Error(`reflect: protected ref ${ref}`);
      return belief;
    });
    const ids = new Set(archived.map((b) => b.id));
    this.beliefs = this.beliefs.filter((b) => !ids.has(b.id));
    for (const b of archived) this.archive.set(b.id, b);
    this.store?.archiveBeliefs(archived);
    const beliefs = args.beliefs.map((text) => this.addBelief(text, "reflection",
      { executionId: entry.id, activationId: entry.activationId }));
    const archivedIds = [...ids];
    this.log("reflected", { executionId: entry.id, archivedIds, beliefIds: beliefs.map((b) => b.id) });
    return { beliefs, archivedIds };
  }

  private recall(query: string): { result: RecallResult; beliefs: Belief[] } {
    const needle = normalizeForSearch(query);
    const matches = [...this.archive.values()].reverse().filter((b) =>
      normalizeForSearch(b.text).includes(needle) || b.keys?.some((key) => normalizeForSearch(key).includes(needle)));
    const picked: Belief[] = [];
    let chars = 0;
    for (const belief of matches) {
      if (picked.length >= this.recallLimits.maxBeliefs) break;
      if (picked.length && chars + belief.text.length > this.recallLimits.maxChars) break;
      picked.push(belief);
      chars += belief.text.length;
    }
    for (const belief of picked) {
      this.archive.delete(belief.id);
      this.beliefs.push(belief);
    }
    const result = { query, total: matches.length, beliefIds: picked.map((b) => b.id) };
    this.log("recalled", { ...result, chars });
    return { result, beliefs: picked };
  }

  /** すべての観測を B へ反映してから、共通の判断キューへ渡す */
  private observe(observation: Observation, input: Input, existing?: Belief[], recalled: Belief[] = []): void {
    const metadata = observation.type === "user_message" ? undefined
      : { ..."executionId" in observation ? { executionId: observation.executionId } : {}, activationId: this.activationId ?? undefined };
    let observedBeliefs: Belief[];
    if (existing) observedBeliefs = existing;
    else if (observation.type === "user_message") {
      observedBeliefs = [this.addBelief(`ユーザーは「${observation.text}」と発言した`, "user")];
    } else if (observation.type === "page_read") {
      const page = observation.page;
      const evidence = JSON.stringify({ title: page.title, url: page.url, text: page.text, truncated: page.truncated, links: page.links });
      observedBeliefs = [this.addBelief(`ブラウザで読んだページの記載: ${evidence}`, "external", metadata)];
    } else if (observation.type === "resource_read" || observation.type === "resource_changed") {
      const { name, uri, text, truncated } = observation.reading;
      const heading = observation.type === "resource_read" ? "読んだ内容" : "新しく変わった部分";
      observedBeliefs = [this.addBelief(`「${name}」（${uri}）の${heading}${truncated ? "（途中まで）" : ""}:\n${text}`, "external", metadata)];
    } else if (observation.type === "recalled") {
      const { query, total, beliefIds } = observation.recall;
      const text = total === 0 ? `「${query}」で思い出そうとしたが、何も思い出せなかった`
        : `「${query}」で思い出そうとして、${beliefIds.length}件を思い出した${total > beliefIds.length ? `（該当${total}件のうち新しいもの）` : ""}`;
      observedBeliefs = [this.addBelief(text, "action", metadata), ...recalled];
    } else if (observation.type === "execution_ended") {
      const action = observation.call?.name ?? "行動の生成";
      observedBeliefs = [this.addBelief(`${action} は${observation.status === "failed" ? "失敗" : "中断"}した。${observation.error ?? ""}`, "action", metadata)];
    } else {
      throw new Error("utterance observation must reference its delivered belief");
    }
    this.lastBeliefChangeAt = this.clock.now();
    this.log("observation", { observation, beliefIds: observedBeliefs.map((b) => b.id) });
    this.enqueue({ observation, observedBeliefs, input, activationId: this.activationId });
    this.enforceWorkingMemory();
    this.emitSnapshot();
  }

  private protectedBeliefIds(): Set<string> {
    const protectedIds = new Set<string>();
    for (const task of [...this.queue, ...(this.evaluating ? [this.evaluating] : [])]) {
      for (const belief of task.observedBeliefs) protectedIds.add(belief.id);
    }
    if (this.current?.deliveryBelief) protectedIds.add(this.current.deliveryBelief.id);
    return protectedIds;
  }

  /**
   * 作業記憶を予算の中に収める。判断を待つ観測と配信中の発話の B は残し、
   * それ以外を古い順に長期記憶へ移す。
   */
  private enforceWorkingMemory(): void {
    const protectedIds = this.protectedBeliefIds();
    let used = beliefChars(this.beliefs);
    const archived: Belief[] = [];
    for (let i = 0; used > this.workingMemoryChars && i < this.beliefs.length;) {
      const belief = this.beliefs[i];
      if (protectedIds.has(belief.id)) { i++; continue; }
      this.beliefs.splice(i, 1);
      this.archive.set(belief.id, belief);
      archived.push(belief);
      used -= belief.text.length;
    }
    if (archived.length) {
      this.store?.archiveBeliefs(archived);
      this.log("beliefs_archived", {
        beliefIds: archived.map((b) => b.id), archivedChars: beliefChars(archived),
        usedChars: used, workingMemoryChars: this.workingMemoryChars, archivedBeliefs: this.archive.size,
      });
    }
    if (used > this.workingMemoryChars) {
      this.log("working_memory_over_budget", { usedChars: used, workingMemoryChars: this.workingMemoryChars, protectedBeliefIds: [...protectedIds] });
    }
  }

  private addBelief(text: string, source: Belief["source"], metadata?: Belief["metadata"]): Belief {
    const belief = { id: randomUUID(), text, source, recordedAt: this.clock.iso(), ...(metadata ? { metadata } : {}) };
    this.beliefs.push(belief);
    this.log("belief_added", { belief });
    return belief;
  }

  /** 画面と state には直近だけを残す。確定した入力はその場でジャーナルへ追記する */
  private addHistory(entry: HistoryEntry): void {
    this.history.push(entry);
    this.history = trimHistory(this.history);
    if (entry.type === "user_input") this.store?.appendHistory(entry);
  }

  /** ログには、アプリケーション内の時計の時刻を clockAt として添える */
  private log(event: string, data: Record<string, unknown>): void {
    this.logger.log(event, { clockAt: this.clock.iso(), ...data });
  }

  private emitSnapshot(): void {
    this.checkpoint();
    this.emit({ type: "snapshot", snapshot: this.snapshot() });
  }

  private rememberTrace(trace: InternalTrace): void {
    this.traces.set(trace.id, trace);
    for (const [id, stored] of this.traces) {
      if (this.traces.size <= this.traceLimit) break;
      if (stored.status === "running") continue;
      this.traces.delete(id);
      this.internalRecords.delete(id);
    }
  }

  private publishTrace(trace: InternalTrace): void {
    const previous = this.internalRecords.get(trace.id);
    const title = trace.kind === "evaluation"
      ? trace.context.observation?.type === "user_message" ? trace.context.observation.text || "画像"
        : trace.context.observation?.type === "agent_utterance" ? "自分の発話"
        : trace.context.observation?.type === "page_read" ? trace.context.observation.page.url
        : trace.context.observation?.type === "resource_read" ? trace.context.observation.reading.name
        : trace.context.observation?.type === "resource_changed" ? `変化: ${trace.context.observation.reading.name}`
        : trace.context.observation?.type === "reflected" ? "考えをまとめる"
        : trace.context.observation?.type === "recalled" ? `思い出す: ${trace.context.observation.recall.query}`
        : trace.context.observation?.type === "execution_ended" ? "実行の終了" : "時間経過"
      : trace.kind === "generation" ? trace.context.trigger.type : (trace.request as ToolCall).name;
    const record: InternalRecord = {
      id: trace.id, revision: (previous?.revision ?? 0) + 1, kind: trace.kind,
      at: trace.at, status: trace.status, latencyMs: trace.latencyMs, title, error: trace.error?.message ?? null,
      ...(trace.kind === "evaluation" ? {
        waiting: trace.status === "completed" && !trace.generationId && (!trace.decision || trace.decision.decision.action === "defer"),
        ...(trace.decision ? { decision: trace.decision } : {}),
        ...(trace.appraisal ? { appraisal: trace.appraisal } : {}),
      } : trace.kind === "tool" ? { tool: (trace.request as ToolCall).name } : {}),
    };
    this.internalRecords.set(trace.id, structuredClone(record));
    this.emit({ type: "internal", record });
    if (trace.status !== "running") this.recordTrace?.(structuredClone(trace));
  }
}

function evaluationTraceContext(context: EvaluationContext): EvaluationTraceContext {
  const { now, desires, arousal, execution, observation, observedBeliefs, input } = structuredClone(context);
  return { now, desires, arousal, execution, observation, observedBeliefs, input };
}

function beliefChars(beliefs: Belief[]): number {
  return beliefs.reduce((sum, belief) => sum + belief.text.length, 0);
}

function normalizeForSearch(text: string): string {
  return text.normalize("NFKC").toLowerCase();
}

function traceError(error: unknown): NonNullable<EvaluationTrace["error"]> {
  const details = error && typeof error === "object" ? error as Record<string, unknown> : {};
  return {
    name: error instanceof Error ? error.name : "Error",
    message: errorMessage(error),
    ...(typeof details.status === "number" ? { status: details.status } : {}),
    ...(details.error !== undefined ? { body: structuredClone(details.error) } : {}),
  };
}

function actionBelief(entry: ExecutionEntry): string {
  const act =
    entry.trigger.type === "user_message"
      ? `ユーザーの「${entry.trigger.text}」への応答`
      : entry.trigger.type === "tick" ? "自分からの発話" : "観測を踏まえた発話";
  const said = entry.output === "" ? "何も発話しないまま" : `「${entry.output}」まで発話して`;
  switch (entry.status) {
    case "completed":
      return `自分は${act}として「${entry.output}」と発話した`;
    case "interrupted":
      return `自分は${act}を、${said}中断した`;
    case "failed":
      return `自分は${act}に、${said}失敗した`;
    case "running":
      throw new Error(`execution ${entry.id} is still running`);
  }
}

/**
 * 判定の答えから起こすかを決める。新しい B は、まだ応じておらず、社会通念か tsuki の観点のどちらかが反応の検討を求めるとき。
 * 閾値を越えた D は、どれか 1 つでも取れる行動がありそうなとき。問いへの答えが欠けていれば判定の失敗として止める
 */
export function decisionFrom(judgment: Judgment, answers: JudgmentAnswer[]): Decision {
  const questions: JudgmentQuestion[] = judgment.kind === "observation"
    ? ["social", "tsuki", "unaddressed"]
    : judgment.desireIds.map((id) => `desire:${id}` as const);
  const responds = new Map(questions.map((question) => {
    const answer = answers.find((a) => a.question === question);
    if (!answer) throw new Error(`decision returned no answer for ${question}`);
    return [question, answer.choice === "respond"] as const;
  }));
  const wake = judgment.kind === "observation"
    ? responds.get("unaddressed")! && (responds.get("social")! || responds.get("tsuki")!)
    : [...responds.values()].some(Boolean);
  return { action: wake ? "wake" : "defer", answers };
}

function thresholdAt(d: DesireState, at: number, lastBeliefChangeAt: number): number {
  return d.tickThreshold * Math.exp(-Math.max(0, at - lastBeliefChangeAt) / 1000 / d.returnSeconds);
}

/** baseline への指数回帰 */
function levelAt(desire: DesireState, now: number): number {
  const elapsedSeconds = (now - desire.updatedAt) / 1000;
  const remaining = Math.exp(-elapsedSeconds / desire.returnSeconds);
  return desire.baseline + (desire.level - desire.baseline) * remaining;
}

function round(value: number): number {
  return Math.round(value * 1000) / 1000;
}


function errorMessage(error: unknown): string {
  return error instanceof Error ? error.message : String(error);
}
