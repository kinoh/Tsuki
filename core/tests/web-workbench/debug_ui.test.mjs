import assert from "node:assert/strict";
import { readFile } from "node:fs/promises";
import { dirname, join } from "node:path";
import test from "node:test";
import { fileURLToPath } from "node:url";
import vm from "node:vm";

const directory = dirname(fileURLToPath(import.meta.url));
const uiPath = join(directory, "../../static/debug_ui.html");
const fixtureDirectory = join(directory, "../fixtures/component-experiments");
const html = await readFile(uiPath, "utf8");
const cognitionInput = JSON.parse(
  await readFile(join(fixtureDirectory, "cognition-input.json"), "utf8"),
);
const decisionInput = JSON.parse(
  await readFile(join(fixtureDirectory, "decision-input.json"), "utf8"),
);
const actionInput = JSON.parse(
  await readFile(join(fixtureDirectory, "action-execution-input.json"), "utf8"),
);

class ClassList {
  #classes = new Set();

  toggle(name, force) {
    const enabled = force === undefined ? !this.#classes.has(name) : force;
    if (enabled) this.#classes.add(name);
    else this.#classes.delete(name);
  }

  has(name) {
    return this.#classes.has(name);
  }
}

class Element {
  constructor(id = "", tagName = "div") {
    this.id = id;
    this.tagName = tagName.toUpperCase();
    this.children = [];
    this.listeners = new Map();
    this.classList = new ClassList();
    this.value = "";
    this.textContent = "";
    this.hidden = false;
    this.disabled = false;
    this.files = [];
  }

  appendChild(child) {
    this.children.push(child);
    return child;
  }

  addEventListener(name, listener) {
    this.listeners.set(name, listener);
  }

  click() {}
  focus() {}
}

function response(body, ok = true) {
  return {
    ok,
    status: ok ? 200 : 400,
    statusText: ok ? "OK" : "Bad Request",
    text: async () => (typeof body === "string" ? body : JSON.stringify(body)),
  };
}

const fixtureConfig = (text) => ({
  adapter: { kind: "fixture", response: { text, usage: null } },
  adapter_invocation_limit: { limit: 1 },
});

const responseApiConfig = (limit) => ({
  adapter: {
    kind: "response_api",
    model: "checked-in-test-model",
    instructions: "checked-in test instructions",
    temperature: null,
    max_output_tokens: null,
    paid_provider_request_limit: limit,
  },
  adapter_invocation_limit: { limit: 1 },
});

function fullConfig({
  decision = fixtureConfig('{"actions":[],"reason":"fixture"}'),
} = {}) {
  return {
    contributors: [
      {
        name: "curiosity",
        context_template: "Context: {{decision_context}}",
        configuration: fixtureConfig("curiosity fixture"),
      },
    ],
    decision,
    action_execution: fixtureConfig("action fixture"),
    paid_provider_request_limit: 0,
  };
}

function template() {
  const input = structuredClone(cognitionInput);
  input.snapshot.latest_input = "";
  input.snapshot.recent_event_history = "";
  return { input, configuration: fullConfig() };
}

function executionDetail(call, id = "execution-1", overrides = {}) {
  return {
    execution: {
      execution_id: id,
      execution_kind: "full_experiment",
      status: "completed",
      finished_at_ms: 1_789_049_072_100,
      ...overrides,
    },
    component_calls: [call],
    call_usage: [
      {
        component_call_id: call.component_call_id,
        total_tokens: null,
        elapsed_ms: null,
      },
    ],
    event_references: [],
    projections: [],
  };
}

async function loadWorkbench(route) {
  const script = html.match(/<script>\s*([\s\S]*?)\s*<\/script>/)?.[1];
  assert.ok(script, "workbench has an inline script");
  const elements = new Map();
  for (const [, id] of html.matchAll(/\bid="([^"]+)"/g))
    elements.set(id, new Element(id));
  const requests = [];
  let exportedBlob;
  const document = {
    createElement: (tagName) => new Element("", tagName),
    getElementById: (id) => {
      const element = elements.get(id);
      assert.ok(element, `missing element ${id}`);
      return element;
    },
  };
  class Blob {
    constructor(parts) {
      this.text = parts.join("");
      exportedBlob = this;
    }
  }
  const context = vm.createContext({
    Array,
    Blob,
    Date,
    JSON,
    Number,
    Object,
    Promise,
    String,
    URLSearchParams,
    console,
    document,
    location: { origin: "https://workbench.example.test" },
    URL: { createObjectURL: () => "blob:test", revokeObjectURL() {} },
    fetch: async (url, options = {}) => {
      requests.push({ url, options });
      return route(url, options);
    },
  });
  vm.runInContext(
    `${script}\nglobalThis.__workbench = { state, refreshExecutions, loadExecution, selectInspection, renderAll, fullRequest, runFull, editSavedWhole, beginNodeEdit, replaySavedNode, runNode, exportNode, importNode };`,
    context,
    { filename: uiPath },
  );
  await new Promise((resolve) => setImmediate(resolve));
  requests.length = 0;
  return {
    element: (id) => document.getElementById(id),
    requests,
    exportedBlob: () => exportedBlob,
    workbench: context.__workbench,
  };
}

function defaultRoute(url) {
  if (url === "/admin/thought-process/experiments/template")
    return response(template());
  if (url === "/admin/executions?limit=100") return response({ items: [] });
  return response({});
}

test("reviewed UI uses connected direct DAG paths and progressive disclosure", () => {
  assert.match(html, /class="dag-paths"/);
  assert.match(html, /M 150 66 C 235 8, 365 8, 445 66/);
  assert.match(html, /M 150 78 C 290 142, 510 142, 630 78/);
  assert.match(html, /完全なスナップショット入力を編集/);
  assert.match(html, /replayNode/);
  assert.doesNotMatch(
    html,
    /thought-process\/run|dry-run-events\/commit|completion-unknown/,
  );
});

test("inspection is read-only and uses the actual page origin", async () => {
  const ui = await loadWorkbench(defaultRoute);
  assert.equal(ui.workbench.state.fullConfig.paid_provider_request_limit, 0);
  assert.equal(
    ui.element("connectionLocation").textContent,
    "https://workbench.example.test",
  );
  await ui.workbench.refreshExecutions();
  assert.deepEqual(
    ui.requests.map((request) => request.url),
    ["/admin/executions?limit=100"],
  );
  assert.equal(
    ui.requests.some((request) => request.options.method === "POST"),
    false,
  );
});

test("global paid limit changes response-api adapters only and keeps fixture configs valid", async () => {
  const ui = await loadWorkbench(defaultRoute);
  ui.workbench.state.fullConfig = fullConfig({
    decision: responseApiConfig(1),
  });
  ui.element("draftInput").value = "今日はちょっと疲れた";
  ui.element("paidLimit").value = "2";
  const payload = ui.workbench.fullRequest();

  assert.equal(payload.configuration.paid_provider_request_limit, 2);
  assert.equal(
    payload.configuration.decision.adapter.paid_provider_request_limit,
    2,
  );
  assert.equal(
    Object.hasOwn(
      payload.configuration.contributors[0].configuration.adapter,
      "paid_provider_request_limit",
    ),
    false,
  );
  assert.equal(
    Object.hasOwn(
      payload.configuration.action_execution.adapter,
      "paid_provider_request_limit",
    ),
    false,
  );
});

test("whole edit clones saved full input/config, labels edited origin, and preserves captured history", async () => {
  const savedInput = structuredClone(cognitionInput);
  const savedConfig = fullConfig();
  const call = {
    component: "decision",
    component_call_id: "decision-1",
    status: "completed",
    input: decisionInput,
    settings: savedConfig.decision,
    output: { actions: [] },
  };
  const ui = await loadWorkbench(defaultRoute);
  ui.workbench.state.selectedExecution = executionDetail(call, "saved-full", {
    input: savedInput,
    config: savedConfig,
  });
  ui.workbench.state.selectedCall = call;
  ui.workbench.editSavedWhole();
  ui.element("draftInput").value = "編集した入力";
  const payload = ui.workbench.fullRequest();

  assert.deepEqual(ui.workbench.state.fullConfig, savedConfig);
  assert.equal(
    payload.input.snapshot.recent_event_history,
    savedInput.snapshot.recent_event_history,
  );
  assert.equal(
    JSON.stringify(payload.input.origin),
    JSON.stringify({
      kind: "edited",
      source_record_id: "saved-full",
      description: "saved full execution edited in workbench",
    }),
  );
  assert.equal(payload.input.snapshot.latest_input, "編集した入力");
});

test("selected Decision same-input replay posts exact saved typed input/config and does not run downstream", async () => {
  const configuration = fixtureConfig('{"actions":[],"reason":"fixture"}');
  const call = {
    component: "decision",
    component_call_id: "decision-1",
    status: "completed",
    input: decisionInput,
    settings: configuration,
    output: { actions: [] },
  };
  const ui = await loadWorkbench((url) => {
    if (url === "/admin/thought-process/experiments/template")
      return response(template());
    if (url === "/admin/thought-process/experiments/decision")
      return response({ execution: { execution_id: "replay-1" } });
    if (url === "/admin/executions?limit=100") return response({ items: [] });
    if (url === "/admin/executions/replay-1")
      return response(executionDetail(call, "replay-1"));
    return response({});
  });
  ui.workbench.state.selectedExecution = executionDetail(call);
  ui.workbench.state.selectedCall = call;
  ui.workbench.renderAll();
  await ui.workbench.replaySavedNode();

  const request = ui.requests.find(
    (item) => item.url === "/admin/thought-process/experiments/decision",
  );
  assert.deepEqual(JSON.parse(request.options.body), {
    input: decisionInput,
    configuration,
  });
  assert.equal(
    ui.requests.some(
      (item) => item.url === "/admin/thought-process/experiments/full",
    ),
    false,
  );
  assert.match(ui.element("nodeStatus").textContent, /下流は実行していない/);
});

test("edited node input records edited origin with its saved component-call source", async () => {
  const configuration = fixtureConfig('{"actions":[],"reason":"fixture"}');
  const call = {
    component: "decision",
    component_call_id: "decision-edited",
    status: "completed",
    input: decisionInput,
    settings: configuration,
    output: { actions: [] },
  };
  const ui = await loadWorkbench((url) => {
    if (url === "/admin/thought-process/experiments/template")
      return response(template());
    if (url === "/admin/thought-process/experiments/decision")
      return response({ execution: { execution_id: "edited-1" } });
    if (url === "/admin/executions?limit=100") return response({ items: [] });
    if (url === "/admin/executions/edited-1")
      return response(executionDetail(call, "edited-1"));
    return response({});
  });
  ui.workbench.state.selectedExecution = executionDetail(call);
  ui.workbench.state.selectedCall = call;
  ui.workbench.beginNodeEdit();
  const edited = structuredClone(decisionInput);
  edited.context.action_context.latest_input = "edited latest input";
  ui.element("nodeInputJson").value = JSON.stringify(edited);
  await ui.workbench.runNode();

  const request = ui.requests.find(
    (item) => item.url === "/admin/thought-process/experiments/decision",
  );
  assert.deepEqual(JSON.parse(request.options.body).input.origin, {
    kind: "edited",
    source_record_id: "decision-edited",
    description: "saved component input edited in workbench",
  });
});

test("full Action replay uses captured replay_input and never rewrites immutable call.input", async () => {
  const immutableInput = structuredClone(actionInput);
  immutableInput.fixture_effects = [];
  const replayInput = structuredClone(actionInput);
  const call = {
    component: "action_execution",
    component_call_id: "action-1",
    status: "completed",
    input: immutableInput,
    settings: fixtureConfig("action fixture"),
    output: { action_results: [] },
  };
  const fullOutput = {
    components: [{ component: "action_execution", replay_input: replayInput }],
  };
  const ui = await loadWorkbench((url) => {
    if (url === "/admin/thought-process/experiments/template")
      return response(template());
    if (url === "/admin/thought-process/experiments/action-execution")
      return response({ execution: { execution_id: "action-replay" } });
    if (url === "/admin/executions?limit=100") return response({ items: [] });
    if (url === "/admin/executions/action-replay")
      return response(executionDetail(call, "action-replay"));
    return response({});
  });
  ui.workbench.state.selectedExecution = executionDetail(call, "full-1", {
    output: fullOutput,
  });
  ui.workbench.state.selectedCall = call;
  ui.workbench.beginNodeEdit();
  assert.deepEqual(JSON.parse(ui.element("nodeInputJson").value), replayInput);
  assert.deepEqual(call.input, immutableInput);
  await ui.workbench.replaySavedNode();
  const request = ui.requests.find(
    (item) =>
      item.url === "/admin/thought-process/experiments/action-execution",
  );
  assert.deepEqual(JSON.parse(request.options.body), { input: replayInput });
});

test("unrecorded full Action effects fail clearly until an authored fixture input is supplied", async () => {
  const immutableInput = structuredClone(actionInput);
  immutableInput.fixture_effects = [];
  const call = {
    component: "action_execution",
    component_call_id: "action-1",
    status: "completed",
    input: immutableInput,
    settings: fixtureConfig("action fixture"),
    output: null,
  };
  const ui = await loadWorkbench(defaultRoute);
  ui.workbench.state.selectedExecution = executionDetail(call, "full-1", {
    output: { components: [{ component: "action_execution" }] },
  });
  ui.workbench.state.selectedCall = call;
  ui.workbench.beginNodeEdit();
  await ui.workbench.runNode();
  assert.match(ui.element("nodeStatus").textContent, /fixture_effects/);
  assert.equal(ui.requests.length, 0);
});
