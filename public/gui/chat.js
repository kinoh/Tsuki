const historyList = document.querySelector("#history");
const form = document.querySelector("form");
const draft = document.querySelector("#draft");
const button = form.querySelector("button");
const errorText = document.querySelector("#error");
const statusText = document.querySelector("#connection");
const reconnect = document.querySelector("#reconnect");
const replies = new Map();
let connected = false;
let sending = false;

function updateButton() {
  button.disabled = !connected || sending || !draft.value.trim();
}
function nearBottom() {
  return historyList.scrollHeight - historyList.scrollTop - historyList.clientHeight < 40;
}

const events = new EventSource("/events");
events.onerror = () => {
  connected = false;
  statusText.textContent = "切断";
  reconnect.hidden = false;
  updateButton();
};
events.onmessage = ({ data }) => {
  const event = JSON.parse(data);
  if (event.type === "snapshot") {
    const stick = nearBottom();
    replies.clear();
    const rows = [];
    for (const entry of event.snapshot.history) {
      const user = entry.type === "user_input";
      if (!user && entry.call?.name !== "emit_message") continue;
      const row = document.createElement("div");
      row.className = user ? "message user" : "message";
      row.textContent = user ? entry.text : entry.output;
      row.hidden = !row.textContent;
      if (!user) replies.set(entry.id, row);
      rows.push(row);
    }
    historyList.replaceChildren(...rows);
    if (stick) historyList.scrollTop = historyList.scrollHeight;
    connected = true;
    statusText.textContent = "";
    reconnect.hidden = true;
    updateButton();
  } else if (event.type === "delta") {
    const row = replies.get(event.executionId);
    if (!row) return;
    const stick = nearBottom();
    row.hidden = false;
    row.append(event.delta);
    if (stick) historyList.scrollTop = historyList.scrollHeight;
  }
};
draft.addEventListener("input", updateButton);
draft.addEventListener("keydown", event => {
  if (event.key === "Enter" && !event.shiftKey && !event.isComposing && event.keyCode !== 229) {
    event.preventDefault();
    form.requestSubmit();
  }
});
form.addEventListener("submit", async event => {
  event.preventDefault();
  if (button.disabled) return;
  const original = draft.value;
  sending = true;
  updateButton();
  errorText.hidden = true;
  try {
    const response = await fetch("/input", {
      method: "POST", headers: { "content-type": "application/json" },
      body: JSON.stringify({ text: original.trim() }),
    });
    if (response.status !== 204) {
      if (response.status === 401) reconnect.hidden = false;
      throw new Error(`HTTP ${response.status}`);
    }
    if (draft.value === original) draft.value = "";
  } catch (error) {
    errorText.textContent = `送信できなかった（${error.message}）`;
    errorText.hidden = false;
  } finally {
    sending = false;
    updateButton();
  }
});
