// 子プロセスの通信を全て止め、実際の SDK へ評価と生成の応答だけを返す。
const networkFetch = globalThis.fetch;
globalThis.fetch = async (url, init) => {
  // テストが手元で動かす MCP サーバーとは、実際に通信する。
  if (new URL(url).hostname === "127.0.0.1") return networkFetch(url, init);
  // 通知の送信先。アクセストークンの発行と送信だけを受け、端末の登録が切れた体の宛先は 404 を返す。
  if (String(url) === "https://oauth2.example.test/token") {
    if (!String(init.body).includes("grant_type=urn%3Aietf%3Aparams%3Aoauth%3Agrant-type%3Ajwt-bearer")) return new Response("bad grant", { status: 400 });
    return Response.json({ access_token: "push-access-token", expires_in: 3600 });
  }
  if (String(url).startsWith("https://fcm.googleapis.com/v1/projects/test-project/messages:send")) {
    if (init.headers.authorization !== "Bearer push-access-token") return new Response("unauthorized", { status: 401 });
    const { message } = JSON.parse(init.body);
    if (message.token === "expired-device") return Response.json({ error: { status: "NOT_FOUND", details: [{ errorCode: "UNREGISTERED" }] } }, { status: 404 });
    return Response.json({ name: `projects/test-project/messages/${message.notification.body.length}` });
  }
  if (String(url) === "https://api.openai.com/v1/models" && init.method === "GET") {
    return Response.json({ object: "list", data: ["gpt-6-luna", "gpt-6.1-terra", "gpt-6.2-sol", "gpt-6.3-astra", "gpt-6-sol", "gpt-6.3-astra-healthcare", "other-family"].map(id => ({ id, object: "model" })) });
  }
  const request = JSON.parse(init.body);
  if (String(url) === "https://api.openai.com/v1/responses" && request.text?.format?.name === "image_descriptions") {
    const images = request.input[0].content.filter((part) => part.type === "input_image");
    if (!images.length || !images.every((part) => /^data:image\/(png|jpeg);base64,/.test(part.image_url))) return new Response("bad image", { status: 400 });
    return Response.json({ status: "completed", usage: { total_tokens: 7 }, output: [
      { type: "message", role: "assistant", content: [{ type: "output_text", text: JSON.stringify({ descriptions: images.map((_, i) => `机の上の小さな鉢植え${i + 1}`) }) }] },
    ] });
  }
  if (String(url) === "https://api.openai.com/v1/responses") {
    const input = Array.isArray(request.input) ? JSON.parse(request.input[0].content[0].text) : JSON.parse(request.input);
    if (input.messages.some((m) => m.text.includes("FAIL_GENERATION"))) return new Response("生成失敗の本文", { status: 502 });
    const name = input.input.type === "heartbeat" ? "end_activity"
      : input.messages.some((m) => m.text.includes("GENERATE_REPLY")) ? "emit_message" : "wait_for_input";
    // 「MCP <ツール名> <引数の JSON>」という発言には、そのとおりにツールを呼ぶ。
    const mcp = input.messages.map((m) => m.text.match(/^MCP (\S+) (.*)$/)).find(Boolean);
    if (mcp) {
      return Response.json({ status: "completed", usage: { total_tokens: 24 }, output: [{ type: "function_call", call_id: "provider-call", name: mcp[1], arguments: mcp[2] }] });
    }
    return Response.json({ status: "completed", usage: { total_tokens: 24 }, extra: "生成応答の末尾", output: [
      { type: "function_call", call_id: "provider-call", name, arguments: JSON.stringify(name === "emit_message" ? { text: "こんにちは" } : {}) },
    ] });
  }
  if (String(url) !== "https://api.openai.com/v1/decisions") throw new Error(`unexpected network request: ${url}`);
  const { new_beliefs: beliefs } = request.input[1].content[0].data;
  if (beliefs.some((text) => text.includes("FAIL_EVALUATION"))) {
    return Response.json({ error: { message: "評価失敗", type: "test_error" }, extra: "エラー本文の末尾" }, { status: 400 });
  }
  const shouldAct = beliefs.some((text) => text.startsWith("ユーザーは") && (text.includes("GENERATE_REPLY") || text.includes("FAIL_GENERATION") || text.includes("「MCP ")))
    || beliefs.some((text) => text.includes("の新しく変わった部分") && text.includes("発火中"));
  const effect = shouldAct ? "induced" : beliefs.some((text) => text.startsWith("自分は") || text.includes("失敗した")) ? "satisfied" : "none";
  return Response.json({
    model: "test", extra: "応答の末尾", usage: { total_tokens: 42 },
    answers: request.questions.map((q) => {
      // 起床判定の問いはどれも respond / skip。D の評価の問いは効果ごとの選択肢を持つ
      const value = q.choices.some((choice) => choice.value === "respond") ? (shouldAct ? "respond" : "skip")
        : q.choices.find((choice) => choice.value === effect || choice.value.startsWith(effect + ":")).value;
      return { name: q.name, type: "choice", choice: value, confidence: 1, probabilities: [{ value, probability: 1 }] };
    }),
  });
};
