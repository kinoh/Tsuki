# Execution Workbench

## Web Verification Workflow

`/admin/prompts` is the self-contained execution workbench. A regular chat client and the CLI are
not prerequisites for verification. The narrow sidebar contains saved executions; the composer
above the execution view owns a new whole-run draft. Selecting history never invokes a provider.

The operator enters test input, reviews the execution settings, and starts a whole experiment.
The initial template comes from the effective runtime model, prompts, and active contributor
registry; its configuration can be used directly without a call-limit setting. Cognition starts
with an explicitly labeled synthetic empty-memory snapshot; the operator can supply a captured or
edited snapshot through the advanced input editor. Template retrieval itself performs no provider
request. Failed template retrieval is an unknown contributor configuration, never an empty one.

A saved execution and its component inputs remain immutable. **Edit whole input** copies the saved
input and configuration into a new composer draft. **Edit component input** opens a separate draft
for exactly the selected node. **Rerun with the same input** creates a new standalone experiment
from that node's recorded typed input; it does not invoke upstream or downstream nodes. An input
without executable standalone settings requires explicit configuration rather than guessed values.

The DAG represents data dependencies: Cognition supplies context to every contributor and directly
to Decision, contributors supply their contributions to Decision, Decision supplies selected actions
to Action Execution, and Cognition directly supplies Action Execution with available actions and
action context. Contributor nodes come from the actual execution, not a fixed illustrative list.
Node selection is independent of recorded completion status. Component inspection shows only that
component's inputs and observations. Decision's reply payload displays operation, motive, focus
target, and aim; the target is not a recipient identifier.

## Whole Experiment Boundary

Application orchestration owns `POST /admin/thought-process/experiments/full` and the read-only
`GET /admin/thought-process/experiments/template`. The request supplies a complete cognition input
and explicit contributor, Decision, and Action Execution adapter configurations. The response
contains one `full_experiment` execution record and ordered component envelopes. Execution detail
uses the same persisted component-call and provider-usage contracts as standalone experiments.
This is an isolated experiment capability, not a restoration of the legacy runtime full-run or
dry-run-commit endpoint.

Whole experiments reuse cognition composition, contributor/Decision rendering and validation, and
action dispatch/ordering. The execution path is finite: each configured contributor runs once,
Decision runs once, and Action Execution traverses the selected actions once. These adapters have
no tool loop or automatic retry. No provider-request or adapter-invocation allowance is configured
or enforced. Actual adapter invocations and provider calls are recorded independently, including
usage and concrete failure evidence. Fixture-only runs make no provider requests. A failure stops
dependent work and retains the completed component observations.

Action Execution realizes responses through tool-free adapters and the shared inspect path. It
cannot publish messages or invoke external tools. Its started input remains immutable; the full
Action result's separate `replay_input` captures realized boundary responses as explicit effect
fixtures for standalone replay. A failed or incomplete record without this capture requires an
explicitly authored fixture input. A full-run live action may generate text; a node replay of its
recorded effects is explicitly fixture execution. Neither path appends canonical history or
normal runtime usage, and snapshot cognition has no memory-search or embedding capability.

## Responsibility Boundaries

An event execution is owned by application orchestration. It records why work was observed, which
event facts it consumed or produced, and the component calls that occurred. It is an observation
record, not a queue item, worker claim, lease, or replay permission. Runtime event delivery owns
invocation; the generic event stream does not promise delivery ordering or restart replay.

A component call is owned by that thought-process component. Its inspection envelope contains the
typed input, input origin, rendered prompt, model/settings, output, elapsed time, nested provider
requests, error, and component-owned memory observations or changes. Inspection data is never
model input unless a caller explicitly supplies it as a new typed input.

Provider-call observations are owned by the provider adapter. They retain one entry per actual
request, including completed rounds before a later tool-loop error. Missing provider usage remains
`null`; a numeric zero means the provider explicitly reported zero.

## Runtime Lifecycle

Eligible ingress persists the canonical event and its source identity through the existing event
delivery boundary. Canonical persistence remains the gate: failure is explicit and prevents
publication or dependent recall projection. Projection failure does not roll back canonical
history; it produces visible repair state.

WebSocket input and scheduler notice input use the same event-delivery contract. The Scheduler
module owns production of `scheduler.notice`; application orchestration consumes it as a runtime
source event. The event is tagged `scheduler.notice`, `input`, and `type:scheduler_notice`.
`scheduler.fired` remains a separate scheduler audit fact. A broadcast subscriber must not create a
second scheduler input; the runtime consumer handles the original notice just like other inputs.

When runtime observes an eligible primary input, it serially invokes the thought process and
records an execution start observation. The execution record preserves source, consumed, and
produced event identities and the exact component observations. Delivery lag or invocation errors
are logged with the concrete execution/component identity. No polling of the execution table,
deadline timer, database worklist, worker claim, lease, restart replay, or automatic retry is part
of the contract.

Execution observation statuses are:

- `started`: a start was observed without a terminal observation; it is not worker liveness or
  permission to retry;
- `completed`: the thought process returned with selected actions; inspect each action result for
  its individual success or failure;
- `completed_no_action`: Decision intentionally selected no action;
- `failed`: execution reported a concrete error; this does not imply that earlier external effects
  were absent or rolled back;
- `budget_stopped`: a shared observation-store status for a request refused by an explicit
  allowance; workbench experiments do not produce this status.

Component observations use `started`, `completed`, `failed`, and `budget_stopped`. A recorded start
without a finish remains unfinished observation. An interrupted paid call or external effect is
not automatically replayed because its completion may be unknown; the observation record keeps
the known error or unknown usage without inventing a recovery disposition.

Runtime cognition receives an explicit execution/component-scoped capability from application
execution and passes it through concept retrieval and graph access into Gemini. Provider attempts
are recorded with nullable token usage, timing, and error observations. Snapshot cognition and
action paths intentionally have no embedding transport.

## Component Input Origins

Every standalone Decision or contributor input declares one origin:

- `captured`: copied from runtime with exact source event IDs;
- `imported`: loaded from a named saved record;
- `synthetic`: authored independently for an experiment;
- `edited`: changed from a named saved record;
- `runtime`: created inside normal runtime orchestration.

Origin labels describe provenance, not trust. Invalid or incomplete inputs fail before a provider
request. A Decision input is sufficient to run Decision directly; upstream cognition and
contributors are not prerequisites. A contributor input names exactly one contributor.

Cognition observations preserve the complete reusable input, including ordered `event_history` and
the captured snapshot. Every component envelope includes `memory_observations.reads` with the
capability kind, exact input, result (or null), and concrete error, plus `memory_changes.changes`
with the exact input and one of `intended`, `applied`, `failure` (with error), or `unknown` (with
reason). A successful memory mutation is never manufactured from an intention.

## Experiment Capabilities and Cost

Inspection of a saved execution is read-only and cannot invoke a provider. Live experiments use
the finite execution path described above, without call-limit configuration. Decision output and
generated token counts can vary; that variability does not create a recursive execution path or
justify an operator-managed request allowance.

Record actual adapter invocation counts and provider-reported usage for diagnostics. These are
observations, not limits. No dollar estimate is derived without an explicit pricing source and
pricing contract.

Experiment capabilities exclude canonical event append, runtime memory mutation, external
tools/messages, and normal runtime usage persistence. Tool-dependent experiments use explicit fixture
results; a missing fixture fails rather than falling through to the real tool.

## Standalone Decision CLI

The repository includes a complete Decision input and response fixture. From the repository root,
inspection needs neither a server nor a provider:

```bash
cd core
cargo run --offline --bin tsuki-core-rust -- \
  component inspect-decision \
  --input tests/fixtures/component-experiments/decision-input.json
```

The matching fixture run uses the same typed component contract, invokes the fixture adapter
once, and makes no provider request:

```bash
cd core
cargo run --offline --bin tsuki-core-rust -- \
  component run-decision \
  --input tests/fixtures/component-experiments/decision-input.json \
  --adapter fixture \
  --fixture tests/fixtures/component-experiments/decision-response.json
```

If pinned Cargo dependencies are not locally cached, run `cargo fetch --locked` once before using
`--offline`; dependency download is unrelated to an LLM/provider request. The run command emits a
serializable execution envelope with observed adapter invocations and calls. The fixture adapter
cannot access a provider. Missing files, invalid JSON, and unsupported configuration fail explicitly.

A Response API run requires the live `--model` and `--instructions` settings; it does not require
call-limit flags. The HTTP request carries the fixture response itself as
`configuration.adapter.response`; it never carries a server-local fixture path.

Contributor inspection and fixture execution use the same standalone contract. The contributor
input names exactly one contributor and this checked-in fixture response provides one source/text
contribution:

```bash
cd core
cargo run --offline --bin tsuki-core-rust -- \
  component inspect-contributor \
  --input tests/fixtures/component-experiments/contributor-input.json

cargo run --offline --bin tsuki-core-rust -- \
  component run-contributor \
  --input tests/fixtures/component-experiments/contributor-input.json \
  --adapter fixture \
  --fixture tests/fixtures/component-experiments/contributor-response.json
```

### Standalone cognition and action execution

Cognition accepts a complete `CognitionComponentInput`: an explicit origin, ordered event history,
and a snapshot containing fixed time context, recent/latest input, symbolization, concept candidates,
activation/recalled context, active contributor names, and available actions. It has no adapter or
provider configuration because it runs only from those captured values:

```bash
cd core
cargo run --offline --bin tsuki-core-rust -- \
  component inspect-cognition \
  --input tests/fixtures/component-experiments/cognition-input.json

cargo run --offline --bin tsuki-core-rust -- \
  component run-cognition \
  --input tests/fixtures/component-experiments/cognition-input.json
```

Action execution accepts typed selected actions and their action context. Its
`fixture_effects` replace only the external LLM/tool/message boundary; action validation, dispatch,
ordering, and prior-result sequencing still run through the shared executor:

```bash
cd core
cargo run --offline --bin tsuki-core-rust -- \
  component inspect-action-execution \
  --input tests/fixtures/component-experiments/action-execution-input.json

cargo run --offline --bin tsuki-core-rust -- \
  component run-action-execution \
  --input tests/fixtures/component-experiments/action-execution-input.json
```

The cognition and action files are state/effect fixtures, not fake LLM configuration. The Decision
and contributor `--fixture PATH` CLI option reads a response file and embeds its `{text, usage}`
payload before execution; no path is sent to HTTP or persisted in the experiment configuration.
All checked-in files under `core/tests/fixtures/component-experiments/` are synthetic, contain no
credentials or production event references, and use no live provider or external effect.

Standalone commands write one JSON result to standard output and diagnostics to standard error,
so a captured result can be inspected or imported without stripping runtime log lines. A failed
experiment still prints its failure envelope and exits nonzero.

Memory capability or canonical event-persistence failures are propagated before starting dependent
thought stages. Completed observations and concrete failure evidence remain inspectable; failures
are not substituted with empty recall, zero usage, or a successful memory mutation.

All four experiment POST routes return the existing wrapper:

```
{ execution: ExecutionRecord, result: ComponentExperimentEnvelope }
```

Decision and contributor requests contain `input` and LLM `configuration`; cognition and
action-execution requests contain only `input`. Every result envelope retains separate
`adapter_invocations.consumed` and per-call observations, including cognition and standalone
action execution (which have no LLM configuration or rendered prompt). No remaining allowance
or budget snapshot is part of an experiment envelope. Full and component configuration reject
the removed call-limit fields rather than retaining a compatibility layer.

## Delivery and Configuration

Runtime execution is driven by observed primary event delivery. There is no execution queue
configuration, claim lease, recovery deadline, worker ownership setting, or new environment
variable. Runtime settings remain in `config.toml`, while secrets remain environment variables.

Canonical event persistence and projection repair retain their separate guarantees: the canonical
event must be durable before publication or dependent recall work, while projection state is
repairable and does not rewrite canonical history.

The checked-in contract validator and Web behavior tests run independently of Rust/provider state.
Prepare the validator in an isolated environment, without installing into system Python:

```bash
tsuki_contract_env=$(mktemp -d /tmp/tsuki-contract-checks-XXXXXX)
python3 -m venv "$tsuki_contract_env/venv"
"$tsuki_contract_env/venv/bin/python" -m pip install --no-cache-dir --only-binary=:all: \
  -r api-specs/tests/requirements.txt
"$tsuki_contract_env/venv/bin/python" api-specs/tests/validate_contracts.py
node --test core/tests/web-workbench/debug_ui.test.mjs
```

`.github/workflows/test.yml` runs both checks in its `workbench-contracts` job, on backend and
API-specification changes, alongside the Rust suite. Web checks use mocked HTTP/storage/DOM and
the same checked-in typed inputs as the CLI examples; they do not imply live-browser, provider,
or production verification. Missing live-provider accounting must be shown as unknown rather
than inferred to mean a free fixture run.

## Administrative Inspection

The admin API previews event history through `POST /admin/thought-process/event-history` using only
`input`, `history_limit`, `history_cutoff_ts`, and `exclude_event_ids`; unknown fields are rejected.
It lists executions globally or through an explicit event reference and returns detail with
component calls, event references, per-call usage, and projection state. Execution inspection is
read-only; there is no completion-unknown disposition endpoint. Rerunning one saved component
creates an experiment; it does not silently rerun upstream components. The removed legacy full-run,
dry-run commit, and direct component-run paths are not API contracts.

## Compatibility Impact

breaking-by-default (no compatibility layer)
The execution-observation table is introduced by this change; no predecessor-schema migration or
compatibility path is part of the contract.
