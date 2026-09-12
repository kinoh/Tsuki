# Execution Workbench

## Responsibility Boundaries

An event execution is owned by application orchestration. It records why work exists, which event
facts it consumed or produced, its claim/recovery state, and the component calls that occurred.
The generic event stream does not own work delivery.

A component call is owned by that thought-process component. Its inspection envelope contains the
typed input, input origin, rendered prompt, model/settings, output, elapsed time, nested provider
requests, error, and component-owned memory observations or changes. Inspection data is never
model input unless a caller explicitly supplies it as a new typed input.

Provider-call observations are owned by the provider adapter. They retain one entry per actual
request, including completed rounds before a later tool-loop error. Missing provider usage remains
`null`; a numeric zero means the provider explicitly reported zero.

## Runtime Lifecycle

Eligible ingress performs one atomic transaction:

```
canonical event + pending runtime execution + source event reference
```

After commit, the event may be broadcast and projected. Failure before commit publishes nothing.
Projection failure does not roll back canonical history; it produces visible repair state.

WebSocket input and scheduler notice input use this same ingress transaction. The Scheduler module
owns production of `scheduler.notice`; application orchestration consumes it as a runtime source
event. The event is tagged `scheduler.notice`, `input`, and `type:scheduler_notice`, and the pending
execution points directly to that canonical event. `scheduler.fired` remains a separate scheduler
audit fact. A broadcast subscriber must not create a second scheduler input or control whether the
notice is processed.

A processor claims pending work, records consumed history references in their exact order, and
executes the shared component contracts. Terminal states are:

- `completed`: one or more selected actions completed;
- `completed_no_action`: Decision intentionally selected no action;
- `failed`: execution failed with a known non-completion result;
- `budget_stopped`: an explicit provider-request allowance prevented another request;
- `completion_unknown`: an interrupted external or paid effect may have completed.

Only stale `retryable` claims return to `pending`. An operator must resolve
`completion_unknown` as retry, confirmed completion, confirmed no-action, or confirmed failure and
provide a reason.

`execution.claim_lease_ms` is a required crash-recovery contract, not a provider latency timeout or
measurement-backed tuning value. The checked-in runtime policy is 60,000 ms: the operational goal
is to make work abandoned by a lost process visible for recovery one minute after its recorded
claim, replacing the previously unbounded stuck-running outcome. No provider-duration observation
supports using that number to cancel or retry a live request, so the single runtime drainer does
neither. It waits on ingress notification or the earliest persisted running-claim deadline rather
than polling.

Before entering the paid/provider or external-effect portion, the processor durably changes the
claim from `retryable` to `completion_may_be_unknown`. Therefore recovery at a lease deadline can
requeue preparation-only work, but an expired request that may still finish becomes
`completion_unknown` and is not claimable by another worker. A late result from the original claim
cannot overwrite that terminal recovery decision because terminal writes are claim-token and state
guarded.

Runtime cognition receives an explicit execution/component-scoped capability from application
execution and passes it through concept retrieval and graph access into Gemini. Provider attempts
are recorded with nullable token usage, timing, and error observations; if observation persistence
fails, the execution becomes `completion_unknown`. Snapshot cognition and action paths intentionally
have no embedding transport.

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

## Experiment Capabilities and Cost

Inspection of a saved execution is read-only and cannot invoke a provider. Live experiments must
declare a finite `paid_provider_request` budget. One unit is reserved immediately before an actual
chargeable LLM or paid embedding request. Tool-loop follow-ups each consume a unit, and concurrent
requests share the same atomic allowance. A refused reservation sends no request.

Adapter-invocation counts may also be shown for component diagnostics, but must be labeled as such
and must not be presented as the paid-request cap. No dollar estimate is derived without an
explicit pricing source and pricing contract.

Experiment capabilities exclude canonical event append, production memory mutation, external
tools/messages, and production usage persistence. Tool-dependent experiments use explicit fixture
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

The matching fixture run uses the same typed component contract, permits exactly one internal
adapter invocation, and makes no provider request:

```bash
cd core
cargo run --offline --bin tsuki-core-rust -- \
  component run-decision \
  --input tests/fixtures/component-experiments/decision-input.json \
  --adapter fixture \
  --fixture tests/fixtures/component-experiments/decision-response.json \
  --adapter-invocation-limit 1
```

If pinned Cargo dependencies are not locally cached, run `cargo fetch --locked` once before using
`--offline`; dependency download is unrelated to an LLM/provider request. The run command emits a
serializable execution envelope whose provider-request budget is `null` because the fixture
adapter cannot access a provider. Missing files, invalid JSON, unsupported configuration, and
exhausted limits fail explicitly.

A Response API run instead requires all live settings and both independently named limits:
`--model`, `--instructions`, `--provider-request-budget`, and
`--adapter-invocation-limit`. The provider-request limit counts each actual initial or tool-loop
follow-up transport; it is not the adapter-invocation count.

Contributor inspection and fixture execution use the same standalone contract. The contributor
input names exactly one contributor and this checked-in fixture response is empty, so the run
completes without producing an intent candidate:

```bash
cd core
cargo run --offline --bin tsuki-core-rust -- \
  component inspect-contributor \
  --input tests/fixtures/component-experiments/contributor-input.json

cargo run --offline --bin tsuki-core-rust -- \
  component run-contributor \
  --input tests/fixtures/component-experiments/contributor-input.json \
  --adapter fixture \
  --fixture tests/fixtures/component-experiments/contributor-response.json \
  --adapter-invocation-limit 1
```

The four checked-in files under `core/tests/fixtures/component-experiments/` are synthetic input
and fixture-adapter data only. They contain no production events, credentials, provider settings,
or external action results.

## Required Lease Configuration and Delivery

Runtime execution recovery requires `[execution].claim_lease_ms` in `core/config.toml`. It must be
positive and fit the signed 64-bit timestamp representation; startup rejects an invalid value.
The checked-in value is `60000` milliseconds. This is a recovery visibility contract, not a
provider timeout or a measured latency claim.

The container build copies both `core/config.toml` and `core/config.prod.toml`, merges the production
overlay over the base, and copies the merged output to `/app/config.toml`. The production overlay
does not replace `[execution]`, so the required base value is retained in the image. Compose passes
secrets and service settings through environment variables; the lease is non-secret file
configuration and is not an environment variable. The deployment workflow invokes the existing
Taskfile Docker build path, so no additional secret or CI variable mapping is required for this
setting.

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
component calls, event references, per-call usage, and projection state. Resolving a
`completion_unknown` execution is an explicit state-changing operator action. Rerunning one saved
component creates an experiment; it does not silently rerun upstream components. The removed
legacy full-run, dry-run commit, and direct component-run paths are not API contracts.

## Compatibility Impact

breaking-by-default (no compatibility layer)
The execution-observation table is introduced by this change; no predecessor-schema migration or
compatibility path is part of the contract.
