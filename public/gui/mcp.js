// 接続する MCP サーバーと、ツキに見せる・変化を知らせるリソースを選ぶ。操作のたびに保存する。
{
  const $ = (id) => document.getElementById(id);
  const el = (tag, props = {}, ...children) => {
    const element = Object.assign(document.createElement(tag), props);
    element.append(...children);
    return element;
  };
  const INTERVALS = [[null, "しない"], [300, "5 分ごと"], [900, "15 分ごと"], [3600, "1 時間ごと"], [21600, "6 時間ごと"], [86400, "1 日ごと"]];
  let servers = [];

  async function request(options) {
    $("mcp-fields").disabled = true;
    $("mcp-error").textContent = "";
    try {
      const response = await fetch("/mcp/servers", options);
      const body = await response.json();
      if (!response.ok) throw new Error(body.error);
      servers = body;
      return true;
    } catch (error) {
      $("mcp-error").textContent = error.message;
      return false;
    } finally {
      $("mcp-fields").disabled = false;
      render();
    }
  }

  /** 選んでいないリソースは設定に残さない */
  const save = (next) => request({
    method: "PUT", headers: { "content-type": "application/json" },
    body: JSON.stringify(next.map(({ id, url, resources }) => ({
      id, url, resources: resources.filter((r) => r.visible || r.eventIntervalSeconds !== null)
        .map(({ uri, name, visible, eventIntervalSeconds }) => ({ uri, name, visible, eventIntervalSeconds })),
    }))),
  });

  function change(uri, fields) {
    return save(servers.map((server) => ({ ...server, resources: server.resources.map((r) => r.uri === uri ? { ...r, ...fields } : r) })));
  }

  function resourceRow(resource) {
    const visible = el("input", { type: "checkbox", checked: resource.visible, ariaLabel: `${resource.name} をツキに見せる` });
    visible.addEventListener("change", () => change(resource.uri, { visible: visible.checked }));
    const interval = el("select", { ariaLabel: `${resource.name} の変化を知らせる` });
    const current = resource.eventIntervalSeconds;
    const choices = INTERVALS.some(([seconds]) => seconds === current) ? INTERVALS : [...INTERVALS, [current, `${current} 秒ごと`]];
    interval.append(...choices.map(([seconds, label]) => el("option", { value: seconds ?? "", textContent: label, selected: seconds === current })));
    interval.addEventListener("change", () => change(resource.uri, { eventIntervalSeconds: interval.value ? Number(interval.value) : null }));
    const name = el("td", { title: resource.uri }, resource.name);
    if (!resource.available) name.append(el("div", { className: "err", textContent: "サーバーに無い" }));
    return el("tr", {}, name, el("td", {}, visible), el("td", {}, interval));
  }

  function serverSection(server) {
    const disconnect = el("button", { type: "button", textContent: "切断" });
    disconnect.addEventListener("click", () => {
      if (server.resources.some((r) => r.visible || r.eventIntervalSeconds !== null) && !confirm(`${server.id} で選んだリソースの設定も消える`)) return;
      void save(servers.filter((s) => s.id !== server.id));
    });
    const section = el("div", {}, el("header", {}, el("b", { textContent: server.id }), el("span", { className: "meta", textContent: server.url }), disconnect));
    if (server.error) section.append(el("div", { className: "err", textContent: `接続できない（${server.error}）` }));
    if (server.resources.length) {
      section.append(el("table", {},
        el("thead", {}, el("tr", {}, ...["リソース", "ツキに見せる", "変化を知らせる"].map((textContent) => el("th", { textContent })))),
        el("tbody", {}, ...server.resources.map(resourceRow))));
    }
    return section;
  }

  function render() {
    $("mcp-servers").replaceChildren(...servers.map(serverSection));
  }

  $("mcp").addEventListener("toggle", () => { if ($("mcp").open) void request(); });
  $("mcp-add").addEventListener("submit", async (event) => {
    event.preventDefault();
    const form = event.target;
    const { id, url } = Object.fromEntries(new FormData(form));
    if (await save([...servers, { id, url: url.trim(), resources: [] }])) form.reset();
  });
}
