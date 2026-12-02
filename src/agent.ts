import type { BrowserReading, browsePage } from "./browser.ts";
import { randomUUID } from "node:crypto";
import type { Clock } from "./clock.ts";
import { parseToolCall, type ToolName, type ToolCall } from "./tools.ts";

export type Belief = {
  id: string;
  text: string;
  source: "initial" | "action" | "user" | "external";
  /** 分析用。LLM には渡さない */
  metadata?: { executionId?: string; intentionId?: string };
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
  | { type: "user_message"; text: string }
  | {
      type: "agent_utterance";
      intentionId: string;
      executionId: string;
      status: Exclude<IntentionStatus, "running">;
      /** ユーザーに届いた分の発話 */
      output: string;
    }
  | { type: "page_read"; intentionId: string; executionId: string; page: BrowserReading }
  | { type: "execution_ended"; intentionId: string; executionId: string; call: ToolCall | null; status: "failed" | "interrupted" };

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

/** 復元用の状態。画面用の丸めた D やデバッグ時計のオフセットは保存しない */
export type AgentState = {
  version: 4;
  lastReviewAt: number;
  savedAt: string;
  lastBeliefChangeAt: number;
  beliefs: Belief[];
  desires: DesireState[];
  intentions: Intention[];
  activeIntentionId: string | null;
  history: HistoryEntry[];
  lastUserInputAt: number | null;
  lastAgentOutputAt: number | null;
};

/** 保存失敗をモデル・ツールの失敗として処理して運転を続けない */
export class StateSaveError extends Error {}

export type IntentionStatus = "running" | "completed" | "interrupted" | "failed";

/** 保持している意図。個々の実行が終わっても残る */
export type Intention = {
  id: string;
  means: "speech" | "research";
  text: string;
  tools: ToolName[];
  modes: { value: string; when: string }[];
};

export type UserInputEntry = { type: "user_input"; at: string; text: string };
export type IntentionEntry = {
  type: "intention";
  /** 実行の ID */
  id: string;
  /** 実行した意図の ID */
  intentionId: string;
  at: string;
  endedAt: string | null;
  /** この I を始めさせた入力。発話の内容は実行系がここから決める */
  trigger: Input;
  call: ToolCall | null;
  status: IntentionStatus;
  /** ユーザーに届いた分の発話 */
  output: string;
};
export type HistoryEntry = UserInputEntry | IntentionEntry;

export type Input =
  | { type: "belief_update" }
  | { type: "user_message"; text: string }
  | {
      type: "tick";
      secondsSinceStart: number;
      secondsSinceUserInput: number | null;
      secondsSinceAgentOutput: number | null;
      /** 手の空いた I を時間で再判断するときの、最後の B 更新からの秒数 */
      idleReviewAfterSeconds?: number;
    };

export type Decision = {
  intentionId: string;
  confidence: number;
  probabilities: { intentionId: string; probability: number }[];
};

export type ContinuationAction = "advance" | "hold" | "finish";
export type Continuation = {
  action: ContinuationAction;
  confidence: number;
  probabilities: { action: ContinuationAction; probability: number }[];
};

export type Snapshot = {
  /** この状態を観測した時刻と、それまでに時間を進めた量 */
  clock: { now: string; advancedMs: number; canAdvance: boolean };
  beliefs: Belief[];
  desires: Desire[];
  intentions: Intention[];
  activeIntentionId: string | null;
  execution: { id: string; intentionId: string; call: ToolCall | null } | null;
  history: HistoryEntry[];
};

export type EvaluationContext = Snapshot & {
  now: string;
  observation: Observation | null;
  observedBeliefs: Belief[];
  input: Input;
};

export type SelectionContext = EvaluationContext & { eligibleDesireIds: string[] };

/** UI・ログ専用。LLM に渡す状態には含めない */
export type ModelIO = { request: unknown; response: unknown; httpStatus: number | null };
type TraceBase = {
  id: string;
  at: string;
  status: IntentionStatus;
  error: { name: string; message: string; status?: number; body?: unknown } | null;
  latencyMs: number | null;
};
export type EvaluationTrace = TraceBase & {
  kind: "evaluation";
  context: EvaluationContext;
  calls: Partial<Record<"appraisal" | "selection" | "continuation", ModelIO>>;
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
  context: ExecutionContext;
  result: ToolCall | null;
};
export type ToolTrace = TraceBase & ModelIO & {
  kind: "tool";
  evaluationId: string;
  generationId: string;
  executionId: string;
  result: { output: string } | BrowserReading | null;
};
export type InternalTrace = EvaluationTrace | GenerationTrace | ToolTrace;
/** 本文は詳細取得で返す。更新は同じ ID の行へ反映する */
export type InternalRecord = {
  id: string;
  revision: number;
  kind: InternalTrace["kind"];
  at: string;
  status: IntentionStatus;
  latencyMs: number | null;
  title: string;
  error: string | null;
  waiting?: boolean;
  decision?: DecisionRecord;
  appraisal?: AppraisalRecord;
  tool?: ToolName;
  means?: Intention["means"];
};
export type ExecutionContext = Snapshot & { now: string; trigger: Input; intention: Intention };

export interface Models {
  appraise(ctx: EvaluationContext, capture?: (io: ModelIO) => void): Promise<DesireAppraisal[]>;
  decide(ctx: SelectionContext, capture?: (io: ModelIO) => void): Promise<Decision>;
  continueIntention(ctx: EvaluationContext, capture?: (io: ModelIO) => void): Promise<Continuation>;
  act(ctx: ExecutionContext, signal: AbortSignal, capture?: (io: ModelIO) => void): Promise<ToolCall>;
}

export interface Logger {
  log(event: string, data: Record<string, unknown>): void;
}

export type DecisionRecord = {
  id: string;
  at: string;
  input: Input;
  decision: (Decision & { action: "set_intention" }) | (Continuation & { intentionId: string });
  latencyMs: number;
  /** 判断時の実行 ID。change_intention の適用時に既に終わっていれば stale */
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

export type AgentOptions = {
  /** 時間の唯一の出どころ */
  clock: Clock;
  models: Models;
  browse: typeof browsePage;
  logger: Logger;
  initialBeliefs: (string | Omit<Belief, "source">)[];
  initialDesires: DesireConfig[];
  initialIntentions: Intention[];
  restoredState?: AgentState;
  saveState?: (state: AgentState) => void;
  idleIntentionReviewSeconds: number;
  /** 発話をユーザーに届ける速度。中断できる時間幅を作る */
  outputCharsPerSecond: number;
  emit: (event: AgentEvent) => void;
};

/** B の観測と時間経過を、同じキューで順に処理する */
type Task = { observation: Observation | null; observedBeliefs: Belief[]; input: Input };

type Running = { entry: IntentionEntry; abort: AbortController; done: Promise<void>; deliveryBelief?: Belief };

export class Agent {
  private readonly models: Models;
  private readonly browse: typeof browsePage;
  private readonly logger: Logger;
  private readonly emit: (event: AgentEvent) => void;
  private readonly charIntervalMs: number;
  private readonly idleReviewIntervalMs: number;
  private readonly clock: Clock;
  private readonly startedAt: number;
  private readonly saveState: AgentOptions["saveState"];

  private beliefs: Belief[] = [];
  private desires: DesireState[] = [];
  private readonly intentions: Intention[];
  private history: HistoryEntry[] = [];
  private current: Running | null = null;
  private activeIntentionId: string | null = null;
  private readonly traces = new Map<string, InternalTrace>();
  private readonly internalRecords = new Map<string, InternalRecord>();

  private queue: Task[] = [];
  private draining: Promise<void> | null = null;
  private lastBeliefChangeAt: number;
  private lastReviewAt: number;
  private lastUserInputAt: number | null = null;
  private lastAgentOutputAt: number | null = null;

  constructor(options: AgentOptions) {
    if (!(options.outputCharsPerSecond > 0)) {
      throw new Error(`outputCharsPerSecond must be positive: ${options.outputCharsPerSecond}`);
    }
    this.idleReviewIntervalMs = options.idleIntentionReviewSeconds * 1000;
    if (!Number.isFinite(this.idleReviewIntervalMs) || this.idleReviewIntervalMs <= 0) {
      throw new Error(`idleIntentionReviewSeconds must be finite and positive: ${options.idleIntentionReviewSeconds}`);
    }
    this.clock = options.clock;
    this.startedAt = this.clock.now();
    this.lastReviewAt = options.restoredState?.lastReviewAt ?? this.startedAt;
    this.lastBeliefChangeAt = options.restoredState?.lastBeliefChangeAt ?? this.startedAt;
    this.clock.onAdvance((advancedMs) => {
      this.log("clock_advanced", { advancedMs, totalAdvancedMs: this.clock.advancedMs() });
      this.emitSnapshot();
    });
    this.models = options.models;
    this.browse = options.browse;
    this.logger = options.logger;
    this.emit = options.emit;
    this.charIntervalMs = 1000 / options.outputCharsPerSecond;
    const restored = options.restoredState && structuredClone(options.restoredState);
    this.intentions = restored?.intentions ?? structuredClone(options.initialIntentions);
    this.log("intentions_loaded", { intentions: this.intentions, idleIntentionReviewSeconds: options.idleIntentionReviewSeconds });
    if (restored) {
      this.beliefs = restored.beliefs;
      this.desires = restored.desires;
      this.history = restored.history;
      this.activeIntentionId = restored.activeIntentionId;
      this.lastUserInputAt = restored.lastUserInputAt;
      this.lastAgentOutputAt = restored.lastAgentOutputAt;
      // プロセスをまたいで生成や外部ツールを再実行しない。配信済みの本文だけを残す。
      for (const entry of this.history) {
        if (entry.type !== "intention" || entry.status !== "running") continue;
        this.lastBeliefChangeAt = this.clock.now();
        entry.status = "interrupted";
        entry.endedAt = this.clock.iso();
        const delivered = this.beliefs.find((b) => b.source === "action" && b.metadata?.executionId === entry.id);
        if (delivered && entry.call?.name === "emit_message") delivered.text = actionBelief(entry);
        else {
          const intention = this.intentions.find((i) => i.id === entry.intentionId)!;
          this.addBelief(`意図「${intention.text}」の実行はプロセスの停止により中断した。`, "action",
            { executionId: entry.id, intentionId: entry.intentionId });
        }
        this.log("execution_recovered", { executionId: entry.id, intentionId: entry.intentionId, status: entry.status, output: entry.output });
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
    this.saveState = options.saveState;
    this.checkpoint();
  }

  state(): AgentState {
    return structuredClone({
      version: 4, lastReviewAt: this.lastReviewAt, savedAt: this.clock.iso(), lastBeliefChangeAt: this.lastBeliefChangeAt,
      beliefs: this.beliefs, desires: this.desires, intentions: this.intentions,
      activeIntentionId: this.activeIntentionId, history: this.history,
      lastUserInputAt: this.lastUserInputAt, lastAgentOutputAt: this.lastAgentOutputAt,
    });
  }

  private checkpoint(): void {
    if (!this.saveState) return;
    try {
      this.saveState(this.state());
    } catch (error) {
      throw new StateSaveError("failed to persist agent state", { cause: error });
    }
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
      desires: this.desireLevels(this.clock.now()),
      intentions: this.intentions,
      activeIntentionId: this.activeIntentionId,
      execution: this.current
        ? { id: this.current.entry.id, intentionId: this.current.entry.intentionId, call: this.current.entry.call }
        : null,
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

  userMessage(text: string): void {
    this.lastUserInputAt = this.clock.now();
    this.history.push({ type: "user_input", at: this.clock.iso(), text });
    this.log("user_input", { text });
    this.observe({ type: "user_message", text }, { type: "user_message", text });
  }

  /**
   * 定期 tick。判断が進行中なら積まずに捨てる。
   * 新規開始は D の閾値、継続中は新たな閾値越えと手の空いた時間を調べる。
   */
  tick(): void {
    if (this.draining) {
      this.log("tick_skipped", { reason: "decision_in_flight" });
      this.emit({ type: "tick_skipped", at: this.clock.iso(), reason: "decision_in_flight" });
      return;
    }
    const now = this.clock.now();
    const desires = this.desireLevels(now);
    const idleReviewDue = this.activeIntentionId !== null && this.current === null
      && now - Math.max(this.lastReviewAt, this.lastBeliefChangeAt) >= this.idleReviewIntervalMs;
    let reason: TickSkipReason | undefined;
    if (!idleReviewDue && !desires.some((d) => d.eligible)) reason = "desires_below_threshold";
    else if (!idleReviewDue && this.activeIntentionId !== null) {
      const crossed = this.desires.some((d, i) => {
        // 各 D の直近の評価・B の更新以降に、時間だけで閾値に届いたか。
        const since = Math.max(this.lastReviewAt, this.lastBeliefChangeAt, d.updatedAt);
        const before = levelAt(d, since);
        return desires[i].eligible
          && (before <= 0 || before < thresholdAt(d, since, this.lastBeliefChangeAt));
      });
      if (!crossed) reason = "no_new_threshold_crossing";
    }
    if (reason) {
      this.log("tick_skipped", { reason, desires, lastBeliefChangeAt: this.lastBeliefChangeAt });
      this.emit({ type: "tick_skipped", at: this.clock.iso(), reason });
      this.emitSnapshot();
      return;
    }
    const since = (t: number | null) => (t === null ? null : Math.round((now - t) / 1000));
    this.enqueue({
      observation: null,
      observedBeliefs: [],
      input: {
        type: "tick",
        secondsSinceStart: Math.round((now - this.startedAt) / 1000),
        secondsSinceUserInput: since(this.lastUserInputAt),
        secondsSinceAgentOutput: since(this.lastAgentOutputAt),
        ...(idleReviewDue ? { idleReviewAfterSeconds: Math.round((now - this.lastBeliefChangeAt) / 1000) } : {}),
      },
    });
  }

  /** 判断キューが空になり、実行中の I も終わるまで待つ */
  async idle(): Promise<void> {
    while (this.draining || this.current) {
      await this.draining;
      await this.current?.done;
    }
  }

  private enqueue(task: Task): void {
    this.queue.push(task);
    this.startDrain();
  }

  private startDrain(): void {
    this.draining ??= Promise.resolve().then(() => this.drain()).finally(() => {
      this.draining = null;
      if (this.queue.length) this.startDrain();
    });
  }

  private async drain(): Promise<void> {
    for (let task = this.queue.shift(); task; task = this.queue.shift()) {
      await this.evaluate(task);
    }
  }

  private hasPendingInput(): boolean {
    return this.queue.some((task) => needsDecision(task.observation));
  }

  private async evaluate(task: Task): Promise<void> {
    const { observation, input } = task;
    const id = randomUUID();
    const elapsed = this.clock.stopwatch();
    const context: EvaluationContext = { ...this.snapshot(), now: this.clock.iso(), ...structuredClone(task) };
    const trace: EvaluationTrace = {
      id, kind: "evaluation", at: context.now, status: "running", context,
      decision: null, appraisal: null, gate: null, calls: {}, executionId: null, generationId: null,
      causeExecutionId: observation && observation.type !== "user_message" ? observation.executionId : null,
      error: null, latencyMs: null,
    };
    this.traces.set(id, trace);
    this.publishTrace(trace);
    this.log("evaluation_start", { id, context });
    const capture = (stage: "appraisal" | "selection" | "continuation") => (io: ModelIO) => {
      trace.calls[stage] = structuredClone(io);
      this.log("evaluation_io", { id, stage, ...io });
      this.publishTrace(trace);
    };

    try {
      if (observation && this.desires.length) {
        const appraisals = await this.models.appraise(context, capture("appraisal"));
        trace.appraisal = this.applyAppraisals(id, observation, appraisals, elapsed());
      }
      const snapshot = this.snapshot();
      trace.gate = { lastBeliefChangeAt: this.lastBeliefChangeAt, desires: snapshot.desires };
      const eligibleDesireIds = snapshot.desires.filter((d) => d.eligible).map((d) => d.id);
      this.log("action_threshold_checked", { id, ...trace.gate, eligibleDesireIds, pendingObservations: this.queue.length });
      if (needsDecision(observation) && !this.hasPendingInput()) {
        const selection: SelectionContext = { ...context, ...snapshot, now: snapshot.clock.now, eligibleDesireIds };
        const selectElapsed = this.clock.stopwatch();
        if (snapshot.activeIntentionId !== null) {
          this.lastReviewAt = Date.parse(snapshot.clock.now);
          const next = await this.models.continueIntention(selection, capture("continuation"));
          await this.applyDecision(trace, selection, { ...next, intentionId: snapshot.activeIntentionId }, selectElapsed());
        } else if (eligibleDesireIds.length && this.intentions.length) {
          this.lastReviewAt = Date.parse(snapshot.clock.now);
          const start = await this.models.decide(selection, capture("selection"));
          if (!this.intentions.some((i) => i.id === start.intentionId)) throw new Error(`unknown intention: ${start.intentionId}`);
          await this.applyDecision(trace, selection, { ...start, action: "set_intention" }, selectElapsed());
        }
      }
      trace.status = "completed";
    } catch (error) {
      if (error instanceof StateSaveError) throw error;
      trace.status = "failed";
      trace.error = traceError(error);
    }
    trace.latencyMs = elapsed();
    this.log(trace.status === "failed" ? "evaluation_failed" : "evaluation_completed", { id, trace });
    this.publishTrace(trace);
    this.emitSnapshot();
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

  private async applyDecision(
    trace: EvaluationTrace,
    selection: SelectionContext,
    decision: DecisionRecord["decision"],
    latencyMs: number,
  ): Promise<void> {
    const id = trace.id;
    const input = selection.input;
    const executionAtDecision = selection.execution?.id ?? null;
    const staleExecution = (this.current?.entry.id ?? null) !== executionAtDecision;
    const superseded = this.hasPendingInput() || (decision.action === "set_intention" &&
      !this.desireLevels(this.clock.now()).some((d) => d.eligible && selection.eligibleDesireIds.includes(d.id)));
    const record: DecisionRecord = {
      id, at: this.clock.iso(), input, decision, latencyMs, executionAtDecision, staleExecution, superseded,
    };
    trace.decision = record;
    this.log("decision", record);

    if (staleExecution || superseded || decision.action === "hold") return;
    if (decision.action === "finish") {
      this.activeIntentionId = null;
      this.log("intention_finished", { evaluationId: id, intentionId: decision.intentionId });
      this.checkpoint();
    }
    if (this.current) {
      this.current.abort.abort();
      await this.current.done;
    }
    if (decision.action === "finish") return;
    if (this.hasPendingInput()) {
      record.superseded = true;
      this.log("decision_superseded", { evaluationId: id });
      return;
    }
    const executionId = randomUUID();
    trace.executionId = executionId;
    this.publishTrace(trace);
    this.startIntention(input, decision.intentionId, id, executionId);
  }

  private startIntention(trigger: Input, intentionId: string, evaluationId: string, executionId: string): void {
    const entry: IntentionEntry = {
      type: "intention",
      id: executionId,
      intentionId,
      at: this.clock.iso(),
      endedAt: null,
      trigger,
      call: null,
      status: "running",
      output: "",
    };
    this.history.push(entry);
    this.activeIntentionId = intentionId;
    const abort = new AbortController();
    const running: Running = { entry, abort, done: Promise.resolve() };
    this.current = running;
    this.log("intention_start", { id: entry.id, intentionId, evaluationId, trigger });
    this.checkpoint();
    running.done = this.runIntention(running, evaluationId);
  }

  private async runIntention(running: Running, evaluationId: string): Promise<void> {
    const { entry, abort } = running;
    const signal = abort.signal;
    const elapsed = this.clock.stopwatch();
    let failure: string | null = null;
    let generation: GenerationTrace | null = null;
    let tool: ToolTrace | null = null;
    let page: BrowserReading | null = null;
    let toolElapsed: (() => number) | null = null;
    try {
      const intention = this.intentions.find((i) => i.id === entry.intentionId);
      if (!intention) throw new Error(`unknown intention: ${entry.intentionId}`);
      const ctx: ExecutionContext = {
        ...this.snapshot(), now: this.clock.iso(), trigger: entry.trigger, intention: structuredClone(intention),
      };
      generation = {
        id: randomUUID(), kind: "generation", evaluationId, executionId: entry.id,
        at: this.clock.iso(), status: "running", context: structuredClone(ctx),
        request: null, response: null, httpStatus: null, result: null, error: null, latencyMs: null,
      };
      const generationTrace = generation;
      this.traces.set(generation.id, generation);
      const parent = this.traces.get(evaluationId);
      if (parent?.kind === "evaluation") {
        parent.generationId = generation.id;
        this.publishTrace(parent);
      }
      this.log("generation_start", { trace: generation });
      this.publishTrace(generation);
      const selected = await this.models.act(ctx, signal, (io) => {
        Object.assign(generationTrace, structuredClone(io));
        this.log("generation_io", { id: generationTrace.id, ...io });
        this.publishTrace(generationTrace);
      });
      generation.result = structuredClone(selected);
      signal.throwIfAborted();
      const call = parseToolCall(selected.name, selected.arguments);
      if (!intention.tools.includes(call.name)) throw new Error(`tool ${call.name} is not allowed for intention ${intention.id}`);
      entry.call = call;
      generation.status = "completed";
      generation.latencyMs = elapsed();
      this.log("generation_completed", { trace: generation });
      this.publishTrace(generation);
      tool = {
        id: entry.id, kind: "tool", evaluationId, generationId: generation.id, executionId: entry.id,
        at: this.clock.iso(), status: "running", request: structuredClone(call), response: null,
        httpStatus: null, result: null, error: null, latencyMs: null,
      };
      toolElapsed = this.clock.stopwatch();
      this.traces.set(tool.id, tool);
      this.publishTrace(tool);
      this.log("tool_start", { executionId: entry.id, intentionId: intention.id, call });
      this.emitSnapshot();
      if (call.name === "browse_page") {
        const reading = await this.browse(call.arguments.url, signal);
        signal.throwIfAborted();
        page = reading;
      } else {
        for (const char of call.arguments.text) {
          await this.clock.sleep(this.charIntervalMs, signal);
          signal.throwIfAborted();
          entry.output += char;
          this.lastAgentOutputAt = this.clock.now();
          this.lastBeliefChangeAt = this.lastAgentOutputAt;
          // 実行中の発話も、届いた部分だけを B として判断可能にする。
          const text = `自分は現在「${entry.output}」まで発話している`;
          if (running.deliveryBelief) running.deliveryBelief.text = text;
          else running.deliveryBelief = this.addBelief(text, "action", { executionId: entry.id, intentionId: entry.intentionId });
          this.checkpoint();
          this.emit({ type: "delta", executionId: entry.id, delta: char });
        }
      }
    } catch (error) {
      if (error instanceof StateSaveError) throw error;
      if (!signal.aborted) failure = errorMessage(error);
      const trace = tool ?? generation;
      if (trace) trace.error = signal.aborted ? null : traceError(error);
    }

    entry.status = signal.aborted ? "interrupted" : failure === null ? "completed" : "failed";
    entry.endedAt = this.clock.iso();
    if (tool) {
      tool.status = entry.status;
      tool.latencyMs = toolElapsed!();
      tool.result = entry.call?.name === "browse_page" ? page : { output: entry.output };
      tool.response = tool.result;
      this.log("tool_end", { trace: tool });
      this.publishTrace(tool);
    } else if (generation) {
      generation.status = entry.status;
      generation.latencyMs = elapsed();
      this.log("generation_ended", { trace: generation });
      this.publishTrace(generation);
    }
    this.log("intention_end", {
      id: entry.id, intentionId: entry.intentionId, call: entry.call, status: entry.status,
      output: entry.output, latencyMs: elapsed(), ...(failure === null ? {} : { message: failure }),
    });
    if (this.current === running) this.current = null;

    const identity = { intentionId: entry.intentionId, executionId: entry.id };
    if (running.deliveryBelief) {
      running.deliveryBelief.text = actionBelief(entry);
      this.log("belief_updated", { belief: running.deliveryBelief });
      this.observe({ type: "agent_utterance", ...identity, status: entry.status, output: entry.output },
        { type: "belief_update" }, [running.deliveryBelief]);
    } else if (page && entry.status === "completed") {
      this.observe({ type: "page_read", ...identity, page }, { type: "belief_update" });
    } else {
      this.observe({ type: "execution_ended", ...identity, call: entry.call,
        status: entry.status === "interrupted" ? "interrupted" : "failed" }, { type: "belief_update" });
    }
  }

  /** すべての観測を B へ反映してから、共通の判断キューへ渡す */
  private observe(observation: Observation, input: Input, existing?: Belief[]): void {
    const metadata = observation.type === "user_message" ? undefined
      : { executionId: observation.executionId, intentionId: observation.intentionId };
    let observedBeliefs: Belief[];
    if (existing) observedBeliefs = existing;
    else if (observation.type === "user_message") {
      observedBeliefs = [this.addBelief(`ユーザーは「${observation.text}」と発言した`, "user")];
    } else if (observation.type === "page_read") {
      const page = observation.page;
      const evidence = JSON.stringify({ title: page.title, url: page.url, text: page.text, truncated: page.truncated, links: page.links });
      observedBeliefs = [this.addBelief(`ブラウザで読んだページの記載: ${evidence}`, "external", metadata)];
    } else if (observation.type === "execution_ended") {
      const intention = this.intentions.find((i) => i.id === observation.intentionId)!;
      const action = observation.call ? `${observation.call.name}({})` : "実行するツールの選択";
      observedBeliefs = [this.addBelief(`意図「${intention.text}」の ${action} は${observation.status === "failed" ? "失敗" : "中断"}した。`, "action", metadata)];
    } else {
      throw new Error("utterance observation must reference its delivered belief");
    }
    this.lastBeliefChangeAt = this.clock.now();
    this.log("observation", { observation, beliefIds: observedBeliefs.map((b) => b.id) });
    this.emitSnapshot();
    this.enqueue({ observation, observedBeliefs, input });
  }

  private addBelief(text: string, source: Belief["source"], metadata?: Belief["metadata"]): Belief {
    const belief = { id: randomUUID(), text, source, recordedAt: this.clock.iso(), ...(metadata ? { metadata } : {}) };
    this.beliefs.push(belief);
    this.log("belief_added", { belief });
    return belief;
  }

  /** ログには、アプリケーション内の時計の時刻を clockAt として添える */
  private log(event: string, data: Record<string, unknown>): void {
    this.logger.log(event, { clockAt: this.clock.iso(), ...data });
  }

  private emitSnapshot(): void {
    this.checkpoint();
    this.emit({ type: "snapshot", snapshot: this.snapshot() });
  }

  private publishTrace(trace: InternalTrace): void {
    const previous = this.internalRecords.get(trace.id);
    const title = trace.kind === "evaluation"
      ? trace.context.observation?.type === "user_message" ? trace.context.observation.text
        : trace.context.observation?.type === "agent_utterance" ? "自分の発話"
        : trace.context.observation?.type === "page_read" ? trace.context.observation.page.url
        : trace.context.observation?.type === "execution_ended" ? "実行の終了" : "時間経過"
      : trace.kind === "generation" ? trace.context.intention.text : (trace.request as ToolCall).name;
    const record: InternalRecord = {
      id: trace.id, revision: (previous?.revision ?? 0) + 1, kind: trace.kind,
      at: trace.at, status: trace.status, latencyMs: trace.latencyMs, title, error: trace.error?.message ?? null,
      ...(trace.kind === "evaluation" ? {
        waiting: trace.status === "completed" && (!trace.decision || trace.decision.decision.action === "hold"),
        ...(trace.decision ? { decision: trace.decision } : {}),
        ...(trace.appraisal ? { appraisal: trace.appraisal } : {}),
      } : trace.kind === "tool" ? { tool: (trace.request as ToolCall).name } : { means: trace.context.intention.means }),
    };
    this.internalRecords.set(trace.id, structuredClone(record));
    this.emit({ type: "internal", record });
  }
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

function actionBelief(entry: IntentionEntry): string {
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
      throw new Error(`intention ${entry.id} is still running`);
  }
}

function needsDecision(observation: Observation | null): boolean {
  // 判断が中断させた実行の終了通知。新たな入力への反応を追い越さない。
  return !(observation && "status" in observation && observation.status === "interrupted");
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
