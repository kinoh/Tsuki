import assert from "node:assert/strict";
import { readFile } from "node:fs/promises";
import { dirname, join } from "node:path";
import test from "node:test";
import { fileURLToPath } from "node:url";
import vm from "node:vm";

const testDirectory = dirname(fileURLToPath(import.meta.url));
const debugUiPath = join(testDirectory, "../../static/debug_ui.html");
const fixtureDirectory = join(testDirectory, "../fixtures/component-experiments");
const savedDecisionInput = JSON.parse(await readFile(join(fixtureDirectory, "decision-input.json"), "utf8"));
const savedContributorInput = JSON.parse(await readFile(join(fixtureDirectory, "contributor-input.json"), "utf8"));

class ClassList {
  #classes = new Set();

  toggle(name, force) {
    const enabled = force === undefined ? !this.#classes.has(name) : force;
    if (enabled) this.#classes.add(name);
    else this.#classes.delete(name);
    return enabled;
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
    this.classList = new ClassList();
    this.listeners = new Map();
    this.disabled = false;
    this.hidden = false;
    this.readOnly = false;
    this.selected = false;
    this.files = [];
    this._value = "";
    this._textContent = "";
  }

  get options() {
    return this.children;
  }

  get value() {
    if (this.tagName !== "SELECT") return this._value;
    return this.children.find((option) => option.selected)?.value || this._value;
  }

  set value(value) {
    this._value = String(value ?? "");
    if (this.tagName === "SELECT") {
      for (const option of this.children) option.selected = option.value === this._value;
    }
  }

  get selectedIndex() {
    return this.children.findIndex((option) => option.selected);
  }

  set selectedIndex(index) {
    this.children.forEach((option, optionIndex) => {
      option.selected = optionIndex === index;
    });
  }

  get textContent() {
    return this._textContent;
  }

  set textContent(value) {
    this._textContent = String(value ?? "");
    if (this.tagName === "SELECT") this.children = [];
  }

  appendChild(child) {
    this.children.push(child);
    return child;
  }

  addEventListener(name, listener) {
    this.listeners.set(name, listener);
  }

  click() {}
}

function response(body, ok = true) {
  return {
    ok,
    status: ok ? 200 : 400,
    statusText: ok ? "OK" : "Bad Request",
    text: async () => (typeof body === "string" ? body : JSON.stringify(body)),
  };
}

async function loadWorkbench(route = async () => response({})) {
  const html = await readFile(debugUiPath, "utf8");
  const script = html.match(/<script>\s*([\s\S]*?)\s*<\/script>/)?.[1];
  assert.ok(script, "debug UI has an inline script");

  const elements = new Map();
  for (const [, id] of html.matchAll(/\bid="([^"]+)"/g)) {
    const selectPattern = new RegExp(`<select[^>]*\\bid="${id}"`, "i");
    elements.set(id, new Element(id, selectPattern.test(html) ? "select" : "div"));
  }
  const requests = [];
  const localStorage = new Map();
  let exportedBlob = null;
  class TestBlob {
    constructor(parts) {
      this.text = parts.join("");
      exportedBlob = this;
    }
  }
  const document = {
    body: new Element("body"),
    createElement: (tagName) => new Element("", tagName),
    getElementById: (id) => {
      const element = elements.get(id);
      assert.ok(element, `missing test DOM element: ${id}`);
      return element;
    },
  };
  const context = vm.createContext({
    Blob: TestBlob,
    URL: {
      createObjectURL: () => "blob:test",
      revokeObjectURL: () => {},
    },
    URLSearchParams,
    JSON,
    Number,
    Object,
    Array,
    String,
    Promise,
    console,
    clearTimeout,
    document,
    fetch: async (url, options = {}) => {
      requests.push({ url, options });
      return route(url, options);
    },
    localStorage: {
      getItem: (key) => localStorage.get(key) || null,
      removeItem: (key) => localStorage.delete(key),
      setItem: (key, value) => localStorage.set(key, value),
    },
    setTimeout,
    window: { location: { href: "", search: "" } },
  });
  vm.runInContext(
    `${script}\nglobalThis.__workbench = { state, componentExperimentInput, exportComponentExperiment, importComponentExperiment, loadPersistedComponentInput, refreshEventHistoryPreview, renderExecutionDetail, renderInspection, runComponent, setInspecting };`,
    context,
    { filename: debugUiPath },
  );
  await new Promise((resolve) => setImmediate(resolve));
  requests.length = 0;
  return {
    element: (id) => document.getElementById(id),
    exportedBlob: () => exportedBlob,
    requests,
    workbench: context.__workbench,
  };
}

function configureFixture(ui) {
  ui.element("experimentAdapter").value = "fixture";
  ui.element("adapterInvocationLimit").value = "1";
  ui.element("fixturePath").value = "/fixtures/decision-response.json";
}

function decisionInput() {
  return structuredClone(savedDecisionInput);
}

test("a named contributor runs directly with the same typed input as the CLI", async () => {
  const ui = await loadWorkbench(async (url) => {
    if (url === "/admin/thought-process/experiments/contributor") {
      return response({ execution: { status: "completed" }, result: { provider_request_budget: null } });
    }
    return response({ items: [] });
  });
  configureFixture(ui);
  ui.element("fixturePath").value = "/fixtures/contributor-response.json";
  ui.workbench.setInspecting({ kind: "contributor", name: "curiosity", component: null });
  ui.element("syntheticInput").value = JSON.stringify(savedContributorInput);
  await ui.workbench.runComponent("deliberation");

  const request = ui.requests.find((item) => item.url === "/admin/thought-process/experiments/contributor");
  assert.ok(request);
  assert.deepEqual(JSON.parse(request.options.body).input, savedContributorInput);
  assert.equal(ui.requests.filter((item) => String(item.url).includes("/experiments/")).length, 1);
});

test("direct typed Decision input uses only the isolated experiment contract", async () => {
  const ui = await loadWorkbench(async (url) => {
    if (url === "/admin/thought-process/experiments/decision") {
      return response({
        execution: { status: "completed_no_action" },
        result: { provider_request_budget: null },
      });
    }
    if (String(url).startsWith("/admin/executions")) return response({ items: [] });
    return response({});
  });
  const input = decisionInput();
  configureFixture(ui);
  ui.workbench.setInspecting({ kind: "component", name: "Decision", component: "decision" });
  ui.element("syntheticInput").value = JSON.stringify(input);
  ui.workbench.renderInspection();

  await ui.workbench.runComponent("decision");

  const request = ui.requests.find((item) => item.url === "/admin/thought-process/experiments/decision");
  assert.ok(request);
  assert.deepEqual(JSON.parse(request.options.body), {
    input,
    configuration: {
      adapter: { kind: "fixture", fixture_path: "/fixtures/decision-response.json" },
      adapter_invocation_limit: { limit: 1 },
    },
  });
  assert.equal("lastRun" in ui.workbench.state, false);
  assert.match(ui.element("componentStatus").textContent, /completed_no_action/);
  assert.equal(ui.element("componentStatus").classList.has("error"), false);
  assert.equal(ui.requests.some((item) => String(item.url).includes("thought-process/run")), false);
});

test("history preview sends only read-only request fields", async () => {
  const ui = await loadWorkbench(async (url) => {
    if (url === "/admin/thought-process/event-history") return response({ event_history: [] });
    return response({ items: [] });
  });
  ui.element("inputText").value = "preview only";
  ui.element("historyLimit").value = "7";

  await ui.workbench.refreshEventHistoryPreview();

  const request = ui.requests.find((item) => item.url === "/admin/thought-process/event-history");
  assert.ok(request);
  assert.deepEqual(JSON.parse(request.options.body), {
    input: "preview only",
    history_limit: 7,
  });
});

test("persisted component input preserves prompt, nullable usage, and rerun comparison", async () => {
  const ui = await loadWorkbench(async (url) => {
    if (url === "/admin/thought-process/experiments/decision") {
      return response({
        execution: { status: "completed_no_action" },
        result: { provider_request_budget: null },
      });
    }
    if (String(url).startsWith("/admin/executions")) return response({ items: [] });
    return response({});
  });
  const input = decisionInput();
  const call = {
    component_call_id: "call-1",
    component: "decision",
    status: "completed",
    input,
    rendered_prompt: "captured prompt",
    output: { disposition: "no_action" },
    error: null,
    memory_observations: null,
    memory_changes: null,
    started_at_ms: 10,
    finished_at_ms: 11,
  };
  ui.workbench.state.selectedExecution = {
    execution: { execution_id: "execution-1" },
    component_calls: [call],
    call_usage: [{ component_call_id: "call-1", total_tokens: null, elapsed_ms: null, error: null }],
  };
  ui.workbench.renderExecutionDetail();
  ui.workbench.loadPersistedComponentInput();

  assert.deepEqual(JSON.parse(ui.element("syntheticInput").value), input);
  assert.equal(ui.element("promptEditor").value, "captured prompt");
  assert.equal(ui.element("promptEditor").readOnly, true);
  assert.deepEqual(JSON.parse(ui.element("output").textContent), { disposition: "no_action" });
  assert.equal(JSON.parse(ui.element("metricsOutput").textContent).call_usage[0].total_tokens, null);

  configureFixture(ui);
  await ui.workbench.runComponent("decision");
  const comparison = JSON.parse(ui.element("output").textContent);
  assert.equal(comparison.original.component_call.component_call_id, "call-1");
  assert.equal(comparison.rerun.execution.status, "completed_no_action");
});

test("import and export retain typed input and explicit configuration without a provider request", async () => {
  const ui = await loadWorkbench(async () => response({ items: [] }));
  const input = decisionInput();
  await ui.workbench.importComponentExperiment({
    text: async () => JSON.stringify({
      schema: "tsuki.component_experiment.v1",
      mode: "experiment",
      component: "decision",
      input,
      configuration: {
        adapter: { kind: "fixture", fixture_path: "/fixtures/decision-response.json" },
        adapter_invocation_limit: { limit: 1 },
      },
    }),
  });

  ui.workbench.exportComponentExperiment();

  const exported = JSON.parse(ui.exportedBlob().text);
  assert.deepEqual(exported.input, input);
  assert.deepEqual(exported.configuration, {
    adapter: { kind: "fixture", fixture_path: "/fixtures/decision-response.json" },
    adapter_invocation_limit: { limit: 1 },
  });
  assert.equal(ui.requests.length, 0);
});

test("budget-stopped and request failures remain visible without falling back to a legacy route", async () => {
  let experimentAttempt = 0;
  const ui = await loadWorkbench(async (url) => {
    if (url === "/admin/thought-process/experiments/decision") {
      experimentAttempt += 1;
      if (experimentAttempt === 1) {
        return response({ execution: { status: "budget_stopped" }, result: {
          provider_request_budget: { unit: "paid_provider_request", limit: 0, consumed: 0, remaining: 0 },
        } });
      }
      return response("fixture missing", false);
    }
    if (String(url).startsWith("/admin/executions")) return response({ items: [] });
    return response({});
  });
  configureFixture(ui);
  ui.element("experimentAdapter").value = "response_api";
  ui.element("experimentModel").value = "mock-model";
  ui.element("experimentInstructions").value = "test instructions";
  ui.element("providerRequestBudget").value = "0";
  ui.workbench.setInspecting({ kind: "component", name: "Decision", component: "decision" });
  ui.element("syntheticInput").value = JSON.stringify(decisionInput());
  ui.workbench.renderInspection();

  await ui.workbench.runComponent("decision");
  assert.match(ui.element("componentStatus").textContent, /budget_stopped/);
  assert.equal(ui.element("componentStatus").classList.has("error"), false);

  await ui.workbench.runComponent("decision");
  assert.match(ui.element("componentStatus").textContent, /fixture missing/);
  assert.equal(ui.element("componentStatus").classList.has("error"), true);
  assert.equal(ui.requests.some((item) => String(item.url).includes("dry-run-events/commit")), false);
});

test("missing live-provider accounting is not reported as a free fixture run", async () => {
  const ui = await loadWorkbench(async (url) => {
    if (url === "/admin/thought-process/experiments/decision") {
      return response({ execution: { status: "failed" }, result: { provider_request_budget: null } });
    }
    return response({ items: [] });
  });
  ui.element("experimentAdapter").value = "response_api";
  ui.element("experimentModel").value = "mock-model";
  ui.element("experimentInstructions").value = "test instructions";
  ui.element("adapterInvocationLimit").value = "1";
  ui.element("providerRequestBudget").value = "1";
  ui.element("syntheticInput").value = JSON.stringify(decisionInput());
  await ui.workbench.runComponent("decision");

  assert.match(ui.element("componentStatus").textContent, /accounting unavailable/);
  assert.doesNotMatch(ui.element("componentStatus").textContent, /Fixture|no provider requests/);
});
