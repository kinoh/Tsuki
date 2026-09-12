import assert from "node:assert/strict";
import { readFile } from "node:fs/promises";
import { dirname, join } from "node:path";
import test from "node:test";
import { fileURLToPath } from "node:url";
import vm from "node:vm";

const testDirectory = dirname(fileURLToPath(import.meta.url));
const debugUiPath = join(testDirectory, "../../static/debug_ui.html");
const fixtureDirectory = join(testDirectory, "../fixtures/component-experiments");
const debugUiHtml = await readFile(debugUiPath, "utf8");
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
    trigger: (id, eventName) => document.getElementById(id).listeners.get(eventName)?.(),
    workbench: context.__workbench,
  };
}

const embeddedFixtureResponse = {
  text: '{"actions":[],"reason":"fixture response"}',
  usage: {
    input_tokens: null,
    output_tokens: null,
    total_tokens: null,
    reasoning_tokens: null,
    cached_input_tokens: null,
  },
};

function configureFixture(ui, responseValue = embeddedFixtureResponse) {
  ui.element("experimentAdapter").value = "fixture";
  ui.element("adapterInvocationLimit").value = "1";
  ui.element("fixtureResponse").value = JSON.stringify(responseValue);
}

function decisionInput() {
  return structuredClone(savedDecisionInput);
}

function cognitionInput() {
  return {
    origin: { kind: "captured", source_event_ids: ["evt-1"] },
    event_history: [{ event_id: "evt-1", source: "user", payload: { text: "hello" } }],
    snapshot: {
      fixed_time_context: "<time_context>now</time_context>",
      recent_event_history: "user: hello",
      latest_input: "hello",
      symbolized_input: "greeting",
      concept_candidate_source: "text",
      concept_candidates: ["greeting"],
      active_concepts_and_arousal: "greeting:0.8",
      recalled_history: "none",
      deliberation_contributors: ["curiosity"],
      available_actions: [],
    },
  };
}

function actionInput() {
  return {
    origin: { kind: "imported", source_record_id: "saved-1" },
    available_actions: [{ name: "user_reply", description: "Reply", payload_description: "FocusPragmaticIntent" }],
    selected_actions: [{
      name: "user_reply",
      payload: {
        operation: "add",
        motive: "epistemic",
        target: "component contract",
        aim: "state the boundary clearly",
      },
    }],
    action_context: {
      recent_event_history: "user: hello",
      recalled_history: "none",
      latest_input: "hello",
    },
    fixture_effects: [{
      action_index: 0,
      action_name: "user_reply",
      expected_rendered_input: "component contract",
      output: "fixture realization",
      error: null,
    }],
  };
}

function experimentEnvelope(component, state = "completed", overrides = {}) {
  return {
    component,
    input: {},
    state,
    duration_ms: 0,
    calls: [],
    output: state === "completed" ? {} : null,
    error: state === "failed" ? { message: "fixture failure" } : null,
    adapter_invocations: [],
    provider_request_budget: null,
    memory_observations: { reads: [] },
    memory_changes: { changes: [] },
    ...overrides,
  };
}

function experimentResponse(component, state = "completed", resultOverrides = {}, executionOverrides = {}) {
  return {
    execution: {
      execution_id: `execution-${component}-${state}`,
      execution_kind: `component_experiment:${component}`,
      status: state,
      started_at_ms: 10,
      finished_at_ms: 11,
      ...executionOverrides,
    },
    result: experimentEnvelope(component, state, resultOverrides),
  };
}

function inspectionFor(component) {
  if (component === "deliberation") {
    return { kind: "contributor", name: "curiosity", component: null };
  }
  const names = {
    cognition: "Cognition",
    decision: "Decision",
    action_execution: "Action Execution",
  };
  return { kind: "component", name: names[component], component };
}

test("execution inspection exposes observations, not queue or operator-disposition controls", () => {
  assert.match(debugUiHtml, /finish not observed/);
  assert.doesNotMatch(
    debugUiHtml,
    /completion-unknown|unknownDisposition|unknownReason|resolveUnknown|resolveCompletionUnknown|execution\.attempt_count/,
  );
});

test("fixture configuration embeds its response and never serializes a server-local path", () => {
  assert.match(debugUiHtml, /Embedded Fixture Response JSON/);
  assert.doesNotMatch(debugUiHtml, /fixturePath|fixture_path|server-local fixture path/);
});

test("a named contributor runs directly with the same typed input as the CLI", async () => {
  const ui = await loadWorkbench(async (url) => {
    if (url === "/admin/thought-process/experiments/contributor") {
      return response(experimentResponse("deliberation:curiosity"));
    }
    return response({ items: [] });
  });
  configureFixture(ui, { ...embeddedFixtureResponse, text: "contributor fixture" });
  ui.workbench.setInspecting(inspectionFor("deliberation"));
  ui.element("syntheticInput").value = JSON.stringify(savedContributorInput);
  await ui.workbench.runComponent("deliberation");

  const request = ui.requests.find((item) => item.url === "/admin/thought-process/experiments/contributor");
  assert.ok(request);
  assert.deepEqual(JSON.parse(request.options.body).input, savedContributorInput);
  assert.deepEqual(JSON.parse(request.options.body).configuration.adapter.response, {
    ...embeddedFixtureResponse,
    text: "contributor fixture",
  });
  assert.equal(ui.requests.filter((item) => String(item.url).includes("/experiments/")).length, 1);
});

test("direct typed Decision input uses only the isolated experiment contract", async () => {
  const ui = await loadWorkbench(async (url) => {
    if (url === "/admin/thought-process/experiments/decision") {
      return response(experimentResponse("decision", "completed", {
        adapter_invocations: [{ adapter: "fixture", usage: null }],
        provider_request_budget: null,
      }));
    }
    if (String(url).startsWith("/admin/executions")) return response({ items: [] });
    return response({});
  });
  const input = decisionInput();
  configureFixture(ui);
  ui.workbench.setInspecting(inspectionFor("decision"));
  ui.element("syntheticInput").value = JSON.stringify(input);
  ui.workbench.renderInspection();

  await ui.workbench.runComponent("decision");

  const request = ui.requests.find((item) => item.url === "/admin/thought-process/experiments/decision");
  assert.ok(request);
  assert.deepEqual(JSON.parse(request.options.body), {
    input,
    configuration: {
      adapter: { kind: "fixture", response: embeddedFixtureResponse },
      adapter_invocation_limit: { limit: 1 },
    },
  });
  assert.equal("lastRun" in ui.workbench.state, false);
  const displayed = JSON.parse(ui.element("output").textContent);
  assert.equal(displayed.execution.execution_id, "execution-decision-completed");
  assert.deepEqual(displayed.result.adapter_invocations, [{ adapter: "fixture", usage: null }]);
  assert.equal(displayed.result.provider_request_budget, null);
  assert.match(ui.element("componentStatus").textContent, /completed/);
  assert.match(ui.element("componentStatus").textContent, /Adapter invocations:/);
  assert.equal(ui.element("componentStatus").classList.has("error"), false);
  assert.equal(ui.requests.some((item) => String(item.url).includes("thought-process/run")), false);
});

test("cognition and action execution run directly without LLM configuration", async () => {
  const cases = [
    ["cognition", "/admin/thought-process/experiments/cognition", cognitionInput()],
    ["action_execution", "/admin/thought-process/experiments/action-execution", actionInput()],
  ];

  for (const [component, endpoint, input] of cases) {
    const ui = await loadWorkbench(async (url) => {
      if (url === endpoint) return response(experimentResponse(component));
      if (String(url).startsWith("/admin/executions")) return response({ items: [] });
      return response({});
    });
    ui.workbench.setInspecting(inspectionFor(component));
    ui.element("syntheticInput").value = JSON.stringify(input);
    ui.workbench.renderInspection();

    assert.equal(ui.element("llmExperimentConfiguration").hidden, true);
    await ui.workbench.runComponent(component);

    const request = ui.requests.find((item) => item.url === endpoint);
    assert.ok(request);
    assert.deepEqual(JSON.parse(request.options.body), { input });
    assert.equal(Object.hasOwn(JSON.parse(request.options.body), "configuration"), false);
    const displayed = JSON.parse(ui.element("output").textContent);
    assert.equal(displayed.execution.execution_id, `execution-${component}-completed`);
    assert.equal(displayed.result.provider_request_budget, null);
    assert.deepEqual(displayed.result.adapter_invocations, []);
    assert.equal(ui.requests.some((item) => String(item.url).includes("thought-process/run")), false);
  }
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

test("saved component input preserves prompt, nullable usage, memory evidence, and rerun comparison", async () => {
  const ui = await loadWorkbench(async (url) => {
    if (url === "/admin/thought-process/experiments/decision") return response(experimentResponse("decision"));
    if (String(url).startsWith("/admin/executions")) return response({ items: [] });
    return response({});
  });
  const input = decisionInput();
  const memoryObservations = {
    reads: [{ kind: "conversation_recall", input: { query: "hello" }, output: { entries: [] }, error: null }],
  };
  const memoryChanges = {
    changes: [
      {
        kind: "recall_query",
        input: { query: "hello" },
        status: { kind: "intended" },
      },
      {
        kind: "recall_query",
        input: { query: "hello" },
        status: { kind: "applied" },
      },
      {
        kind: "recall_query",
        input: { query: "hello" },
        status: { kind: "failure", error: "experiment_write_disabled" },
      },
      {
        kind: "recall_query",
        input: { query: "hello" },
        status: { kind: "unknown" },
      },
    ],
  };
  const call = {
    component_call_id: "call-1",
    component: "decision",
    status: "completed",
    input,
    rendered_prompt: "captured prompt",
    output: { actions: [], reason: "no action" },
    error: null,
    memory_observations: memoryObservations,
    memory_changes: memoryChanges,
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
  assert.match(ui.element("inputOrigin").textContent, /Saved observation/);
  assert.equal(ui.element("promptEditor").value, "captured prompt");
  assert.equal(ui.element("promptEditor").readOnly, true);
  assert.deepEqual(JSON.parse(ui.element("output").textContent), { actions: [], reason: "no action" });
  const metrics = JSON.parse(ui.element("metricsOutput").textContent);
  assert.equal(metrics.call_usage[0].total_tokens, null);
  assert.deepEqual(metrics.component_call.memory_observations, memoryObservations);
  assert.deepEqual(metrics.component_call.memory_changes, memoryChanges);
  assert.deepEqual(
    metrics.component_call.memory_changes.changes.map((change) => change.status.kind),
    ["intended", "applied", "failure", "unknown"],
  );

  configureFixture(ui);
  await ui.workbench.runComponent("decision");
  const comparison = JSON.parse(ui.element("output").textContent);
  assert.equal(comparison.original.component_call.component_call_id, "call-1");
  assert.equal(comparison.rerun.execution.execution_id, "execution-decision-completed");
  assert.equal(comparison.rerun.result.state, "completed");
});

test("saved input can select each standalone component without making a request", async () => {
  const cases = [
    ["cognition", cognitionInput()],
    ["decision", decisionInput()],
    ["deliberation:curiosity", savedContributorInput],
    ["action_execution", actionInput()],
  ];
  for (const [component, input] of cases) {
    const ui = await loadWorkbench(async () => response({ items: [] }));
    ui.workbench.state.selectedExecution = {
      execution: { execution_id: `execution-${component}` },
      component_calls: [{
        component_call_id: `call-${component}`,
        component,
        status: "completed",
        input,
        rendered_prompt: null,
        output: {},
        error: null,
        memory_observations: { reads: [] },
        memory_changes: { changes: [] },
        started_at_ms: 10,
        finished_at_ms: 11,
      }],
      call_usage: [],
    };
    ui.workbench.renderExecutionDetail();
    ui.workbench.loadPersistedComponentInput();

    assert.deepEqual(JSON.parse(ui.element("syntheticInput").value), input);
    assert.match(ui.element("inputOrigin").textContent, /Saved observation/);
    assert.equal(ui.requests.length, 0);
  }
});

test("import and export retain all typed inputs and embedded fixture data without a request", async () => {
  const cases = [
    ["cognition", cognitionInput(), null],
    ["decision", decisionInput(), {
      adapter: { kind: "fixture", response: embeddedFixtureResponse },
      adapter_invocation_limit: { limit: 1 },
    }],
    ["deliberation:curiosity", savedContributorInput, {
      adapter: { kind: "fixture", response: embeddedFixtureResponse },
      adapter_invocation_limit: { limit: 1 },
    }],
    ["action_execution", actionInput(), null],
  ];
  for (const [component, input, configuration] of cases) {
    const ui = await loadWorkbench(async () => response({ items: [] }));
    await ui.workbench.importComponentExperiment({
      text: async () => JSON.stringify({
        schema: "tsuki.component_experiment.v1",
        mode: "experiment",
        component,
        input,
        ...(configuration ? { configuration } : {}),
      }),
    });

    ui.workbench.exportComponentExperiment();

    const exported = JSON.parse(ui.exportedBlob().text);
    assert.equal(exported.component, component);
    assert.deepEqual(exported.input, input);
    assert.deepEqual(exported.configuration, configuration ?? undefined);
    assert.match(ui.element("inputOrigin").textContent, /Imported/);
    assert.equal(ui.requests.length, 0);
  }
});

test("browser edits are labeled synthetic without rewriting the supplied typed input", async () => {
  const ui = await loadWorkbench(async () => response({ items: [] }));
  const input = actionInput();
  ui.workbench.setInspecting(inspectionFor("action_execution"));
  ui.element("syntheticInput").value = JSON.stringify(input);
  ui.trigger("syntheticInput", "input");

  assert.match(ui.element("inputOrigin").textContent, /synthetic experiment input/);
  assert.deepEqual(JSON.parse(ui.element("syntheticInput").value), input);
  assert.equal(ui.requests.length, 0);
});

test("budget-stopped and request failures remain visible without falling back to a legacy route", async () => {
  let experimentAttempt = 0;
  const ui = await loadWorkbench(async (url) => {
    if (url === "/admin/thought-process/experiments/decision") {
      experimentAttempt += 1;
      if (experimentAttempt === 1) return response(experimentResponse("decision", "budget_stopped"));
      return response("fixture missing", false);
    }
    if (String(url).startsWith("/admin/executions")) return response({ items: [] });
    return response({});
  });
  ui.element("experimentAdapter").value = "response_api";
  ui.element("experimentModel").value = "mock-model";
  ui.element("experimentInstructions").value = "test instructions";
  ui.element("adapterInvocationLimit").value = "1";
  ui.element("providerRequestBudget").value = "0";
  ui.workbench.setInspecting(inspectionFor("decision"));
  ui.element("syntheticInput").value = JSON.stringify(decisionInput());
  ui.workbench.renderInspection();

  await ui.workbench.runComponent("decision");
  assert.match(ui.element("componentStatus").textContent, /budget_stopped/);
  assert.match(ui.element("componentStatus").textContent, /usage remains unknown/);
  assert.equal(ui.element("componentStatus").classList.has("error"), false);

  await ui.workbench.runComponent("decision");
  assert.match(ui.element("componentStatus").textContent, /fixture missing/);
  assert.equal(ui.element("componentStatus").classList.has("error"), true);
  assert.equal(ui.requests.some((item) => String(item.url).includes("dry-run-events/commit")), false);
});

test("failed paid-provider experiments are not reported as free fixture runs", async () => {
  const ui = await loadWorkbench(async (url) => {
    if (url === "/admin/thought-process/experiments/decision") {
      return response(experimentResponse("decision", "failed", { error: { message: "provider observation unavailable" } }));
    }
    return response({ items: [] });
  });
  ui.element("experimentAdapter").value = "response_api";
  ui.element("experimentModel").value = "mock-model";
  ui.element("experimentInstructions").value = "test instructions";
  ui.element("adapterInvocationLimit").value = "1";
  ui.element("providerRequestBudget").value = "1";
  ui.workbench.setInspecting(inspectionFor("decision"));
  ui.element("syntheticInput").value = JSON.stringify(decisionInput());
  await ui.workbench.runComponent("decision");

  assert.match(ui.element("componentStatus").textContent, /failed/);
  assert.match(ui.element("componentStatus").textContent, /Provider usage is shown only in calls/);
  assert.doesNotMatch(ui.element("componentStatus").textContent, /Embedded fixture response/);
});
