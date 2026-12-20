const $ = id => document.getElementById(id);
const fields = $("fields");
const dialog = document.querySelector("dialog");
const editor = el("div");
editor.id = "editor";
const id = location.hash.slice(1);
let endpoint;
const labels = new Map(Object.entries({
  beliefs: "作業記憶", desires: "願望", messages: "メッセージ", subject: "自分の名前", counterpart: "相手の名前",
  input: "きっかけ", feedback: "直前の結果", now: "時刻", arousal: "覚醒状態", current_execution: "実行中の操作",
}));
const kind = value => value === null ? "null" : Array.isArray(value) ? "array" : typeof value;
const container = value => value !== null && typeof value === "object";
const equal = (a, b) => JSON.stringify(a) === JSON.stringify(b);
let original;
let draft;
let selected = null; // null は指示文、それ以外は input のキー
let comparing = false;
let trials = 0;

function el(tag, className, text) {
  const node = document.createElement(tag);
  if (className) node.className = className;
  if (text !== undefined) node.textContent = text;
  return node;
}

function button(text, click, style, label) {
  const node = el("button", style, text);
  node.type = "button";
  if (label) {
    node.title = label;
    node.setAttribute("aria-label", label);
  }
  node.onclick = click;
  return node;
}

function fail(error) {
  console.error("playground", id, error);
  $("error").textContent = error.message;
  $("error").hidden = false;
}

async function request(url, init) {
  const response = await fetch(url, init);
  if (response.status === 404 && url.startsWith("/internal-events/")) {
    throw new Error("この返答の記録が見つからないよ。保持期間を確認してね。");
  }
  const body = await response.json();
  if (!response.ok) throw new Error(body.error);
  return body;
}

// 配列の途中で追加・削除したとき、ずれた後続要素を全部変更扱いにしない。
function changes(before, after, path = "", list = []) {
  if (equal(before, after)) return list;
  if (Array.isArray(before) && Array.isArray(after)) {
    let left = before.length, right = after.length;
    while (left && right && equal(before[left - 1], after[right - 1])) { left--; right--; }
    for (let i = 0; i < Math.max(left, right); i++) {
      changes(i < left ? before[i] : undefined, i < right ? after[i] : undefined, `${path}[${i}]`, list);
    }
  } else if (kind(before) === "object" && kind(after) === "object") {
    for (const key of new Set([...Object.keys(before), ...Object.keys(after)])) {
      changes(Object.hasOwn(before, key) ? before[key] : undefined, Object.hasOwn(after, key) ? after[key] : undefined,
        path ? `${path}.${key}` : key, list);
    }
  } else list.push({ path, before, after });
  return list;
}

function diffView(diff) {
  const view = el("div");
  if (!diff.length) view.append(el("p", "meta", "元の条件と同じ"));
  const display = value => typeof value === "string" ? value || "（空文字）" : JSON.stringify(value, null, 2);
  for (const { path, before, after } of diff) {
    const change = el("div", "change");
    const typeChange = before !== undefined && after !== undefined && kind(before) !== kind(after);
    change.append(el("div", "path", typeChange ? `${path}　${kind(before)} から ${kind(after)}` : path));
    if (before !== undefined) change.append(el("p", "before", "− " + display(before)));
    if (after !== undefined) change.append(el("p", "after", "＋ " + display(after)));
    view.append(change);
  }
  return view;
}

function valid() {
  const invalid = editor.querySelector(":invalid");
  if (!invalid) return true;
  for (let parent = invalid.parentElement; parent !== editor; parent = parent.parentElement) {
    if (parent.tagName === "DETAILS") parent.open = true;
  }
  invalid.reportValidity();
  return false;
}

function select(key) {
  if (!valid()) return;
  selected = key;
  comparing = false;
  editor.scrollTop = 0;
  render();
  fields.scrollTop = editor.previousElementSibling.offsetTop;
}

function markChanges() {
  const diff = changes(original, draft);
  $("changes").textContent = comparing ? "全文に戻る" : `差分 ${diff.length}`;
  $("changes").setAttribute("aria-pressed", String(comparing));
  $("document").hidden = comparing;
  $("diff").hidden = !comparing;
  if (comparing) $("diff").replaceChildren(diffView(diff));
  $("context").querySelector("h2").textContent = comparing ? "元の条件との差分" : "コンテキスト";
  const input = JSON.stringify(draft.input);
  $("instructions").textContent = draft.instructions;
  $("input").textContent = JSON.stringify(draft.input, null, 2);
  $("size").textContent = comparing ? `${diff.length} 件` : `${(draft.instructions.length + input.length).toLocaleString()} 文字`;
  for (const node of fields.querySelectorAll("[data-key]")) {
    const key = node.dataset.key;
    node.classList.toggle("changed", !Object.hasOwn(original.input, key) || !equal(original.input[key], draft.input[key]));
  }
  fields.firstElementChild.classList.toggle("changed", original.instructions !== draft.instructions);
}

function render() {
  const top = editor.scrollTop;
  const scroll = fields.scrollTop;
  const open = new Map([...editor.querySelectorAll("details")].map(d => [d.dataset.path, d.open]));
  editor.hidden = false;
  fields.replaceChildren();
  const item = (key, text) => {
    const node = button(text, () => {
      if (key !== selected) return select(key);
      if (!valid()) return;
      editor.hidden = !editor.hidden;
      node.setAttribute("aria-expanded", String(!editor.hidden));
    }, "section-toggle");
    node.setAttribute("aria-expanded", String(key === selected));
    if (key !== null) {
      node.dataset.key = key;
      if (Array.isArray(draft.input[key])) node.append(el("span", "meta", draft.input[key].length));
    }
    fields.append(node);
    if (key === selected) fields.append(editor);
  };
  item(null, "指示文");
  for (const key of Object.keys(draft.input)) item(key, labels.get(key) ?? key);
  markChanges();
  const heading = el("div", "heading");
  editor.replaceChildren(heading);
  if (selected === null) {
    editor.replaceChildren(field(draft, "instructions", "instructions"));
  } else {
    heading.append(el("span", "path", selected));
    const tools = el("div", "tools");
    tools.append(settings(draft.input, selected, selected));
    heading.append(tools);
    const value = draft.input[selected];
    editor.append(container(value) ? group(value, selected) : field(draft.input, selected, selected));
  }
  for (const details of editor.querySelectorAll("details")) {
    if (open.has(details.dataset.path)) details.open = open.get(details.dataset.path);
  }
  fields.scrollTop = scroll;
  editor.scrollTop = top;
}

function field(parent, key, path) {
  const value = parent[key];
  if (value === null) return el("span", "path", "null");
  const node = el(typeof value === "string" ? "textarea" : "input");
  node.setAttribute("aria-label", path);
  if (typeof value === "boolean") {
    node.type = "checkbox";
    node.checked = value;
  } else {
    if (typeof value === "number") {
      node.type = "number";
      node.step = "any";
      node.required = true;
    } else {
      node.rows = 2;
      if (parent === draft) node.className = "instructions";
    }
    node.value = value;
  }
  node.oninput = () => {
    if (!node.validity.valid) return;
    parent[key] = node.type === "checkbox" ? node.checked : node.type === "number" ? node.valueAsNumber : node.value;
    markChanges();
  };
  return node;
}

function settings(parent, key, path) {
  return button("•••", () => configure(parent, key), "icon", `${path} の設定`);
}

function group(parent, path) {
  const array = Array.isArray(parent);
  const box = el("div");
  for (const [name, value] of Object.entries(parent)) {
    const key = array ? Number(name) : name;
    const child = array ? `${path}[${key}]` : `${path}.${name}`;
    const row = el("div", "row");
    const content = el("div", "value");
    const tools = el("div", "tools");
    if (array) row.append(el("span", "index", key + 1));
    if (container(value)) {
      const details = el("details");
      details.dataset.path = child;
      details.open = path === "messages" || path === "desires";
      row.classList.add("complex");
      const title = () => typeof value.text === "string" && value.text ? value.text.slice(0, 40) : `項目 ${key + 1}`;
      const summary = el("summary", "", array ? title() : name);
      if (array && !Array.isArray(value)) details.oninput = () => { summary.textContent = title(); };
      if (Array.isArray(value)) summary.append(el("span", "meta", `　${value.length} 件`));
      const nested = group(value, child);
      nested.className = "nested";
      details.append(summary, nested);
      content.append(details);
    } else {
      if (!array) content.append(el("div", "label", name));
      content.append(field(parent, key, child));
    }
    if (array) {
      for (const [step, icon, label] of [[-1, "↑", "上へ"], [1, "↓", "下へ"]]) {
        const target = key + step;
        const move = button(icon, () => {
          if (!valid()) return;
          [parent[key], parent[target]] = [parent[target], parent[key]];
          render();
        }, "icon", `${child} を${label}`);
        move.disabled = target < 0 || target >= parent.length;
        tools.append(move);
      }
      tools.append(button("×", () => {
        if (!valid()) return;
        parent.splice(key, 1);
        render();
      }, "icon delete", `${child} を削除`));
    }
    tools.append(settings(parent, key, child));
    row.append(content, tools);
    box.append(row);
  }
  box.append(button("＋ 追加", () => {
    if (array && parent.length && parent.every(item => typeof item === "string")) {
      if (!valid()) return;
      parent.push("");
      render();
      const label = `${path}[${parent.length - 1}]`;
      editor.querySelector(`textarea[aria-label="${CSS.escape(label)}"]`).focus();
    } else configure(parent);
  }, "add", `${path} に追加`));
  return box;
}

// キー・型の変更は確定時だけ反映する。オブジェクトのキーは __proto__ も通常の値として扱う。
function configure(parent, key) {
  if (!valid()) return;
  const adding = key === undefined;
  const array = Array.isArray(parent);
  const root = parent === draft.input;
  const type = adding ? kind(array && parent.length ? parent[0] : "") : kind(parent[key]);
  $("operation").textContent = adding ? "項目を追加" : "項目の設定";
  $("key-label").hidden = array;
  $("key").disabled = array;
  $("key").required = !array;
  $("key").value = adding ? "" : key;
  $("key").setCustomValidity("");
  $("key").oninput = () => $("key").setCustomValidity("");
  $("kind").value = type;
  $("apply").textContent = adding ? "追加" : "適用";
  $("warning").hidden = true;
  $("kind").onchange = () => { $("warning").hidden = adding || type === $("kind").value; };
  $("copy").hidden = adding || !array;
  $("copy").onclick = () => {
    parent.splice(key + 1, 0, structuredClone(parent[key]));
    dialog.close();
    render();
  };
  $("remove").hidden = adding || array;
  $("remove").onclick = () => {
    delete parent[key];
    dialog.close();
    if (root && selected === key) selected = null;
    render();
  };
  dialog.querySelector("form").onsubmit = event => {
    event.preventDefault();
    const next = array ? (adding ? parent.length : key) : $("key").value;
    if (next !== key && Object.hasOwn(parent, next)) {
      $("key").setCustomValidity("同じ名前の項目があるよ");
      $("key").reportValidity();
      return;
    }
    const empty = { object: {}, array: [], string: "", boolean: false, number: 0, null: null };
    const value = !adding && type === $("kind").value ? parent[key] : empty[$("kind").value];
    if (!adding && key !== next) delete parent[key];
    Object.defineProperty(parent, next, { value, writable: true, configurable: true, enumerable: true });
    dialog.close();
    if (root) select(next);
    else render();
  };
  dialog.showModal();
}

function resultCard(title, call, edit) {
  const card = el("article");
  const heading = el("div", "line");
  heading.append(el("h3", "", title), el("span", "badge", call.name));
  const args = call.arguments;
  const text = call.name === "wait_for_input" ? "入力を待つ" : call.name === "end_activity" ? "活動を終える"
    : call.name === "browse_page" ? `ページを読む　${args.url}` : call.name === "reflect" ? `考えをまとめる　${JSON.stringify(args)}` : call.name === "recall" ? `思い出す　${args.query}` : args.uri ? `${call.name}　${JSON.stringify(args)}` : args.text;
  card.append(heading, el("div", "meta", `${edit.model} · 推論 ${edit.reasoningEffort ?? "未指定"}`), el("p", "answer", text));
  if (edit !== original) {
    const diff = changes(original, edit);
    const details = el("details");
    details.append(el("summary", "meta", `元の条件との差分　${diff.length} 件`), diffView(diff));
    card.append(details);
  }
  card.append(button(edit === original ? "元の条件に戻す" : "この条件で編集", () => {
    restore(edit);
    editor.replaceChildren();
    select(selected !== null && Object.hasOwn(draft.input, selected) ? selected : null);
    if (matchMedia("(max-width: 900px)").matches) window.scrollTo(0, 0);
  }));
  return card;
}

$("cancel").onclick = () => dialog.close();
function restore(edit) {
  draft = structuredClone(edit);
  $("model").value = edit.model;
  if ($("model").selectedIndex < 0) $("model").value = "";
  $("effort").value = edit.reasoningEffort ?? "";
  if ($("effort").selectedIndex < 0) throw new Error(`未対応の推論設定 ${edit.reasoningEffort}`);
}

$("add").onclick = () => configure(draft.input);
$("model").onchange = () => {
  draft.model = $("model").value;
  markChanges();
};
$("effort").onchange = () => {
  draft.reasoningEffort = $("effort").value || null;
  markChanges();
};
$("changes").onclick = () => {
  if (!valid()) return;
  comparing = !comparing;
  markChanges();
  if (matchMedia("(max-width: 900px)").matches) $("context").scrollIntoView();
};
$("run").onclick = async () => {
  if (!valid() || !$("model").reportValidity()) return;
  const edit = structuredClone(draft);
  $("error").hidden = true;
  $("run").disabled = true;
  $("run").textContent = "生成中…";
  try {
    const call = await request(endpoint + "/preview", {
      method: "POST", headers: { "Content-Type": "application/json" }, body: JSON.stringify(edit),
    });
    const card = resultCard(`試行 ${++trials}`, call, edit);
    $("trials").prepend(card);
    $("count").textContent = `試行 ${trials} 件`;
    $("results").scrollTop = 0;
    if (matchMedia("(max-width: 900px)").matches) card.scrollIntoView({ block: "center" });
  } catch (error) {
    fail(error);
  } finally {
    $("run").disabled = false;
    $("run").textContent = "▶　生成する";
  }
};

// 会話履歴は古い順で返る。同じ時刻の境界では、既に表示した入力も含めて読み飛ばす。
let before = null;
let skipAt = 0;
async function loadPast() {
  const more = $("more");
  more.disabled = true;
  more.textContent = "読み込み中…";
  $("error").hidden = true;
  try {
    const limit = 50;
    const params = new URLSearchParams({ view: "messages", limit });
    if (before !== null) {
      params.set("before", before);
      params.set("skipAt", skipAt);
    }
    const { entries } = await request(`/history?${params}`);
    if (entries.length) {
      const boundary = entries[0].at;
      skipAt = (boundary === before ? skipAt : 0) + entries.filter(entry => entry.at === boundary).length;
      before = boundary;
    }
    for (const entry of entries.reverse()) {
      if (entry.type !== "execution" || entry.status !== "completed" || entry.call?.name !== "emit_message" || !entry.output) continue;
      const link = el("a");
      link.href = `#reply/${entry.id}`;
      const heading = el("div", "line");
      heading.append(el("time", "meta", new Date(entry.at).toLocaleString("ja-JP")), el("span", "", "返答を試す"));
      link.append(heading, el("p", "", entry.output));
      $("past-list").append(link);
    }
    more.hidden = entries.length < limit;
    if (!$("past-list").childElementCount) {
      $("source").textContent = more.hidden ? "まだ返答がないよ" : "さらに前の履歴を読み込んでね";
    } else $("source").textContent = `返答 ${$("past-list").childElementCount} 件`;
    more.textContent = "さらに読み込む";
  } catch (error) {
    more.textContent = "再読み込み";
    fail(error);
  } finally {
    more.disabled = false;
  }
}

async function load() {
  if (!id) {
    $("past").hidden = false;
    $("source").textContent = "会話履歴を読み込み中…";
    $("more").onclick = loadPast;
    await loadPast();
    return;
  }
  $("choose").hidden = false;
  const match = id.match(/^(reply\/)?([0-9a-f-]{36})$/);
  if (!match) throw new Error("返答のリンクを確認してね");
  const [, reply, recordId] = match;
  let generationId = recordId;
  if (reply) {
    // 実行 ID は発話ツールの記録の ID。時刻や本文が同じ返答も、記録の参照で区別する。
    const tool = await request(`/internal-events/${recordId}`);
    if (tool.kind !== "tool" || tool.id !== recordId || tool.request?.name !== "emit_message" || tool.status !== "completed" ||
        tool.executionId !== recordId || !/^[0-9a-f-]{36}$/.test(tool.generationId)) {
      throw new Error("この発話の生成記録を特定できないよ");
    }
    generationId = tool.generationId;
  }
  endpoint = `/internal-events/${generationId}`;
  const trace = await request(endpoint);
  if (trace.kind !== "generation" || trace.status !== "completed" || trace.id !== generationId ||
      (reply && (trace.executionId !== recordId || trace.result?.name !== "emit_message"))) {
    throw new Error("この返答に対応する生成記録がないよ");
  }
  const { model, instructions, input } = trace.request;
  const images = trace.context.imageIds;
  if (Array.isArray(input) && !images?.length) throw new Error("この記録から生成時の画像を復元できないよ");
  const data = JSON.parse(Array.isArray(input) ? input[0].content[0].text : input);
  if (kind(data) !== "object" || typeof instructions !== "string") throw new Error("入力形式を読み取れなかったよ");
  if (typeof model !== "string" || !model) throw new Error("生成モデルの記録がないよ");
  original = { instructions, input: data, model, reasoningEffort: trace.request.reasoning?.effort ?? null };
  images?.forEach((imageId, i) => {
    const image = el("img");
    image.alt = `画像 ${i + 1}`;
    image.onerror = () => fail(new Error(`画像 ${i + 1} を読み込めないよ`));
    if (!/^[0-9a-f]{64}$/.test(imageId)) throw new Error("画像 ID が不正だよ");
    image.src = `/media/${imageId}`;
    $("images").append(image);
  });
  restore(original);
  $("source").textContent = `${new Date(trace.at).toLocaleString("ja-JP")}　·　${model}${images ? `　·　元の画像 ${images.length} 枚を使用` : ""}`;
  $("original").append(resultCard("元の結果", trace.result, original));
  document.querySelector("main").hidden = false;
  selected = Object.hasOwn(data, "beliefs") ? "beliefs" : null;
  render();
  $("actions").hidden = false;
  $("model").disabled = true;
  try {
    const available = await request("/playground/models");
    if (!available.length) throw new Error("試行に使えるモデルがないよ");
    if (!available.includes(model)) {
      const placeholder = new Option("モデルを選択", "");
      placeholder.disabled = true;
      $("model").append(placeholder);
    }
    for (const name of available) $("model").append(new Option(name, name));
    $("model").value = available.includes(model) ? model : "";
    $("model").disabled = false;
    $("run").disabled = false;
  } catch (error) {
    fail(error);
  }
}

window.addEventListener("hashchange", () => location.reload());
load().catch(error => {
  $("source").textContent = "読み込み失敗";
  fail(error);
});
