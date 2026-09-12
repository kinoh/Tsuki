# Queue-free revision: Web workbench

Updated: 2026-09-12T20:20+09:00
Role: worker; model gpt-5.6-terra; direct main Astra w4:p2. Shared /home/kino/src/tsuki main.
State: active. Read top authorized revision in ../brief.md.

## Execution record

### 2026-09-12T20:24:50+09:00 — intent

Confirmed worker/Terra role, direct reporting target `w4:p2`, exclusive paths, and the
queue-free authorized revision in `../brief.md`. Read the Agent Coordination worker/task-state
references, Herdr skill, root repository rules, this assignment, and the component/API handoff
records. `HERDR_ENV=1` is set. Before editing static UI or tests, inspect their current queue
control, persistence, fixture, and standalone-component boundaries. The planned first change is
limited to removing queue/lease/operator-disposition UI and its Node assertions in the exclusive
paths, without inventing the pending cognition/action JSON contract. No Git mutation, provider
call, server start, fixture/API/Rust edit, ignored-path operation, or process operation is
planned.

### 2026-09-12T20:27:00+09:00 — queue-control removal checkpoint

Removed the persisted-execution completion-unknown disposition selector/reason/button, its
POST handler (`/admin/executions/{id}/completion-unknown`), handler registration, and
completion-unknown enablement from `core/static/debug_ui.html`. Execution labels now say only
what was observed: a recorded start with no finish is rendered as `finish not observed`, not as
an attempt or liveness signal. Projection repair remains intact because it is a separate
conversation-recall repair boundary. `core/static/monitor_ui.html` was inspected and contains no
queue/lease/operator controls, so it remains unchanged.

Added an offline Node assertion that static workbench markup contains the observation wording and
no old execution-control route/identifiers. An initial assertion incorrectly prohibited
`attempt_count` globally, but that field remains legitimately displayed for projection repair;
after narrowing it to `execution.attempt_count`, the final check passed: `git diff --check --
core/static/debug_ui.html core/static/monitor_ui.html core/tests/web-workbench/debug_ui.test.mjs`,
`node --check core/tests/web-workbench/debug_ui.test.mjs`, and
`node core/tests/web-workbench/debug_ui.test.mjs` (8 passed, 0 failed). No service, provider,
fixture, API, Rust, Git, or process operation occurred.

Next action: consume the concrete component JSON contract from `revision-components.md` or main,
then replace server-local fixture-path configuration and enable typed direct cognition/action
execution without a full-run prerequisite. The first request to main was submitted through Herdr
to `w4:p2`; delivery reported the main agent as working.

### 2026-09-12T20:27:56+09:00 — memory-observation verification

Added a mock-DOM offline test proving that persisted component inspection preserves actual memory
read observations and a change with `intended`, `applied: null`, and an explicit failure object.
The assertion reads the rendered metrics and confirms the values survive unchanged, so absent or
failed application is not silently presented as a successful/no-op write. Re-ran the scoped
verification command from the prior checkpoint; `node core/tests/web-workbench/debug_ui.test.mjs`
now passes 9/9. Concurrent non-owned changes are present in component/contracts/Rust/API/docs
paths and were neither read as a completion signal nor modified.

### 2026-09-12T20:39:00+09:00 — contract-integration intent

`../revision-components.md` now publishes the exact standalone request and
`ComponentExperimentEnvelope` shapes. The next implementation is limited to the owned static UI
and Node test: map cognition/action-execution to their direct endpoints; omit `configuration`
for their state/effect replays; accept all four component identities for saved/imported/edited
inputs; and replace fixture-path configuration with an embedded fixture response. The UI will
send the typed input unchanged and will not synthesize a model, paid budget, provider usage, or
state/effect result. It will label a browser edit as synthetic while retaining the supplied input
object verbatim. No HTTP server/API/Rust/fixture file modification, Git mutation, service start,
provider call, ignored-path operation, or process action is planned.

### 2026-09-12T20:36:47+09:00 — completed static handoff

Consumed the final component contract from `../revision-components.md` and completed the owned
UI/test paths. `debug_ui.html` now uses an embedded fixture response object
(`adapter: { kind: "fixture", response: ... }`), never a server-local fixture path. It maps all
four direct component controls to the contract routes: Decision, contributor, cognition, and
action execution. Cognition/action omit `configuration` entirely and hide adapter/model/budget
controls; their UI text states their snapshot/effect-fixture boundaries and that production
state/tools are not invoked. Decision/contributor retain the explicit finite-budget response API
form. Import/export supports cognition, `deliberation:<source>`, Decision, and action execution;
only LLM-backed experiments carry configuration. Loading a saved call, importing a file, and
editing input have distinct browser-visible source labels; edits explicitly say they are
synthetic and retain the supplied input JSON verbatim.

The old completion-unknown POST/disposition UI remains absent. Execution labels retain only
start/finish observations, including `finish not observed`; `monitor_ui.html` was confirmed to
have no queue/operator controls and is unchanged. Original-vs-rerun comparison remains, and the
inspection metrics render actual nullable usage plus memory read/change envelopes without
substituting zeros or successful writes.

Offline verification from `/home/kino/src/tsuki` passed: `git diff --check --
core/static/debug_ui.html core/static/monitor_ui.html core/tests/web-workbench/debug_ui.test.mjs`,
`node --check core/tests/web-workbench/debug_ui.test.mjs`,
`node core/tests/web-workbench/debug_ui.test.mjs` (12 passed, 0 failed), and
`node --test core/tests/web-workbench/debug_ui.test.mjs` (1 file passed, 0 failed). Tests cover
all four direct routes, saved/imported/edited typed input, no request on inspection/import/export,
embedded fixtures, budget stop/failure, nullable usage, all intended/applied/failure/unknown
memory statuses, no full-run route, and removal of old execution controls. No browser/server,
provider, production process, fixture/API/Rust file, ignored path, staging, commit, or process
operation was used. Other workers have concurrent uncommitted changes outside this ownership;
they were not modified.

State: complete for this work item's static HTML and Node-test ownership. Release to main:
`core/static/debug_ui.html`, `core/static/monitor_ui.html` (unchanged after inspection), and
`core/tests/web-workbench/debug_ui.test.mjs`; this record remains the durable handoff.

### 2026-09-12T20:37:32+09:00 — reporting outcome

Submitted the static handoff to main Astra `w4:p2` through `herdr agent prompt`; Herdr returned
`agent_prompted` with the main agent working. The report command accidentally contained a literal
ellipsis in a shell command substitution, which emitted `Could not find '...'`; it did not alter
any file or process, and the already-recorded explicit verification commands/results above are
the authoritative evidence. A plain-text correction without shell substitutions is the next and
final reporting action.

### 2026-09-12T20:37:32+09:00 — final report delivery

Submitted the plain-text correction to `w4:p2`; Herdr again returned `agent_prompted` with the
main agent working. It identifies this record as the source of the full handoff, says the scoped
Node suite passed 12/12, and releases the owned static/test paths. No follow-up is required from
this worker unless main identifies a contract-only issue.

### 2026-09-12T20:37+09:00 — post-handoff HTTP clarification (awaiting implementation authorization)

The user clarified that every standalone POST response is the wrapper
`{ execution: ExecutionRecord, result: ComponentExperimentEnvelope }`, rather than an envelope
as the top-level JSON value. `adapter_invocations` and nullable `provider_request_budget` remain
in `result`; cognition/action omit configuration/rendered prompt and have no provider calls.
The released static runner currently expects the envelope at top level, so it must be adjusted to
read `response.result` for component state/output/calls/memory/budget and preserve
`response.execution` for observation/comparison/list refresh. Its mock HTTP tests need matching
wrapper fixtures. This is a concrete static-UI follow-up, but no code has been changed because
the applicable repository rule requires an explicit user request using `やって` before starting
code changes. Main is wiring the exact handlers independently.

### 2026-09-12T20:38+09:00 — wrapper-correction intent

The user explicitly authorized this bounded correction. Update only the owned static UI and Node
mock tests so each experiment POST treats the top-level response as
`{ execution: ExecutionRecord, result: ComponentExperimentEnvelope }`. Read all component state,
output, errors, calls, adapter invocations, and nullable provider-request budget from `result`.
Keep `execution` as the saved observation in the direct result/comparison and use its ID to
refresh the selected observation without fabricating execution status. Cognition/action remain
configuration-free and have no provider calls. Replace every mock experiment success/failure with
the wrapper and raise the scoped offline suite from 12 to at least 12 passing checks. Affected
paths are only `core/static/debug_ui.html`,
`core/tests/web-workbench/debug_ui.test.mjs`, and this record. No Rust/API/fixture/Git/provider/
server/process action is planned.

### 2026-09-12T20:45:32+09:00 — wrapper-correction handoff

Completed the bounded wrapper correction in the owned UI/test paths. `runComponent` now rejects a
missing top-level execution observation or execution ID, takes the component envelope only from
`response.result`, and rejects missing `adapter_invocations` or nullable
`provider_request_budget` fields. It displays the complete `{ execution, result }` wrapper for a
direct run and keeps the same wrapper under `rerun` in original-vs-rerun comparison. Execution is
therefore retained as a saved observation rather than mistaken for the component result. State,
output, errors, adapter invocations, budget, calls, and memory fields come only from `result`.
Cognition/action still have no configuration and report no provider calls; Decision/contributor
surface their exact adapter-invocation and nullable budget observations without coercion.

Every mock POST response now uses the exact wrapper. The offline suite asserts direct wrapped
Decision/contributor/cognition/action calls, response-result accounting, execution preservation
in direct output and comparison, and the prior import/export/inspection/memory/queue-free
behaviors. Verification from `/home/kino/src/tsuki` passed: `git diff --check --
core/static/debug_ui.html core/static/monitor_ui.html core/tests/web-workbench/debug_ui.test.mjs`,
`node --check core/tests/web-workbench/debug_ui.test.mjs`,
`node core/tests/web-workbench/debug_ui.test.mjs` (12 passed, 0 failed), and
`node --test core/tests/web-workbench/debug_ui.test.mjs` (1 file passed, 0 failed). Scoped static
search found no old fixture-path or completion-unknown/operator-disposition control; the only
`result.state` references are the intentional `response.result` envelope reads. No commit,
staging, provider, server, fixture/API/Rust edit, ignored-path operation, or process operation
occurred. Main/other-worker changes remain concurrent and outside this ownership.

State: complete; release the same static/test paths to main. Report this wrapper-correction
handoff directly to `w4:p2` through Herdr.

### 2026-09-12T20:45:32+09:00 — wrapper release report delivery

Verified `HERDR_ENV=1` and submitted the wrapper-correction release to main Astra `w4:p2` with
`herdr agent prompt`. Herdr returned `agent_prompted` and main was working. The message identifies
the wrapper split, direct/comparison preservation of `execution`, result-only accounting, the
12/12 scoped Node result, and this record. No further action is pending for this worker unless a
static-contract issue is reported.

## Exclusive write ownership

core/static/debug_ui.html, core/static/monitor_ui.html, core/tests/web-workbench/debug_ui.test.mjs,
this record. No Rust, API schemas, fixtures, docs, Git mutations or subdelegation.

## Deliverable

Remove job scheduling/claims/leases/recovery/operator-disposition UI; execution records are
observations, not work items. Status started means start recorded and no finish yet; it is not
proof a process remains alive. Remove completion-unknown POST UI. Preserve execution list/detail,
source/component/provider inspection, nullable usage, original-vs-rerun, projection repair.
Add cognition and action-execution standalone controls without a full-run prerequisite. All four
component categories accept saved/imported/edited typed input; synthetic edits must be labeled.
Use embedded LLM response fixtures rather than server-local paths; fixtures must survive export/
import. Cognition/action use state/effect fixtures and do not silently invoke paid providers or
production tools/state. Do not require LLM model/budget fields for a non-LLM state replay.

Routes: /admin/thought-process/experiments/{decision,contributor,cognition,action-execution}.
Stateful request/envelope and revised Decision/contributor shape will be published EARLY in
revision-components.md by its Terra owner. Read it before implementing dependent requests. Main
owns HTTP. Start with queue-UI removal and tests, then integrate the recorded component contract;
ask main for exact missing shapes rather than inventing them. Fixture examples are owned by Luna
revision-contracts; coordinate via main/records and do not overwrite fixtures.

Show actual memory read/change data, including intended vs applied and failures/unknowns. Do not
render absent observations as no changes or zero cost. Preserve per-component responsibility.
Use built-in Node/mock HTTP/DOM/storage tests; cover all direct runs, no requests on inspection/
import/export, budget stop and failure, memory fields, nullable usage and no old control routes.
No browser/server/provider/production launch, ignored paths or existing process stops. Read skill
worker/task-state/Herdr and repo rules. Main owns commits. Record exact results and release paths.
