# Event Execution Workbench API Contracts

Updated: 2026-09-12T19:11:35+09:00
State: final handoff recorded; Sol worker retired by explicit user direction.
Owner: main Astra in Herdr `w4:p2`; all prior `tsuki-event-store` ownership is released.
Reporting destination: main Astra in Herdr `w4:p2`.
Repository: `/home/kino/src/tsuki`, branch `main`, shared working tree.
Parent brief: [../brief.md](../brief.md).

## Assignment

Update `api-specs/openapi.yaml` to match the authenticated component experiment and projection
repair contracts already present in the shared Rust tree.

- Document persisted Decision and individual-contributor experiment POST routes at
  `/admin/thought-process/experiments/decision` and
  `/admin/thought-process/experiments/contributor`.
- Define exact typed input-origin, component input, experiment adapter/configuration, separate
  adapter-invocation accounting, finite `paid_provider_request` budget snapshot, nested provider
  observations with nullable usage, terminal envelope, and persisted execution response schemas.
  Do not call adapter invocations paid provider requests or represent unknown usage as zero.
- Document read-only projection repair list/detail and explicit retry routes at
  `/admin/projections/conversation-recall/repairs`,
  `/admin/projections/{projection_name}/events/{event_id}`, and the matching `/retry` suffix.
  Retry response outcomes are `projected`, `failed`, and `state_update_failed`; provider and state
  errors are nullable and distinct.
- Update the legacy component-run contract so it does not claim Decision/batch deliberation support
  after those unbudgeted paths were disabled. Preserve cognition/action only until their isolated
  endpoints are integrated in the later work item.
- Parse/validate the YAML offline and check the scoped diff. Do not run a server or provider.

## Ownership and Constraints

Worker-owned paths are only `api-specs/openapi.yaml` and this record. Server handlers, Rust DTOs,
docs, static UI, shared roots, status, staging, and commits remain orchestrator-owned. Reconcile
actual Rust field names before editing; use `apply_patch`; do not stage or commit.

## Reconciliation Checkpoint

- Confirmed repository `HEAD` is `21e7b75`; `api-specs/openapi.yaml` was clean before this work.
- The work record is the only initially untracked owned path. Existing shared Rust, config, fixture,
  UI, and documentation changes are outside this ownership and will remain untouched.
- The admin router exposes the two experiment routes and three projection routes behind
  `admin_auth_middleware`, using the `tsuki_admin_session` cookie. Experiment transport failures
  are `500`; completed, failed, and budget-stopped terminal envelopes are persisted `200`
  responses.
- Decision and contributor requests use `deny_unknown_fields`, typed `ComponentInputOrigin`, typed
  component input, and `ComponentExperimentConfig`. The result envelope records rendered prompt,
  adapter-invocation accounting, an optional finite `paid_provider_request` budget snapshot,
  nullable aggregate/per-provider usage, terminal state/output/error, and the persisted execution.
- Projection list requires `limit` in `1..=500`; detail/retry require exact projection and event
  path identifiers. Retry separates `projected`, `failed`, and `state_update_failed`, including
  nullable and distinct provider/state errors.
- The legacy component route still parses its historical superset request DTO, but runtime dispatch
  accepts only `cognition` and `action_execution`; `deliberation` and `decision` fail with `400` and
  direct callers to the persisted experiment routes.
- During implementation, the shared server contract disabled `/admin/thought-process/run`: it now
  returns `410 Gone` without making a provider request because the legacy full-pipeline experiment
  had no finite paid-provider-request budget. OpenAPI must not retain its former `200` claim;
  `/admin/thought-process/event-history` remains the read-only preview boundary.
- A coordinated DTO/schema update then added nullable `elapsed_ms` and `error` to
  `CallUsageRecord`/`ExecutionCallUsage`. The shared OpenAPI edit was already present on
  reconciliation and is preserved: both serialized fields are required-but-nullable,
  `elapsed_ms` is a non-negative `int64`, and a present `error` has `minLength: 1`. The database
  additionally rejects negative elapsed time and blank-after-trim errors and migrates existing
  rows with nullable columns.

## Delivered Contract

- Added cookie authentication for the changed admin operations via `AdminSessionAuth` and the
  actual `tsuki_admin_session` cookie name.
- Added both persisted component experiment operations and exact request/result schemas for input
  provenance, Decision/contributor inputs and outputs, adapter configuration, adapter-invocation
  limits/accounting, paid-provider-request snapshots, nullable token usage, nested provider calls,
  failure variants, terminal states, and persisted execution responses.
- Added projection repair list, exact conversation-recall detail, and explicit retry operations,
  including typed durable state and distinct nullable provider/state failure fields.
- Restricted the legacy component-run path enum and advertised request fields to cognition/action
  execution. Marked the legacy full thought-process run deprecated and replaced its former `200`
  response with the implemented `410` response.

## Offline Verification

All checks ran from `/home/kino/src/tsuki` at `HEAD 21e7b75`; no server, provider, or service ran.

- `python3 -c 'import yaml; ... yaml.safe_load(...)'` ->
  `yaml_ok 3.0.3 22 73`.
- Duplicate-key-aware PyYAML load -> `yaml_unique_keys_ok paths=22 schemas=73`.
- Recursive Python/PyYAML contract check ->
  `contract_ok paths=22 schemas=73 refs=resolved operation_ids=24`; this resolved every local
  `$ref`, checked unique operation IDs and path parameters, exact route responses/security,
  legacy exclusions, terminal states, paid-budget unit, nullable usage, and projection outcomes.
- Python `jsonschema` Draft 4 checks over an OpenAPI-nullable normalization ->
  `schema_examples_ok decision_request contributor_request nullable_usage terminal_envelope projection_retry`.
- Follow-up duplicate-key/ref/schema validation for `ExecutionCallUsage` ->
  `execution_call_usage_contract_ok refs=resolved elapsed_nullable_nonnegative_int64 error_nullable_nonempty paths=22 schemas=73`;
  nullable legacy/success values and a populated failed provider observation passed, while negative
  elapsed time and an empty error failed validation.
- `git diff --check -- api-specs/openapi.yaml` and an owned-path trailing-whitespace scan -> clean.
- Final owned status -> `M api-specs/openapi.yaml` and
  `?? .agent/tasks/event-execution-workbench/work/api-contracts.md`; no files are staged.

## Integration Handoff

Commit-ready owned paths:

- `api-specs/openapi.yaml`
- `.agent/tasks/event-execution-workbench/work/api-contracts.md`

No blocker remains in this work item. Shared Rust/server/docs/UI/status paths were inspected only
and remain orchestrator-owned.

## Final Retirement Handoff

The user explicitly retired all Sol agents on this task. This worker stopped implementation and
Git operations at a safe boundary, preserved the shared tree, did not stop any process, and now
releases all API, persistence, runtime, and projection ownership directly to main Astra `w4:p2`.
The previous `tsuki-event-orch` destination no longer owns this handoff.

### Exact related changed paths

Current API-contract handoff, not staged or committed at the last pre-retirement Git observation:

- `api-specs/openapi.yaml`
- `.agent/tasks/event-execution-workbench/work/api-contracts.md`

Previously serialized Sol-worker implementation paths, retained here so Astra can trace the DB/store
and runtime contracts without conversation history:

- `.agent/tasks/event-execution-workbench/work/execution-persistence.md`
- `.agent/tasks/event-execution-workbench/work/runtime-execution.md`
- `.agent/tasks/event-execution-workbench/work/projection-repair.md`
- `core/src/db.rs`
- `core/src/execution_store.rs`
- `core/src/event_store.rs`
- `core/src/conversation_recall_projection.rs`
- `core/src/application/debug_service.rs`
- `core/src/application/event_service.rs`
- `core/src/application/execution_service.rs`
- `core/src/application/pipeline_service.rs`
- `core/src/application/thought_process_service.rs`
- `core/src/main.rs` for the shared `execution_store` and `conversation_recall_projection`
  declarations
- `core/src/application/mod.rs` for the shared `execution_service` declaration

The latest coordinated paid-call observation addition specifically touches:

- `core/src/execution_store.rs`: nullable `CallUsageRecord.elapsed_ms` and `.error`
- `core/src/db.rs`: nullable columns, existing-table migration, insert/select mapping, non-negative
  elapsed validation, and non-blank error validation
- `api-specs/openapi.yaml`: required-but-nullable `ExecutionCallUsage.elapsed_ms` and `.error`

The original execution persistence was reported committed as `fbebd54`, runtime execution as
`41ccce9`, and projection repair was present at `21e7b75`. The last Git observation before the
retirement instruction was `HEAD 21e7b75`, with `api-specs/openapi.yaml` modified and this work
record untracked. Astra must reconcile current index/worktree state; this worker performs no further
Git inspection or mutation.

### Exact offline verification evidence

Persistence checkpoint, from `core/`:

- `CARGO_HOME=/tmp/tsuki-event-workbench-cargo-home CARGO_TARGET_DIR=/tmp/tsuki-event-workbench-target cargo test execution_store::tests --no-fail-fast`
  -> 11 passed, 0 failed, 93 filtered out after the final persistence corrections.
- `rustfmt --edition 2021 --check core/src/db.rs core/src/execution_store.rs` -> passed.

Runtime checkpoint, from `core/`, with the same `CARGO_HOME` and `CARGO_TARGET_DIR`:

- `cargo check --bin tsuki-core-rust --offline` -> passed; 65 warnings, with no runtime-owned
  `unused_must_use` or unused-variable warning.
- `cargo test --bin tsuki-core-rust execution_store::tests --offline -- --nocapture` -> 15 passed,
  0 failed, 114 filtered out.
- `cargo test --bin tsuki-core-rust application::execution_service::tests --offline -- --nocapture`
  -> 9 passed, 0 failed, 121 filtered out.
- `cargo test --bin tsuki-core-rust application::thought_process_service::tests --offline -- --nocapture`
  -> 24 passed, 0 failed, 106 filtered out.
- `cargo test --bin tsuki-core-rust application::debug_service::tests --offline -- --nocapture`
  -> 8 passed, 0 failed, 122 filtered out.
- `cargo test --bin tsuki-core-rust application::event_service::tests --offline -- --nocapture`
  -> 3 passed, 0 failed, 127 filtered out.

Projection checkpoint, from `core/`, with the same task-local Cargo paths:

- `cargo test --offline conversation_recall_projection::tests` -> 8 passed, 0 failed.
- `cargo test --offline application::event_service::tests` -> 4 passed, 0 failed.
- `cargo test --offline execution_store::tests` -> 19 passed, 0 failed.
- `cargo test --offline application::execution_service::tests` -> 11 passed, 0 failed.
- `cargo test --offline --bins` -> 172 passed, 0 failed total; the same unqualified command passed
  after the shared example-root declaration was added.
- Scoped rustfmt and repository `git diff --check` passed at that checkpoint.

API checkpoint, from repository root:

- PyYAML parse -> `yaml_ok 3.0.3 22 73`.
- Duplicate-key-aware PyYAML parse -> `yaml_unique_keys_ok paths=22 schemas=73`.
- Recursive local-reference/path/security/status assertions ->
  `contract_ok paths=22 schemas=73 refs=resolved operation_ids=24`.
- Nullable-normalized JSON Schema examples ->
  `schema_examples_ok decision_request contributor_request nullable_usage terminal_envelope projection_retry`.
- `ExecutionCallUsage` follow-up assertions ->
  `execution_call_usage_contract_ok refs=resolved elapsed_nullable_nonnegative_int64 error_nullable_nonempty paths=22 schemas=73`.
- `git diff --check -- api-specs/openapi.yaml` and owned-path trailing-whitespace scan -> passed.

All listed Cargo/API checks were offline and used test doubles or schema fixtures. No live provider,
graph, server, service, production data, ignored path, deployment, or process interruption was used.

### Pending operations and risks transferred to Astra

- No command, test, provider call, server, or background process started by this worker is running.
- Astra must reconcile the shared worktree/index, preserve concurrent non-Sol work, and decide the
  staging/commit boundary for the two API paths plus the coordinated DB/store observation addition.
- The runtime record still marks server lifecycle wake/drain integration and execution-scoped paid
  Gemini embedding accounting as parent completion items. Other workers may have active changes for
  them, so Astra must reconcile actual files before treating either as pending or complete.
- `core/src/debug_api.rs`, server routes, docs, UI, status, and deployment paths were never acquired
  by this API worker and require Astra-side integration review.
