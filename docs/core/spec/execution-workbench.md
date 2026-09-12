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
declare a finite `provider_request` budget. One unit is reserved immediately before an actual
chargeable LLM or paid embedding request. Tool-loop follow-ups each consume a unit, and concurrent
requests share the same atomic allowance. A refused reservation sends no request.

Adapter-invocation counts may also be shown for component diagnostics, but must be labeled as such
and must not be presented as the paid-request cap. No dollar estimate is derived without an
explicit pricing source and pricing contract.

Experiment capabilities exclude canonical event append, production memory mutation, external
tools/messages, and production usage persistence. Tool-dependent experiments use explicit fixture
results; a missing fixture fails rather than falling through to the real tool.

## Standalone Decision CLI

Inspection needs only a saved JSON input:

```bash
cd core
cargo run -- component inspect-decision --input /path/to/decision-input.json
```

An offline fixture run supplies both an input and a fixture. It performs no provider request:

```bash
cd core
cargo run -- component run-decision \
  --input /path/to/decision-input.json \
  --adapter fixture \
  --fixture /path/to/decision-fixture.json \
  --paid-call-budget 0
```

The command emits a serializable execution envelope. Missing files, invalid JSON, unsupported
configuration, and exhausted budgets fail explicitly.

## Administrative Inspection

The admin API lists executions globally or through an explicit event reference and returns detail
with component calls, event references, per-call usage, and projection state. Resolving a
`completion_unknown` execution is an explicit state-changing operator action. Rerunning one saved
component creates an experiment; it does not silently rerun upstream components.

## Compatibility Impact

breaking-by-default (no compatibility layer)
