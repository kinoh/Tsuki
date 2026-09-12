# Queue-free revision: API, fixtures and documentation

Updated: 2026-09-12T20:20+09:00
Role: worker; model gpt-5.6-luna; direct main Astra w4:p2. Shared /home/kino/src/tsuki main.
State: assigned, startup pending. Read top authorized revision in ../brief.md.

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
