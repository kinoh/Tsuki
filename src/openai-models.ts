import OpenAI from "openai";
import type { ResponseCreateParamsNonStreaming } from "openai/resources/responses/responses";
import type { Preview } from "./contract.ts";
import type { DecisionCreateParams } from "openai/resources/decisions";
import { AsyncLocalStorage } from "node:async_hooks";
import type { Persona } from "./data.ts";
import type { McpOffer } from "./mcp.ts";
import { stateForModel, inputForModel } from "./model-state.ts";
import { parseToolCall, TOOL_NAMES, toolDefinitions, type ToolCall } from "./tools.ts";
import type {
  JudgmentAnswer,
  JudgmentChoice,
  JudgmentQuestion,
  DesireAppraisal,
  AppraisalChoice,
  SatisfactionCondition,
  SelectionContext,
  EvaluationContext,
  ModelIO,
  Logger,
  Models,
  ExecutionContext,
  GenerationTrace,
} from "./agent.ts";

export type ModelConfig = {
  model: string;
  /** 省略時は API 側の既定値 */
  reasoningEffort?: string;
};

const EVALUATION_INSTRUCTIONS = `B（beliefs: 信念）、D（desires: 願望）が今の状態です。
ユーザー発言・届いた自分の発話・実行の成否は B に反映済みです。
new_beliefs は今回の観測で追加・更新された B です。D の level は今の水準（0〜1）、baseline は基本水準です。
beliefs は作業記憶で、最近記録した B と最近思い出した B だけです。それ以外の B は長期記憶にあり、recall で思い出せます。作業記憶に無いことを、無かったことと見なしません。
画像が添えられていれば、それは今回の観測でユーザーが見せた画像そのものです。`;

const APPRAISAL_INSTRUCTIONS = `あなたは対話エージェントの願望を評価します。
new_beliefs に表れた観測が各願望を充足・誘起したかを、その条件に照らして判定します。
個別の充足条件があれば、今回新たに実現した内容に最もよく合うものを選びます。amount はその条件が実現したときの変化量です。`;
const DECISION_INSTRUCTIONS = `あなたは、対話エージェントの応答側に反応を検討させるかを判定します。何をするか、何もしないかは応答側が決めます。
応答側はあなたより賢く、起こされると発話・閲覧・想起のどれかを選ぶか、何もせずに終えます。起こされた応答側が何もせずに終えたなら、それはあなたの判定の誤りです。
問いはそれぞれ独立した観点です。各問いはその観点だけから、反応を検討すべきなら respond、そうでなければ skip を選びます。
時間が経ったこと自体は反応の理由になりません。
応答側が取れる行動と、その前提:
- 話しかける: 話しかける相手がいる
- 資料を読む: 相手から受け取った資料やそのリンクがある
- 過去の B を思い出す: 作業記憶に無い過去の B が関わりそうである`;
const DECISION_RESOURCES = "- リソースの今の内容を読む: resources に関わりそうなものがある";

const RESPOND_CHOICES = (respond: string, skip: string) => [
  { value: "respond", description: respond },
  { value: "skip", description: skip },
];

type EffectOption = { value: string; description: string; outcome: AppraisalChoice };

function appraisalOptions(conditions: SatisfactionCondition[] = []): EffectOption[] {
  const satisfied: EffectOption[] = conditions.some((c) => typeof c !== "string")
    ? conditions.map((condition, conditionIndex) => ({
      value: `satisfied:${conditionIndex}`, description: typeof condition === "string" ? condition : condition.when,
      outcome: { effect: "satisfied", conditionIndex },
    }))
    : [{ value: "satisfied", description: "この願望が求めていることが実現した", outcome: { effect: "satisfied" } }];
  return [
    ...satisfied,
    { value: "induced", description: "この観測で願望が強まった", outcome: { effect: "induced" } },
    { value: "none", description: "この観測は願望に関係しないか、願望を変えない", outcome: { effect: "none" } },
  ];
}

const EXECUTION_INSTRUCTIONS = `あなたは会話エージェントの行動実行担当です。人格、作業記憶 B、願望 D、届いた入力と直前のツール結果をもとに次の一手を選びます。
emit_message で発話を届け、browse_page で相手から受け取った公開資料やそのリンクを読み、recall で過去の B を思い出せます。結果を受けて次の一手を選べます。
作業の成果や、会話と思い出から得た理解・気づきは、必要に応じて発話前に reflect で簡潔に残します。推測は事実と区別し、未解決の依頼や必要な出典は残します。特に末尾の新しい B のうち、まとめ終えた長い資料や経過は今回の beliefs の ref で退避します。
reflect は相手に届きません。同じ内容を再び蒸留せず、更新後の B から次の行動を選び、伝えることがあれば発話します。
フィードバックを待つときは wait_for_input。heartbeat では経過時間と観測から、まだ用事があるか見直します。用件が済んだら end_activity で低覚醒へ戻れます。待機と終了に発話は不要です。
別の操作が進行中に呼ばれたとき、wait_for_input はその操作を継続し、新しい行動または end_activity はその操作を中断します。`;

const EXECUTION_RESOURCES = "resources は今の内容を読めるリソースです。リソースの内容は read_resource や、その URI を受け取るツールで読めます。";

const PERCEPTION_INSTRUCTIONS = `あなたは対話エージェントの知覚です。ユーザーが会話の中で見せた画像を、後から文章だけで思い出せるように記述します。
画像ごとに、写っているもの・文字・場面・雰囲気を、推測と見て分かることを区別して日本語で簡潔に書きます。
descriptions には画像の順に、画像と同じ数の記述を入れます。`;

const PERSONA_CONTEXT = `subject はあなた、counterpart は会話相手の名前です。
D の activatedBy は願望を誘起する条件、satisfiedBy は充足する条件です。観測による判定ではこれらも踏まえます。`;

function personaInstructions(persona: Persona): string {
  return `${PERSONA_CONTEXT}\n\n${persona.personality}`;
}

function personaForPrompt(persona: Persona): Record<string, unknown> {
  return { subject: persona.subject, counterpart: persona.counterpart };
}

/** 保存した画像。data は画像のバイト列 */
export type StoredImage = { mimeType: string; data: Buffer };

export class PreviewUnavailable extends Error {}

export class OpenAIModels implements Models {
  private readonly capture = new AsyncLocalStorage<((io: ModelIO) => void) | undefined>();
  private readonly client: OpenAI;
  private readonly decisionModel: string;
  private readonly response: ModelConfig;
  private readonly logger: Logger;
  private readonly persona: Persona;
  private readonly loadImage: (id: string) => StoredImage;
  private readonly offer: () => McpOffer;

  constructor(options: {
    apiKey: string;
    decisionModel: string;
    response: ModelConfig;
    logger: Logger;
    persona: Persona;
    loadImage: (id: string) => StoredImage;
    /** 今モデルに読ませてよい MCP のリソースとツール */
    offer: () => McpOffer;
  }) {
    this.client = new OpenAI({
      apiKey: options.apiKey, maxRetries: 0,
      fetch: async (url, init) => {
        const capture = this.capture.getStore();
        if (!capture) return globalThis.fetch(url, init);
        if (typeof init?.body !== "string") throw new Error("model request body must be JSON text");
        // 画像の本文は記録に残さず、種類と大きさだけを残す。
        const request: unknown = redactImages(JSON.parse(init.body));
        // 認証ヘッダーは保存せず、実際に送受信する本文だけを記録する。
        capture({ request, response: null, httpStatus: null });
        const response = await globalThis.fetch(url, init);
        const body = await response.clone().text();
        let output: unknown = body;
        try { output = JSON.parse(body); } catch { /* 非JSONのエラー本文もそのまま保持する */ }
        capture({ request, response: output, httpStatus: response.status });
        return response;
      },
    });
    this.decisionModel = options.decisionModel;
    this.response = options.response;
    this.logger = options.logger;
    this.persona = options.persona;
    this.loadImage = options.loadImage;
    this.offer = options.offer;
  }

  async availableModels(signal: AbortSignal): Promise<string[]> {
    const ids = new Set<string>();
    for await (const model of this.client.models.list({ signal })) {
      if (typeof model.id !== "string" || !model.id) throw new Error("モデル一覧に ID がない");
      ids.add(model.id);
    }
    return [...ids].sort();
  }

  private imageParts(ids: string[] | undefined): { type: "input_image"; image_url: string; detail: "auto" }[] {
    return (ids ?? []).map((id) => {
      const image = this.loadImage(id);
      return { type: "input_image", image_url: `data:${image.mimeType};base64,${image.data.toString("base64")}`, detail: "auto" };
    });
  }

  async perceive(input: { text: string; images: string[] }, capture?: (io: ModelIO) => void): Promise<string[]> {
    const response = await this.capture.run(capture, () => this.client.responses.create({
      model: this.response.model,
      instructions: PERCEPTION_INSTRUCTIONS,
      input: [{
        role: "user",
        content: [
          { type: "input_text", text: JSON.stringify({ user_text: input.text, images: input.images.length }) },
          ...this.imageParts(input.images),
        ],
      }],
      text: {
        format: {
          type: "json_schema", name: "image_descriptions", strict: true,
          schema: {
            type: "object", additionalProperties: false, required: ["descriptions"],
            properties: { descriptions: { type: "array", items: { type: "string", minLength: 1 } } },
          },
        },
      },
      store: false,
      ...reasoning(this.response),
    }));
    this.logger.log("openai_usage", { call: "perception", model: this.response.model, responseId: response.id, usage: response.usage });
    if (response.status !== "completed") throw new Error(`perception ended with ${response.status}`);
    const text = response.output.flatMap((item) => item.type === "message" ? item.content : [])
      .flatMap((part) => part.type === "output_text" ? [part.text] : []).join("");
    if (!text) throw new Error("perception returned no text");
    const parsed = JSON.parse(text) as { descriptions?: unknown };
    const descriptions = parsed.descriptions;
    if (!Array.isArray(descriptions) || descriptions.some((d) => typeof d !== "string" || !d.trim())) {
      throw new Error("perception returned invalid descriptions");
    }
    return descriptions as string[];
  }

  private async ask(stage: "appraisal" | "decision", ctx: EvaluationContext, instructions: string,
    questions: DecisionCreateParams.QuestionParamChoice[], capture?: (io: ModelIO) => void, signal?: AbortSignal) {
    const resources = stage === "decision" ? this.offer().resources : [];
    const result = await this.capture.run(capture, () => this.client.decisions.create({
      model: this.decisionModel,
      input: [
        { role: "developer", content: `${EVALUATION_INSTRUCTIONS}\n${instructions}${resources.length ? `\n${DECISION_RESOURCES}` : ""}\n\n評価対象の人格・方針:\n${personaInstructions(this.persona)}` },
        {
          role: "user",
          content: [
            {
              type: "input_json",
              data: {
                ...stateForModel(ctx),
                ...personaForPrompt(this.persona),
                input: inputForModel(ctx.input),
                new_beliefs: ctx.observedBeliefs.map((b) => b.text),
                ...(resources.length ? { resources } : {}),
              },
            },
            ...this.imageParts(ctx.observation?.type === "user_message" ? ctx.observation.images : undefined),
          ],
        },
      ],
      questions,
    }, { signal }));
    this.logger.log("openai_usage", {
      call: "evaluation",
      stage,
      model: result.model,
      questions: questions.length,
      usage: result.usage,
    });

    const choiceAnswer = (name: string) => {
      const answer = result.answers.find((a) => a.name === name);
      if (answer?.type !== "choice") {
        throw new Error(`question "${name}" returned ${answer?.type ?? "no answer"}`);
      }
      return answer;
    };
    return choiceAnswer;
  }

  async appraise(ctx: EvaluationContext, capture?: (io: ModelIO) => void): Promise<DesireAppraisal[]> {
    const options = ctx.desires.map((d) => appraisalOptions(d.satisfiedBy));
    const questions = ctx.desires.map((d, i) => ({
      type: "choice" as const, name: `desire_${i}`,
      instructions: `new_beliefs に表れた観測によって、願望「${d.text}」はどうなったか。`,
      choices: options[i].map(({ value, description }) => ({ value, description })),
    }));
    const answerFor = await this.ask("appraisal", ctx, APPRAISAL_INSTRUCTIONS, questions, capture);
    return ctx.desires.map((desire, index) => {
      const name = `desire_${index}`;
      const answer = answerFor(name);
      const outcome = (value: unknown) => {
        const choice = options[index].find((c) => c.value === value);
        if (!choice) throw new Error(`question "${name}" returned unknown choice: ${value}`);
        return choice.outcome;
      };
      return {
        desireId: desire.id, ...outcome(answer.choice), confidence: answer.confidence,
        probabilities: answer.probabilities.map((p) => ({ ...outcome(p.value), probability: p.probability })),
      };
    });
  }

  async decide(ctx: SelectionContext, capture?: (io: ModelIO) => void, signal?: AbortSignal): Promise<JudgmentAnswer[]> {
    const subject = this.persona.subject;
    const asked: { name: string; question: JudgmentQuestion; instructions: string; choices: ReturnType<typeof RESPOND_CHOICES> }[] =
      ctx.judgment.kind === "observation" ? [
        {
          name: "social", question: "social",
          instructions: "社会通念上、new_beliefs は応答や行動を検討すべきものか。会話での呼びかけ・質問・依頼・訂正・制止や、予定の通知などは検討すべきもの。相づちや独り言は検討しなくてよいもの。",
          choices: RESPOND_CHOICES("社会通念上、応答や行動を検討すべき", "社会通念上、検討しなくてよい"),
        },
        {
          name: "subject", question: "tsuki",
          instructions: `人格とこれまでの B を総合して、${subject}として new_beliefs への反応を検討すべきか。`,
          choices: RESPOND_CHOICES(`${subject}として反応を検討すべき`, `${subject}としては検討しなくてよい`),
        },
        {
          name: "unaddressed", question: "unaddressed",
          instructions: "直近の B と current_execution から見て、new_beliefs にまだ応じていないか。",
          choices: RESPOND_CHOICES("まだ応じていない", "すでに応じたか、応じている最中"),
        },
      ] : ctx.judgment.desireIds.map((id, index) => {
        const desire = ctx.desires.find((d) => d.id === id);
        if (!desire) throw new Error(`decision asked about unknown desire: ${id}`);
        return {
          name: `desire_${index}`, question: `desire:${id}` as const,
          instructions: `今の B の状況で、願望「${desire.text}」のために応答側が取れる行動がありそうか。`,
          choices: RESPOND_CHOICES("取れる行動がありそう", "取れる行動が見当たらない"),
        };
      });
    const answerFor = await this.ask("decision", ctx, DECISION_INSTRUCTIONS,
      asked.map(({ name, instructions, choices }) => ({ type: "choice" as const, name, instructions, choices })), capture, signal);
    const choice = (value: unknown): JudgmentChoice => {
      if (value !== "respond" && value !== "skip") throw new Error(`unknown decision choice: ${value}`);
      return value;
    };
    return asked.map(({ name, question }) => {
      const answer = answerFor(name);
      return { question, choice: choice(answer.choice), confidence: answer.confidence,
        probabilities: answer.probabilities.map((p) => ({ choice: choice(p.value), probability: p.probability })) };
    });
  }

  async act(ctx: ExecutionContext, signal: AbortSignal, capture?: (io: ModelIO) => void): Promise<ToolCall> {
    const { resources, tools } = this.offer();
    const input = {
      ...stateForModel(ctx), ...personaForPrompt(this.persona),
      beliefs: ctx.beliefs.map((b, i) => ({ ref: `b${i + 1}`, text: b.text })),
      input: inputForModel(ctx.trigger), messages: ctx.messages.map((m) => ({ text: m.text, imageCount: m.images?.length ?? 0 })),
      feedback: ctx.feedback && ctx.feedback.type !== "user_message" ? feedbackForResponse(ctx.feedback) : null,
      ...(resources.length ? { resources } : {}),
    };
    return this.selectTool("execution", {
      model: this.response.model, ...reasoning(this.response),
      instructions: `${EXECUTION_INSTRUCTIONS}${resources.length ? `\n${EXECUTION_RESOURCES}` : ""}\n\n${personaInstructions(this.persona)}`,
      input: this.responseInput(input, ctx.messages.flatMap((m) => m.images ?? [])),
      tools: [...toolDefinitions(resources.length ? [...TOOL_NAMES, "read_resource"] : TOOL_NAMES), ...tools],
    }, signal, capture);
  }

  /** 画像とツール定義は元の記録から復元する。試行結果は Agent に渡さない。 */
  async preview(trace: GenerationTrace, edit: Preview, signal: AbortSignal): Promise<ToolCall> {
    const request = trace.request as ResponseCreateParamsNonStreaming | null;
    if (!request?.model || !Array.isArray(request.tools) || !request.tools.every((tool) => tool.type === "function")) {
      throw new PreviewUnavailable("生成時のモデル・ツール定義が記録されていない");
    }
    const ids = trace.context.imageIds;
    if (typeof request.input !== "string") {
      const message = Array.isArray(request.input) && request.input.length === 1 ? request.input[0] : null;
      if (!message || !("content" in message) || !Array.isArray(message.content) ||
          message.content[0]?.type !== "input_text" || !ids?.length || message.content.length !== ids.length + 1 ||
          !message.content.slice(1).every((part) => part.type === "input_image")) {
        throw new PreviewUnavailable("この記録から生成時の画像を復元できない");
      }
    }
    return this.selectTool("preview", {
      model: edit.model, tools: request.tools,
      ...(edit.reasoningEffort === null ? {} : { reasoning: { effort: edit.reasoningEffort } }),
      instructions: edit.instructions, input: this.responseInput(edit.input, ids),
    }, signal);
  }

  private responseInput(input: Record<string, unknown>, imageIds: string[] | undefined): ResponseCreateParamsNonStreaming["input"] {
    const text = JSON.stringify(input);
    const images = this.imageParts(imageIds);
    return images.length ? [{ role: "user", content: [{ type: "input_text", text }, ...images] }] : text;
  }

  private async selectTool(call: "execution" | "preview", request: ResponseCreateParamsNonStreaming,
    signal: AbortSignal, capture?: (io: ModelIO) => void): Promise<ToolCall> {
    const response = await this.capture.run(capture, () => this.client.responses.create({
      ...request, tool_choice: "required", parallel_tool_calls: false, store: false,
    }, { signal }));
    this.logger.log("openai_usage", {
      call, model: request.model, responseId: response.id, usage: response.usage,
    });
    signal.throwIfAborted();
    if (response.status !== "completed") throw new Error(`tool selection ended with ${response.status}`);
    const calls = response.output.filter((item) => item.type === "function_call");
    if (calls.length !== 1 || response.output.some((item) => item.type === "message")) {
      throw new Error("execution must return exactly one tool call and no message");
    }
    return parseToolCall(calls[0].name, JSON.parse(calls[0].arguments));
  }

}

function feedbackForResponse(feedback: Exclude<ExecutionContext["feedback"], null | { type: "user_message" }>) {
  switch (feedback.type) {
    case "agent_utterance": return { type: feedback.type, status: feedback.status, output: feedback.output };
    case "page_read": return { type: feedback.type, page: feedback.page };
    case "resource_read":
    case "resource_changed": return { type: feedback.type, resource: feedback.reading };
    case "reflected": return { type: feedback.type };
    case "recalled": return { type: feedback.type, query: feedback.recall.query, total: feedback.recall.total };
    case "execution_ended": return { type: feedback.type, status: feedback.status, tool: feedback.call?.name, error: feedback.error };
  }
}

function redactImages(value: unknown): unknown {
  if (typeof value === "string") {
    const match = value.match(/^data:([^;,]+);base64,(.*)$/s);
    return match ? `data:${match[1]};base64,[${Math.floor(match[2].length * 3 / 4)} bytes omitted]` : value;
  }
  if (Array.isArray(value)) return value.map(redactImages);
  if (value && typeof value === "object") {
    return Object.fromEntries(Object.entries(value).map(([key, item]) => [key, redactImages(item)]));
  }
  return value;
}

function reasoning(config: ModelConfig): { reasoning?: { effort: never } } {
  return config.reasoningEffort === undefined
    ? {}
    : { reasoning: { effort: config.reasoningEffort as never } };
}
