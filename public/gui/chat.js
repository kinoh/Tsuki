const $ = (id) => document.getElementById(id);
const rowsElement = $("rows");
const historyElement = $("history");
const form = document.querySelector("form");
const draft = $("draft");
const button = form.querySelector("button[type=submit]");
const errorText = $("error");
const statusText = $("connection");
const reconnect = $("reconnect");
const showInternal = $("show-internal");
const attachments = $("attachments");

/** 画像の上限。サーバーの契約と同じ値 */
const IMAGE_LIMITS = { maxImages: 4, maxBytes: 4 * 1024 * 1024, maxEdge: 2048 };
const INTERNAL_KEY = "tsuki:show-internal";
const PAGE = 20;

let connected = false;
let sending = false;
let messages = new Map();
let pageLimit = PAGE;
let pages;
const internal = new Map();
/** 発話の実行 ID ごとの本文の要素。届いた文字を追記する */
const replies = new Map();
/** 添付待ちの画像 */
let pending = [];

showInternal.checked = localStorage.getItem(INTERNAL_KEY) === "1";

function updateButton() {
  button.disabled = !connected || sending || (!draft.value.trim() && !pending.length);
}
function nearBottom() {
  return historyElement.scrollHeight - historyElement.scrollTop - historyElement.clientHeight < 40;
}
function showError(message, source = "") {
  errorText.dataset.source = source;
  errorText.textContent = message;
  errorText.hidden = false;
}

function entryKey(entry) {
  return entry.type === "execution" ? `execution:${entry.id}` : `user_input:${entry.at}:${JSON.stringify([entry.text, entry.images])}`;
}

function historyRow(entry) {
  const user = entry.type === "user_input";
  const row = document.createElement("div");
  row.className = user ? "message user" : "message";
  const text = document.createElement("div");
  text.textContent = user ? entry.text : entry.output;
  row.append(text);
  if (user && entry.images) {
    const images = document.createElement("div");
    images.className = "thumbs";
    for (const id of entry.images) {
      const image = document.createElement("img");
      image.src = `/media/${id}`;
      image.alt = "見せた画像";
      image.loading = "lazy";
      images.append(image);
    }
    row.append(images);
  }
  text.hidden = !text.textContent;
  if (!user) {
    replies.set(entry.id, text);
    if (entry.status === "completed") {
      const link = document.createElement("a");
      link.className = "link preview";
      link.href = `/playground#reply/${entry.id}`;
      link.textContent = "返答を試す";
      row.append(link);
    }
  }
  return row;
}

const KIND_NAMES = { evaluation: "判断", generation: "生成", tool: "ツール" };
function internalRow(record) {
  const details = document.createElement("details");
  details.className = `message internal ${record.status}`;
  const summary = document.createElement("summary");
  const decision = record.decision ? `　→ ${record.decision.decision.action}` : record.waiting ? "　→ 待機" : "";
  summary.textContent = `${KIND_NAMES[record.kind]}${record.tool ? `（${record.tool}）` : ""}　${record.title}　${record.status}${decision}${record.error ? `　${record.error}` : ""}`;
  const body = document.createElement("pre");
  details.append(summary);
  if (record.kind === "generation" && record.status === "completed") {
    const link = document.createElement("a");
    link.className = "link";
    link.href = `/playground#${record.id}`;
    link.textContent = "返答を試す";
    details.append(link);
  }
  details.append(body);
  details.addEventListener("toggle", async () => {
    if (!details.open || body.dataset.revision === String(record.revision)) return;
    body.textContent = "読込中…";
    try {
      const response = await fetch(`/internal-events/${encodeURIComponent(record.id)}`);
      if (!response.ok) throw new Error(`HTTP ${response.status}`);
      body.textContent = JSON.stringify(await response.json(), null, 2);
      body.dataset.revision = String(record.revision);
    } catch (error) {
      body.textContent = `取得できなかった（${error.message}）`;
      clientLog.log("error", "internal", "trace request failed", { id: record.id, error });
    }
  });
  return details;
}

function render({ prepend = false, latest = false } = {}) {
  const stick = latest || (!prepend && nearBottom());
  const first = rowsElement.firstElementChild;
  const firstTop = first?.getBoundingClientRect().top;
  const items = [];
  for (const [key, entry] of messages) {
    if (entry.type === "user_input" || entry.output) {
      items.push({ key, at: entry.at, order: 0, build: () => historyRow(entry) });
    }
  }
  if (showInternal.checked) {
    for (const record of internal.values()) {
      items.push({ key: `internal:${record.id}`, at: record.at, order: 1, build: () => internalRow(record) });
    }
  }
  items.sort((a, b) => a.at.localeCompare(b.at) || a.order - b.order);
  // 上を読んでいる間に新着が届いても、読んでいた履歴を表示範囲に残す。
  if (!stick && first) {
    const index = items.findIndex((item) => item.key === first.dataset.key);
    if (index >= 0) pageLimit = Math.max(pageLimit, items.length - index);
  }
  const existing = new Map();
  if (prepend) {
    for (const row of rowsElement.children) existing.set(row.dataset.key, row);
  } else {
    replies.clear();
  }
  let anchor;
  const rows = items.slice(-pageLimit).map((item) => {
    const row = existing.get(item.key) ?? item.build();
    row.dataset.key = item.key;
    if (item.key === first?.dataset.key) anchor = row;
    return row;
  });
  rowsElement.replaceChildren(...rows);
  if (stick) historyElement.scrollTop = historyElement.scrollHeight;
  else if (anchor) historyElement.scrollTop += anchor.getBoundingClientRect().top - firstTop;
}

function disconnected() {
  connected = false;
  statusText.textContent = "切断";
  reconnect.hidden = false;
  updateButton();
}

function receive(event) {
  if (event.type === "internal_session") {
    internal.clear();
  } else if (event.type === "snapshot") {
    if (!connected) {
      messages.clear();
      pageLimit = PAGE;
      pages = { before: null, skipAt: 0, loading: false, exhausted: false, requestedAtTop: false };
    }
    for (const entry of event.snapshot.history) {
      if (entry.type === "user_input" || entry.call?.name === "emit_message") messages.set(entryKey(entry), entry);
    }
    render({ latest: !connected });
    if (!connected) {
      connected = true;
      void loadPage(false);
      statusText.textContent = "";
      reconnect.hidden = true;
      updateButton();
      reportPresence();
      void registerPush(nativePushToken());
    }
  } else if (event.type === "delta") {
    const text = replies.get(event.executionId);
    const entry = messages.get(`execution:${event.executionId}`);
    if (!entry) return;
    const firstDelta = !entry.output;
    entry.output += event.delta;
    if (!text) {
      if (firstDelta) render();
      return;
    }
    const stick = nearBottom();
    text.append(event.delta);
    if (stick) historyElement.scrollTop = historyElement.scrollHeight;
  } else if (event.type === "internal") {
    const previous = internal.get(event.record.id);
    if (previous && previous.revision >= event.record.revision) return;
    internal.set(event.record.id, event.record);
    if (showInternal.checked) render();
  }
}

async function loadPage(prepend) {
  const current = pages;
  if (!connected) return;
  if (current.loading) {
    if (prepend && current.before === null) current.requestedAtTop = true;
    return;
  }
  if (current.exhausted && (!prepend || rowsElement.childElementCount < pageLimit)) return;
  current.loading = true;
  try {
    if (!current.exhausted) {
      const params = new URLSearchParams({ view: "messages", limit: String(PAGE) });
      if (current.before !== null) {
        params.set("before", current.before);
        params.set("skipAt", String(current.skipAt));
      }
      const response = await fetch(`/history?${params}`);
      if (!response.ok) throw new Error(`HTTP ${response.status}`);
      const { entries } = await response.json();
      if (pages !== current) return;
      // 同時刻の発言もジャーナルの順番で並べ、重なる発言には配信中の本文を使う。
      const older = new Map();
      for (const entry of entries) {
        const key = entryKey(entry);
        if (!messages.has(key)) older.set(key, entry);
      }
      if (older.size) messages = new Map([...older, ...messages]);
      if (entries.length) {
        const boundary = entries[0].at;
        current.skipAt = (boundary === current.before ? current.skipAt : 0) + entries.filter((entry) => entry.at === boundary).length;
        current.before = boundary;
      }
      current.exhausted = entries.length < PAGE;
      clientLog.log("info", "history", "message history loaded", { count: entries.length, exhausted: current.exhausted });
    }
    if (errorText.dataset.source === "history") errorText.hidden = true;
    if (prepend) pageLimit += PAGE;
    render({ prepend });
  } catch (error) {
    if (pages !== current) return;
    current.requestedAtTop = false;
    showError(`前の会話を読めなかった（${error.message}）`, "history");
    clientLog.log("error", "history", "message history request failed", { error });
  } finally {
    current.loading = false;
    if (pages === current && current.requestedAtTop) {
      current.requestedAtTop = false;
      readAtTop();
    }
  }
}

function readAtTop() {
  if (historyElement.scrollTop <= 0) void loadPage(true);
}

// 画面が見えているかをサーバーへ伝える。見ている画面が無いときだけ通知が届く。
function reportPresence() {
  if (!connected) return;
  const visible = document.visibilityState === "visible";
  command("presence", { visible }).catch((error) => clientLog.log("warn", "presence", "presence was not accepted", { visible, error }));
}

// Android アプリは通知の登録トークンを window.TsukiNative で渡す。
async function registerPush(token) {
  if (!connected || !token) return;
  try {
    await command("register_push", { token });
    clientLog.log("info", "push", "device registered for notifications");
  } catch (error) {
    clientLog.log("error", "push", "device registration failed", { error });
  }
}
function nativePushToken() {
  try {
    return window.TsukiNative?.pushToken() || "";
  } catch (error) {
    clientLog.log("error", "push", "native push token is unavailable", { error });
    return "";
  }
}

/** 縮小して再エンコードする。位置情報などのメタデータは残らない */
async function prepareImage(file) {
  const bitmap = await createImageBitmap(file);
  const scale = Math.min(1, IMAGE_LIMITS.maxEdge / Math.max(bitmap.width, bitmap.height));
  const canvas = document.createElement("canvas");
  canvas.width = Math.max(1, Math.round(bitmap.width * scale));
  canvas.height = Math.max(1, Math.round(bitmap.height * scale));
  canvas.getContext("2d").drawImage(bitmap, 0, 0, canvas.width, canvas.height);
  bitmap.close();
  for (const quality of [0.85, 0.7, 0.55, 0.4]) {
    const blob = await new Promise((resolve) => canvas.toBlob(resolve, "image/jpeg", quality));
    if (!blob) throw new Error("画像を変換できなかった");
    if (blob.size > IMAGE_LIMITS.maxBytes) continue;
    const data = await new Promise((resolve, reject) => {
      const reader = new FileReader();
      reader.onload = () => resolve(String(reader.result).split(",", 2)[1]);
      reader.onerror = () => reject(reader.error);
      reader.readAsDataURL(blob);
    });
    return { mimeType: "image/jpeg", data, url: URL.createObjectURL(blob), bytes: blob.size, width: canvas.width, height: canvas.height };
  }
  throw new Error("画像が大きすぎる");
}

async function addImages(files) {
  const images = [...files].filter((file) => file.type.startsWith("image/"));
  if (!images.length) return;
  errorText.hidden = true;
  for (const file of images) {
    if (pending.length >= IMAGE_LIMITS.maxImages) {
      showError(`画像は ${IMAGE_LIMITS.maxImages} 枚まで`);
      break;
    }
    try {
      const prepared = await prepareImage(file);
      pending.push(prepared);
      clientLog.log("info", "image", "image prepared", { type: file.type, originalBytes: file.size, bytes: prepared.bytes, width: prepared.width, height: prepared.height });
    } catch (error) {
      showError(`画像を添付できなかった（${error.message}）`);
      clientLog.log("error", "image", "image preparation failed", { type: file.type, bytes: file.size, error });
    }
  }
  renderAttachments();
}

function renderAttachments() {
  attachments.hidden = !pending.length;
  attachments.replaceChildren(...pending.map((image, index) => {
    const item = document.createElement("div");
    item.className = "attachment";
    const preview = document.createElement("img");
    preview.src = image.url;
    preview.alt = `添付する画像 ${index + 1}`;
    const remove = document.createElement("button");
    remove.type = "button";
    remove.textContent = "×";
    remove.setAttribute("aria-label", `画像 ${index + 1} を外す`);
    remove.addEventListener("click", () => {
      URL.revokeObjectURL(image.url);
      pending.splice(index, 1);
      renderAttachments();
    });
    item.append(preview, remove);
    return item;
  }));
  updateButton();
}

const command = connectRealtime({ onEvent: receive, onDisconnect: disconnected });

document.addEventListener("visibilitychange", reportPresence);
window.addEventListener("tsuki-push-token", (event) => void registerPush(event.detail));
showInternal.addEventListener("change", () => {
  localStorage.setItem(INTERNAL_KEY, showInternal.checked ? "1" : "0");
  render();
});
historyElement.addEventListener("scroll", readAtTop);
// 履歴が画面に収まる場合も、上へ戻る操作で続きを読める。
historyElement.addEventListener("wheel", (event) => {
  if (event.deltaY < 0) readAtTop();
}, { passive: true });
let touchY;
historyElement.addEventListener("touchstart", (event) => { touchY = event.touches[0].clientY; }, { passive: true });
historyElement.addEventListener("touchmove", (event) => {
  if (event.touches[0].clientY > touchY) readAtTop();
  touchY = event.touches[0].clientY;
}, { passive: true });
historyElement.addEventListener("keydown", (event) => {
  if (["ArrowUp", "PageUp", "Home"].includes(event.key)) readAtTop();
});
$("images").addEventListener("change", (event) => {
  void addImages(event.target.files);
  event.target.value = "";
});
draft.addEventListener("paste", (event) => {
  const files = [...(event.clipboardData?.files ?? [])];
  if (files.some((file) => file.type.startsWith("image/"))) {
    event.preventDefault();
    void addImages(files);
  }
});
form.addEventListener("dragover", (event) => event.preventDefault());
form.addEventListener("drop", (event) => {
  event.preventDefault();
  void addImages(event.dataTransfer?.files ?? []);
});
draft.addEventListener("input", updateButton);
draft.addEventListener("keydown", (event) => {
  if (event.key === "Enter" && !event.shiftKey && !event.isComposing && event.keyCode !== 229) {
    event.preventDefault();
    form.requestSubmit();
  }
});
form.addEventListener("submit", async (event) => {
  event.preventDefault();
  if (button.disabled) return;
  const original = draft.value;
  const images = pending;
  sending = true;
  updateButton();
  errorText.hidden = true;
  try {
    await command("input", {
      ...(original.trim() ? { text: original.trim() } : {}),
      ...(images.length ? { images: images.map(({ mimeType, data }) => ({ mimeType, data })) } : {}),
    });
    if (draft.value === original) draft.value = "";
    if (pending === images) {
      for (const image of images) URL.revokeObjectURL(image.url);
      pending = [];
      renderAttachments();
    }
  } catch (error) {
    showError(`送信できなかった（${error.message}）`);
  } finally {
    sending = false;
    updateButton();
  }
});

// 端末ログの表示。検索は正規表現として扱い、不正な式なら文字列として探す。
const logs = $("logs");
const LEVELS = { info: 1, warn: 2, error: 3 };
function renderLogs() {
  if (logs.hidden) return;
  const filter = $("log-filter").value;
  const minimum = LEVELS[$("log-level").value] ?? 0;
  let match = (text) => text.includes(filter);
  $("log-status").textContent = "";
  if (filter) {
    try {
      const pattern = new RegExp(filter, "i");
      match = (text) => pattern.test(text);
    } catch {
      $("log-status").textContent = "正規表現として読めないため、文字列として検索している";
    }
  }
  const entries = clientLog.entries().filter((entry) => (LEVELS[entry.level] ?? 0) >= minimum && match(clientLog.format(entry)));
  $("log-list").replaceChildren(...entries.toReversed().map((entry) => {
    const item = document.createElement("li");
    item.className = `log ${entry.level}`;
    item.textContent = clientLog.format(entry);
    return item;
  }));
  if (!$("log-status").textContent) $("log-status").textContent = `${entries.length} 件`;
}
$("open-logs").addEventListener("click", () => {
  logs.hidden = !logs.hidden;
  $("open-logs").setAttribute("aria-expanded", String(!logs.hidden));
  renderLogs();
});
$("log-filter").addEventListener("input", renderLogs);
$("log-level").addEventListener("change", renderLogs);
$("clear-logs").addEventListener("click", () => clientLog.clear());
$("copy-logs").addEventListener("click", async () => {
  const text = [...$("log-list").children].map((item) => item.textContent).join("\n");
  try {
    await navigator.clipboard.writeText(text);
    $("log-status").textContent = "コピーした";
  } catch (error) {
    $("log-status").textContent = `コピーできなかった（${error.message}）`;
  }
});
clientLog.subscribe(renderLogs);
window.addEventListener("error", (event) => clientLog.log("error", "page", event.message, { source: event.filename, line: event.lineno }));
window.addEventListener("unhandledrejection", (event) => clientLog.log("error", "page", "unhandled rejection", { reason: String(event.reason) }));
