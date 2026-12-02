// 子プロセスの通信を全て止め、実際の SDK へ評価と生成の応答だけを返す。
globalThis.fetch = async (url, init) => {
  const request = JSON.parse(init.body);
  if (String(url) === "https://api.openai.com/v1/responses") {
    if (request.input.includes("FAIL_GENERATION")) return new Response("生成失敗の本文", { status: 502 });
    return Response.json({ status: "completed", usage: { total_tokens: 24 }, extra: "生成応答の末尾", output: [
      { type: "function_call", call_id: "provider-call", name: "emit_message", arguments: JSON.stringify({ text: "こんにちは" }) },
    ] });
  }
  if (String(url) !== "https://api.openai.com/v1/decisions") throw new Error(`unexpected network request: ${url}`);
  const { new_beliefs: beliefs, input } = request.input[1].content[0].data;
  if (beliefs.some((text) => text.includes("FAIL_EVALUATION"))) {
    return Response.json({ error: { message: "評価失敗", type: "test_error" }, extra: "エラー本文の末尾" }, { status: 400 });
  }
  const shouldAct = beliefs.some((text) => text.startsWith("ユーザーは") && (text.includes("GENERATE_REPLY") || text.includes("FAIL_GENERATION")));
  const continuation = input.idleReviewAfterSeconds !== undefined ? "finish" : shouldAct ? "advance" : "hold";
  const effect = shouldAct ? "induced" : beliefs.some((text) => text.startsWith("自分は") || text.includes("失敗した")) ? "satisfied" : "none";
  return Response.json({
    model: "test", extra: "応答の末尾", usage: { total_tokens: 42 },
    answers: request.questions.map((q) => {
      const value = q.name === "continuation" ? continuation
        : q.name === "action" ? q.choices[0].value
        : q.choices.find((choice) => choice.value === effect || choice.value.startsWith(effect + ":")).value;
      return { name: q.name, type: "choice", choice: value, confidence: 1, probabilities: [{ value, probability: 1 }] };
    }),
  });
};
