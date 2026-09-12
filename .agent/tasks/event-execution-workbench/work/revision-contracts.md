# Queue-free revision: API, fixtures and documentation

Updated: 2026-09-12T20:20+09:00
Role: worker; model gpt-5.6-luna; direct main Astra w4:p2. Shared /home/kino/src/tsuki main.
State: handed off; implementation complete pending main review/integration. Read top authorized revision in ../brief.md.

## Execution record

### 2026-09-12T20:31+09:00 — intent before contract edits

Confirmed `HERDR_ENV=1`, direct main target `w4:p2`, and exclusive ownership. The shared tree was
clean before this worker's edits. The first consequential operation is to remove queue-control
and completion-unknown control contracts from `api-specs/openapi.yaml`, the corresponding
validation assertions, and current owned specs; read-only inspection and projection-repair
contracts remain. Affected paths for this phase are the OpenAPI/AsyncAPI contracts, contract
validators, and owned current docs only. No Rust, static UI, fixtures, Git, staging, process, or
provider operation is part of this phase.

### 2026-09-12T20:35+09:00 — queue-control contract cleanup

Removed the completion-unknown POST and `CompletionUnknownResolutionRequest` from OpenAPI.
`ExecutionStatus` is now `started/completed/completed_no_action/failed/budget_stopped`; execution
records no longer expose eligible, claim, lease, attempt, recovery, or operator-disposition
fields. Component-call status is now `started/completed/failed/budget_stopped`. The validator now
rejects the removed route/schema/fields and requires the observation status sets (the new cognition
and action paths are required for the later API phase). Current specs now describe event delivery
as the invocation boundary and execution rows as observation-only; added
`docs/core/adr/observation-only-execution.md`. No Rust/static/fixture/Git/process/provider action
was taken. Next action: consume the concrete cognition/action shapes from `revision-components.md`
once published, then finish OpenAPI, fixtures, and validation.

### 2026-09-12T20:54+09:00 — component API, fixtures, and validator

Consumed p7's 2026-09-12T20:47 exact boundary decisions: contributor output is one
`{source,text}` contribution; `DecisionContext` excludes `deliberation_contributors`; user-reply
actions carry all four focus-pragmatic fields. Added cognition/action experiment routes and
schemas, complete snapshot/effect input shapes, action results, memory read/change status unions,
and terminal component envelopes. Decision/contributor envelopes retain separate adapter-call and
paid-provider-request accounting so finite cost consumption remains inspectable; cognition/action
envelopes intentionally omit LLM configuration and prompt fields. Embedded fixture response config
is validated without server-local paths. Added four cognition/action input/output fixtures and
updated Decision/contributor fixtures to typed outputs. The local pinned validator reports
`contract_ok paths=20 schemas=86 operations=22 fixtures=8 refs=resolved`. No Rust/static/Git,
staging, provider, server, or process operation was taken. Next action: finish docs exact-shape
examples and run independent YAML/fixture/contract checks plus scoped diff review.

### 2026-09-12T21:02+09:00 — HTTP wrapper and accounting clarification

Main clarified that all four experiment POST responses retain the existing
`{execution: ExecutionRecord, result: ComponentExperimentEnvelope}` wrapper. The cognition and
action request bodies remain input-only. Added `adapter_invocations` and nullable
`provider_request_budget` to both cognition/action result envelopes as well as the existing
Decision/contributor envelopes; cognition/action still omit only LLM configuration and rendered
prompt. No Rust/static/Git/staging/provider/server/process operation was taken.

### 2026-09-12T21:08+09:00 — final validation and handoff preparation

Added explicit AsyncAPI parsing/reference validation and action-effect semantic checks (one
fixture per selected action, matching names/indexes, exactly one output or error). The pinned
validator passed:
`/tmp/tsuki-contract-validation-fkxlsM/venv/bin/python api-specs/tests/validate_contracts.py` →
`contract_ok paths=20 schemas=86 operations=22 fixtures=8 refs=resolved` (only the existing
jsonschema RefResolver deprecation warning). Scoped `git diff --check` passed across all owned
API/docs/fixture/task paths. No Rust test was run because Rust/runtime work is outside ownership;
no staging or commit was performed. The following owned paths are ready for main review:
`api-specs/openapi.yaml`, `api-specs/asyncapi.yaml`, `api-specs/tests/validate_contracts.py`,
`core/tests/fixtures/component-experiments/*`, `docs/core/spec/{execution-workbench,overview,
module-model,thought-process-model}.md`, and `docs/core/adr/observation-only-execution.md`.

## Exclusive write ownership

api-specs/openapi.yaml, api-specs/asyncapi.yaml, api-specs/tests/*,
core/tests/fixtures/component-experiments/*, docs/core/spec/{execution-workbench,overview,
module-model,thought-process-model}.md, new docs/core/adr/observation-only-execution.md,
this record. No Rust/static/CI/Git mutations/subdelegation. Do not rewrite historical ADRs.

## Deliverable

Align schemas/docs/examples with the authorized queue-free correction. Remove execution claim/
lease/attempt/recovery/disposition contracts and completion-unknown POST. Observation status is
started/completed/completed_no_action/failed/budget_stopped (component excludes no-action).
Keep read inspection routes and conversation-recall projection repair. Do not conflate event
history or observation persistence with job scheduling; no restart replay/delivery guarantee.
Explain started as unfinished observation, not worker liveness. Preserve source/consumed/produced
event identities and exact input/prompt/output/provider usage/memory inspection.

Add cognition/action-execution standalone API, fixture pairs and offline CLI examples. Routes:
/admin/thought-process/experiments/{decision,contributor,cognition,action-execution}.
Concrete component request/envelope/CLI shapes are worker-owned in revision-components.md and
must be consumed from that record, not invented. LLM fixtures become embedded payloads (CLI can
read files); state/effect fixtures are separate and don't require fake LLM configuration.
Read docs/README.md and thought-process-model completely first. Preserve existing May 6 choice:
active contributors run, low-cost LLM selection is a studied future option, not required work.
Align example contracts with source/text contributions, typed Decision actions and reason per
spec. Main owns config/runtime implementation; execution.claim_lease_ms is removed, no new env.

Start with observation schema/control-route/docs cleanup while component shapes arrive, then
coordinate fixtures with Web worker through records/main. Strengthen API validation to reject
old control fields/routes and validate all actual fixtures. Use existing pinned /tmp Python venv
/tmp/tsuki-contract-validation-fkxlsM/venv if available (no system installs). No live services,
providers, ignored files, process stops. Follow worker/task-state/Herdr skills. Main owns commits;
record exact checks and release owned paths at handoff.
