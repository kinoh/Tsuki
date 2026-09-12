# Queue-free revision: components and isolated state

Updated: 2026-09-12T20:20+09:00
Role: worker; model gpt-5.6-terra; reports directly to main Astra w4:p2.
Repository: /home/kino/src/tsuki, shared main. Read the top authorized revision in ../brief.md.
State: active. Prior ownership released.

## Execution record

### 2026-09-12T20:24+09:00 — intent

Confirmed the assigned worker/Terra role, direct reporting target `w4:p2`, exclusive paths, and
the queue-free authorized revision in `../brief.md`. Before editing source, inspect the current
component contracts and concurrent main-tree boundary, then publish the concrete component JSON,
function, and CLI contracts here and to main. No Git mutation, provider call, server start, or
process operation is planned. Affected paths for the subsequent implementation are only the
exclusive paths listed above and this record.

### 2026-09-12T20:24+09:00 — published component contract

The component boundary is breaking-by-default and follows the active May 6 thought-process
model, rather than the pre-revision intent-score and contributor-notation model:

- `DeliberationOutput` is `{ "contributions": [{ "source": string, "text": string }] }`.
  Contributors return exactly their own source/text contribution; no `intent_candidates`,
  `constraints`, scores, or parsed notation cross the component boundary.
- `DecisionComponentInput` remains `{ "origin", "context", "contributions" }`, where
  `contributions` is the `DeliberationOutput` above. `DecisionOutput` is exactly
  `{ "actions": [Action], "reason": string }`; `Action` is `{ "name", "payload" }`.
  `user_reply` uses the typed `FocusPragmaticIntent`
  `{ "operation", "motive", "target", "aim" }`; `perform_task` uses `{ "task" }`.
  Decision does not emit a surface reply, intent score, or action result.
- Cognition uses `CognitionComponentInput { origin, snapshot }` and
  `CognitionComponentOutput { context }`. The full snapshot is captured before any paid
  embedding request and contains time, ordered/recent event history, latest and symbolized input,
  candidate source/list, activation state, recalled history, active contributor names, and
  available actions. It has no adapter/model configuration because it does not call an LLM.
- Action execution uses `ActionComponentInput { origin, available_actions, selected_actions,
  action_context, fixture_effects }` and `ActionComponentOutput { action_results }`.
  `fixture_effects` replace only the external LLM/tool/message boundary; selected typed actions
  still pass through the shared action-execution dispatcher in order. Cognition and action
  fixtures remain distinct from a Decision/contributor LLM response fixture.
- The nonpersisted entrypoints are
  `execute_isolated_cognition_experiment(CognitionComponentInput)` and
  `execute_isolated_action_experiment(ActionComponentInput)`. The persisted counterparts will
  use the same input/output types and observation-only component/execution start/finish calls;
  neither includes a claim, lease, worker, retry, or replay field.
- CLI names are `component inspect-cognition --input PATH`,
  `component run-cognition --input PATH`,
  `component inspect-action-execution --input PATH`, and
  `component run-action-execution --input PATH`. The two run commands have no adapter/model
  options. Existing Decision/contributor `--adapter fixture` will parse its CLI file into an
  embedded fixture response payload; HTTP never accepts a server-local fixture path.

Memory observations/changes are carried in persisted component observation payloads, not in a
downstream action contract. Each changed memory item will be classified as intended, applied,
failed (with error), or unknown; observed reads are captured separately. Main's runtime collector
needs the complete `CognitionComponentInput` plus those raw observation/change payloads.

### 2026-09-12T20:39+09:00 — final request/envelope/CLI JSON shapes

This replaces the preliminary wording above where it was not exact. These are the shapes for the
API/docs/UI worker to consume. All objects reject unknown fields at the typed Rust boundary.

```json
// POST cognition / CLI input
{
  "input": {
    "origin": { "kind": "captured", "source_event_ids": ["evt-1"] },
    "event_history": [/* ordered Event values */],
    "snapshot": {
      "fixed_time_context": "<time_context>...</time_context>",
      "recent_event_history": "...",
      "latest_input": "...",
      "symbolized_input": "...",
      "concept_candidate_source": "text",
      "concept_candidates": ["..."],
      "active_concepts_and_arousal": "...",
      "recalled_history": "...",
      "deliberation_contributors": ["curiosity"],
      "available_actions": [/* AvailableAction */]
    }
  }
}

// POST action-execution / CLI input
{
  "input": {
    "origin": { "kind": "imported", "source_record_id": "saved-1" },
    "available_actions": [/* AvailableAction */],
    "selected_actions": [
      {
        "name": "user_reply",
        "payload": {
          "operation": "add",
          "motive": "epistemic",
          "target": "component contract",
          "aim": "state the boundary clearly"
        }
      }
    ],
    "action_context": {
      "recent_event_history": "...",
      "recalled_history": "...",
      "latest_input": "..."
    },
    "fixture_effects": [
      {
        "action_index": 0,
        "action_name": "user_reply",
        "expected_rendered_input": "component contract",
        "output": "fixture realization",
        "error": null
      }
    ]
  }
}
```

`selected_actions` is `Vec<Action>` (the exact typed Decision output), never a resolved
contributor reference. `FocusPragmaticIntent` therefore has all four required fields
`operation`, `motive`, `target`, and `aim`. An `ActionEffectFixture` has exactly one non-null
`output` or `error`; there is exactly one fixture for each selected action, at its zero-based
`action_index`. It is not an LLM response fixture and cannot replace an entire action result.

Every component experiment response is a `ComponentExperimentEnvelope<I, O>` with this wire
shape (optional fields are omitted, never invented):

```json
{
  "component": "cognition | decision | deliberation:<source> | action_execution",
  "input": "the complete typed request input I",
  "configuration": "ComponentExperimentConfig; omitted for cognition/action_execution",
  "rendered_prompt": "string; omitted for cognition/action_execution",
  "state": "completed | failed | budget_stopped",
  "duration_ms": 0,
  "adapter_invocations": { "limit": 1, "consumed": 1, "remaining": 0 },
  "provider_request_budget": {
    "unit": "paid_provider_requests",
    "limit": 1,
    "consumed": 1,
    "remaining": 0
  },
  "calls": [],
  "output": "typed O, or null on non-completion",
  "error": "typed failure, or null on completion",
  "memory_observations": {
    "reads": [
      { "kind": "concept_search | concept_search_multimodal | active_nodes | conversation_recall", "input": {}, "output": {}, "error": null }
    ]
  },
  "memory_changes": {
    "changes": [
      { "kind": "recall_query", "input": {}, "status": { "kind": "intended | applied | failure | unknown", "error": "required only for failure" } }
    ]
  }
}
```

`adapter_invocations` and `provider_request_budget` are intentionally retained. They are not the
same metric: the former observes adapter invocations, while the latter is the explicit finite
limit enforced before every chargeable provider request (including tool-loop follow-ups). A
fixture has `provider_request_budget: null`; configuration/adapter failures before adapter
construction retain the explicit initial `adapter_invocations` accounting and a null provider
budget. Cognition/action-execution do not invoke an LLM, so their typed envelopes use zero
adapter invocations and `provider_request_budget: null`. Neither absent/unknown provider usage nor
the absence of a budget is rendered as zero usage or a paid-call allowance.

`memory_observations.reads` captures the actual request and result, or the concrete failure.
`memory_changes.changes` never represents a successful mutation without a successful capability
result: dry-run recall is `intended`, successful commit recall is `applied`, an error is
`failure`, and a capability that cannot establish its result is `unknown`. Empty read/change
arrays are explicit and truthful. The runtime cognition observation payload must serialize this
entire envelope input and both memory fields before main's embedding collector appends embedding
provider observations.

Decision/contributor request remains `{ "input": I, "configuration": ComponentExperimentConfig
}`. The fixture configuration is embedded, with no server path:

```json
{
  "adapter": {
    "kind": "fixture",
    "response": { "text": "{...}", "usage": { "input_tokens": null, "output_tokens": null, "total_tokens": null, "reasoning_tokens": null, "cached_input_tokens": null } }
  },
  "adapter_invocation_limit": { "limit": 1 }
}
```

`response_api` instead requires model, instructions, a positive finite
`paid_provider_request_limit`, and the explicit adapter-invocation limit. Provider usage remains
null/unknown when absent; it is never converted to zero.

The nonpersisted functions are `execute_isolated_cognition_experiment` and
`execute_isolated_action_experiment`, each returning the envelope shape above. Their persisted
counterparts take the same typed input/output plus
`ComponentExperimentPersistenceRequest { execution_id, component_call_id, created_at_ms }` and
call observation-only `create_execution`, `start_component_call`, `finish_component_call`, and
`finish_execution`; no claim, token, lease, worker, eligible-at, attempt, recovery, or
disposition value exists. The persistence request is generated by `new_now()`.

CLI grammar is final:

```text
component inspect-cognition --input PATH
component run-cognition --input PATH
component inspect-action-execution --input PATH
component run-action-execution --input PATH
component inspect-decision --input PATH
component inspect-contributor --input PATH
component run-decision|run-contributor --input PATH --adapter fixture --fixture PATH --adapter-invocation-limit N
component run-decision|run-contributor --input PATH --adapter response-api --model NAME --instructions TEXT [--temperature N] [--max-output-tokens N] --provider-request-budget N --adapter-invocation-limit N
```

For the fixture CLI commands only, `--fixture PATH` is read by the CLI assembly and converted to
the embedded `adapter.response` payload before execution/persistence. It is not serialized as a
server-local path. Cognition/action commands accept no adapter, model, budget, or fixture flag.

### 2026-09-12T20:47+09:00 — exact boundary decisions for API schema

- `ContributorComponentOutput` is exactly one `DeliberationContribution`, with no wrapper:
  `{ "source": string, "text": string }`. The enclosing experiment envelope therefore has
  `output: { "source": "curiosity", "text": "..." }`. Only orchestration creates the
  aggregate `DeliberationOutput { "contributions": [DeliberationContribution] }` for Decision.
- `DecisionContext` has exactly `context`, `available_actions`, and `action_context`.
  `deliberation_contributors` is removed from this boundary. Active-contributor enumeration is
  orchestration configuration: the current model runs every active contributor, not a
  cognition-selected subset.
- An Action with `name: "user_reply"` has `payload` equal to the exact four-field
  `FocusPragmaticIntent`: `{ "operation", "motive", "target", "aim" }`. All four are
  required; `target` and `aim` must be non-empty. There is no source indirection or parsed
  contributor notation in Action.

### 2026-09-12T20:42+09:00 — implementation intent

Implement the published breaking component contracts in the owned thought-process, component
experiment, concept retrieval/activation, graph, and CLI parsing files. First replace the
contributor/Decision/action typed boundary and capture cognition input plus memory observations;
then remove queue-control persistence fields and fixture paths from the component service; then
add the CLI grammar. No main-owned module wiring, HTTP, storage, runtime, tests outside owned
files, Git operation, provider call, server, or process operation is planned. A compiler error at
the concurrent main-owned observation boundary will be recorded rather than repaired outside
ownership.

### 2026-09-12T20:53+09:00 — first compiler-boundary result

Ran `cd core && CARGO_HOME=/tmp/tsuki-event-workbench-cargo-home
CARGO_TARGET_DIR=/tmp/tsuki-event-workbench-target cargo check`. The owned component persistence
has been moved to observation-only signatures and the fixture adapter now owns embedded response
data. The check confirms main's concurrent storage rewrite already removed `ExecutionClaim`,
claim-token method parameters, and `NewExecution.eligible_at_ms`, matching this work item's
direction. Remaining main-owned errors include completion-unknown HTTP/runtime references and
runtime lifecycle/scheduler symbols under replacement. The concrete integration error for main:
`src/main.rs:143` still constructs `ExperimentAdapterConfig::Fixture { fixture_path }`; it must
read the CLI fixture file and construct `Fixture { response }` before persistence. No main-owned
file was edited.

### 2026-09-12T21:02+09:00 — persisted stateful component entrypoints

Implemented the integration names requested by main, with no HTTP/main edit:

```rust
execute_persisted_isolated_cognition_experiment(
    &dyn ComponentExperimentPersistence,
    ComponentExperimentPersistenceRequest,
    CognitionComponentInput,
) -> Result<(ComponentExperimentEnvelope<CognitionComponentInput, CognitionComponentOutput>, ExecutionRecord), String>

execute_persisted_isolated_action_experiment(
    &dyn ComponentExperimentPersistence,
    ComponentExperimentPersistenceRequest,
    ActionComponentInput,
) -> Result<(ComponentExperimentEnvelope<ActionComponentInput, ActionComponentOutput>, ExecutionRecord), String>
```

Both use the same isolated function as CLI and the observation-only begin/start/finish functions.
Their HTTP wrapper is main-owned and remains `{ "execution": ExecutionRecord, "result":
ComponentExperimentEnvelope }`; the envelope never becomes an alternate top-level response.
Cognition/action now return the common envelope even in the nonpersisted path. They have no
configuration or rendered prompt, zero adapter invocations, a null provider-request budget, and
empty LLM-call observations. Action uses `completed_no_action` only when its typed selected-action
list is empty.

Actual cognition evidence is being added at the owned retrieval/activation boundaries: concrete
concept searches and active-node reads record their request/result or concrete error; recall-query
is intended in dry-run, applied only on successful commit, and failure on capability error. The
existing conversation-recall formatter hides store errors behind `"none"`, so its observation is
explicitly recorded as an unknown result (`output: null, error: null`) rather than fabricated as a
successful read.

### 2026-09-12T21:11+09:00 — scoped verification

Ran scoped `rustfmt --edition 2021` on all owned Rust files, then the required `cargo check` with
the task-specific `/tmp` Cargo roots. `git diff --check` passed. There are no compiler diagnostics
for the owned component files; the combined tree currently stops on four concurrent main-owned
`execution_service.rs` errors (three stale format arguments and one
`RuntimeComponentInspection` initializer missing the just-added memory fields). Main is already
updating that collector. A test-binary compile remains pending after its inline tests are migrated
from the removed queue/claim and intent-score contracts; those tests still intentionally reference
the deleted fields and cannot be reported as passing yet.

### 2026-09-12T21:16+09:00 — resumed verification intent

Main reports the combined production `cargo check` now passes and HTTP/CLI wiring is complete.
Next operation: migrate the inline tests in the owned component-experiment and thought-process
files to the published observation-only and typed contracts, then run the focused no-provider
test binary with the task `/tmp` Cargo roots. Inspect whether the conversation-recall formatter can
be made fallible without leaving ownership; it is currently in unowned
`conversation_recall_service.rs`, so do not hide its errors again or edit it without an explicit
ownership transfer. Do not change main-owned canonical emit handling.

### 2026-09-12T21:22+09:00 — emitter ownership transfer and intent

Main explicitly transferred thought-only emission correction within the existing
`thought_process_service.rs` ownership. Replace only the thought component/action emitter with
`Arc<dyn Fn(Event) -> Result<(), String> + Send + Sync>`. Return persistence/emission failures to
the caller through typed `ThoughtProcessError` variants; do not panic or use a side channel.
Component observation emission must fail before the next component begins. A committed user-reply
emission failure and an action-observation emission failure must prevent later selected paid
actions from starting. Main changes `execution_event_emitter` to the same signature. Do not touch
general event-service/MCP/module-bootstrap callbacks. Migrate owned inline tests with this change;
the missing main-owned execution-service test module remains the current full-test compiler
blocker.

### 2026-09-12T21:31+09:00 — component-experiment ownership release

Main took over all remaining inline-test migration and any further work in
`core/src/application/component_experiment_service.rs`. The worker has stopped editing that file
at a safe boundary; its existing uncommitted content is preserved exactly for main's continuation.
From this point this worker's exclusive implementation scope is
`thought_process_service.rs`: the fallible thought-only emitter, its inline tests, the caller for
the separately owned fallible conversation-recall formatter, and paid-call error usage evidence.
`git diff --check -- core/src/application/thought_process_service.rs` was clean at this boundary.

### 2026-09-12T21:40+09:00 — thought inline-test ownership release

Main took over migration of the inline `thought_process_service.rs` tests and will mechanically
move them to `thought_process_service_tests.rs`. The worker restored the existing
`#[cfg(test)] mod tests` wiring before stopping, so the cut has a stable source boundary. The
worker will not edit that module or its wiring again. Production-only thought ownership remains:
fallible emission propagation, cognition recall-capability caller/error observation, paid-call
error usage evidence, and diagnostics written to stderr so machine-readable CLI stdout stays
JSON-only.

### 2026-09-12T21:45+09:00 — production thought emission and failure contract

Thought-only runtime emission now uses the exact callback type
`Arc<dyn Fn(Event) -> Result<(), String> + Send + Sync>` in
`ThoughtProcessService`, `ActionExecutionService`, `UserReplyExecutor`,
`run_basic_thought_process_with_config_and_event_emitter`, and
`emit_event_blocking`. `emit_event_blocking` maps `record_event` to `Result<(), String>`; it no
longer panics on a persistence failure. `ThoughtProcessError` now has `Emission(String)` and
`Action(ActionExecutionError)` variants. An observation emission failure is returned before the
next component/action starts; a committed user-reply event failure is an action error and likewise
prevents later selected paid actions.

`AppCognition` consumes the now-fallible recall formatter. It records the real recall output or
error in `ComponentMemoryRead`; retrieval, activation, or recall errors produce a typed cognition
failure carrying the complete captured cognition input, memory reads, memory changes, and timings.
The failure observation therefore retains its full snapshot/read/change payload, then stops before
contributors and Decision. Decision and contributor component failures retain their call-derived
provider usage in the error observation. Action LLM failures retain
`LlmError.provider_calls()` as nullable-count `ComponentLlmUsage` in their observation. All thought
diagnostic logging uses stderr (`eprintln!`) so CLI stdout remains machine-readable JSON.

### 2026-09-12T21:52+09:00 — failed-recall snapshot representation

On a fallible conversation-recall failure, `CognitionSnapshot.recalled_history` now contains the
explicit string `unavailable: <actual error>` rather than the successful-empty sentinel `none`.
The corresponding `ComponentMemoryRead.error` retains the same actual error and its output stays
absent. No schema or additional state field was added.

### 2026-09-12T21:54+09:00 — production thought handoff and release

Production thought work is complete and released to main. Final worker verification passed:
`rustfmt --edition 2021 core/src/application/thought_process_service.rs`, scoped
`git diff --check`, and `cargo check` from `core/` using
`CARGO_HOME=/tmp/tsuki-event-workbench-cargo-home` and
`CARGO_TARGET_DIR=/tmp/tsuki-event-workbench-target`. The check has only the pre-existing
dead-code warnings and no errors. Main owns `thought_process_service_tests.rs` and the production
file's cfg(test) path wiring; the worker did not edit either after the release. No Git mutation,
provider/service invocation, or process operation occurred.

## Exclusive write ownership

- core/src/application/thought_process_service.rs
- core/src/application/component_experiment_service.rs
- core/src/application/{concept_retrieval_service,concept_activation_service}.rs
- core/src/activation_concept_graph.rs
- core/src/cli.rs (component command parsing/dispatch helper, not main.rs)
- New narrowly scoped component/observation modules if the existing file should be split; report
  main's required mod declarations before callers rely on them.
- This record. No store/db/runtime service/HTTP DTO/server/static/API/docs fixture edits.

## Deliverable

Implement the authorized revision for components: align contributor/Decision/action contracts with
docs/core/spec/thought-process-model.md (read all; distinguish older core/AGENTS.md policies using
newer May 6 decision). Complete cognition and action isolated execution through shared runtime
behavior with saved state/effect fixtures, not whole-result replay. Capture complete reusable
cognition inputs and actual memory reads/changes; label intended/applied/failure/unknown honestly.
Expose persisted and nonpersisted typed experiment entrypoints for main's HTTP and CLI assembly.
Decision/contributor keep finite actual provider-request budgets. Replace server-local fixture
paths in HTTP configuration with embedded response fixture data; CLI may load a file into that
same payload. No paid tests/live services.

Main rewrites observation storage: NewExecution loses eligible_at_ms; ExecutionRecord loses all
claim/attempt/recovery/disposition fields; status becomes started/completed/completed_no_action/
failed/budget_stopped. create_execution records Started; no separate claim. start_component_call,
finish_component_call, finish_execution keep other parameters but lose claim-token arguments.
Component persistence must be observation only, no claim/lease/worker fields. Preserve usage,
input, prompt, configuration, output, error and event references. Main owns runtime collector:
send exact cognition input and memory event payload contract needed by embedding scope.

Publish concrete request/envelope/functions and CLI command names in this record EARLY and notify
main. UI/API workers can then read it; do not edit their files. Prefer existing names where their
meaning still fits; no compatibility wrappers. Keep action and cognition state fixtures distinct
from LLM response fixtures; no arbitrary model/config defaults for components that do not call LLM.

## Rules and checks

Use agent-coordination worker/task-state and Herdr skills; no subdelegation/Sol/builtin subagents.
Use apply_patch, scoped rustfmt, offline fixtures, no ignored paths/process stops/Git mutations.
Main serializes commits for everyone. Cargo uses CARGO_HOME=/tmp/tsuki-event-workbench-cargo-home
CARGO_TARGET_DIR=/tmp/tsuki-event-workbench-target. Main is changing storage/runtime concurrently;
record compiler boundary failures precisely rather than editing those files. Release ownership at
a coherent tested handoff. Keep current operations and exact results here.
