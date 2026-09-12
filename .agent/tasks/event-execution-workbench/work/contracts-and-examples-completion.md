# Contracts and Examples Completion

Updated: 2026-09-12T19:25:32+09:00
State: assigned; start after retired Sol workers release API and documentation files.
Role/model: independent worker, `gpt-5.6-luna`.
Owner: new `tsuki-contract-examples` session; pane/start confirmation pending.
Reports to: main Astra in Herdr `w4:p2` directly. No orchestrator or further delegation.
Repository: `/home/kino/src/tsuki`, shared `main`, starting HEAD `21e7b75`.
Requirements/authorization: [../brief.md](../brief.md), including team-replacement revision.

## Bounded assignment

Complete the existing API/docs/fixture draft for the implemented Decision/contributor experiment,
execution inspection and projection repair contracts. Prior API verification and retirement
handoff are in [api-contracts.md](api-contracts.md); do not repeat every completed inspection.

- Reconcile changed Rust DTOs/route signatures with OpenAPI. Preserve required nullable timing,
  usage and errors, actual paid request units and distinct terminal outcomes.
- Create a checked-in repeatable contract validation command from the prior ad-hoc validations;
  use installed YAML tooling (read-only Python use is fine, no installation into system Python).
- Validate checked-in Decision fixture shapes and provide a contributor input/response example
  matching the same offline CLI path. Keep examples no-action/fixture-only, no production data.
- Make documented inspect/run commands exactly match CLI; use the explicit binary name where
  needed. Do not claim commands were executed until they were. Main will coordinate a compiled
  CLI checkpoint; until then fixture/contract/doc work proceeds independently.
- Document required execution lease config and inspect CI/container/config propagation read-only.
  Report concrete missing delivery updates to main; no inferred measured tuning claims.
- Main will remove unsafe legacy component/dry-run-commit execution routes. Update their contracts
  only after the actual route change; do not invent new cognition/action endpoints ahead of code.

## Exclusive write ownership

- `api-specs/openapi.yaml`
- `docs/core/spec/execution-workbench.md` (read docs/README.md before changes)
- `core/tests/fixtures/component-experiments/`
- New `api-specs/tests/` contract validation files.
- This work record.

No Rust, static UI, shared state records, index, staging, commits, or workflow edits. Existing
uncommitted API/docs/Decision fixtures are assigned work to preserve and finish, not unrelated
changes to discard. Main owns final scope decisions and serialized commits.

## Verification and handoff

Read AGENTS and coordination worker/task-state instructions. Use apply_patch. No ignored paths,
.env, production/server/provider calls or process stops. For authorized offline CLI checks use
`CARGO_HOME=/tmp/tsuki-event-workbench-cargo-home` and
`CARGO_TARGET_DIR=/tmp/tsuki-event-workbench-target` from core, after main's checkpoint signal.
Report exact checks and unverified boundaries; release owned files to main when done.

## Active worker state

Updated: 2026-09-12T19:25:32+09:00
Worker/session: independent `gpt-5.6-luna`, Herdr pane `w4:p5`.
Reporting destination: main Astra in Herdr `w4:p2`.
Intent before consequential work: inspect the shared worktree and current Rust/API contract
surfaces, then complete only the owned OpenAPI/docs/fixture/contract-validation paths. Preserve
all pre-existing uncommitted changes; do not stage, commit, run providers, start services, or
edit non-owned implementation/UI/workflow files.
Current state: main reports the corrected graph scope interface is accepted, the combined offline
Cargo suite passed, and the main binary passed 168/168. The legacy routes and predecessor
`ensure_execution_call_observation_columns` migration/test are removed; current schema behavior is
breaking-by-default with no migration support. No command is running from this worker.
Next action: release the updated owned spec and work record to main Astra; no further implementation
is pending in this bounded assignment.

### Verification update

Decision inspection verification: the documented Decision inspection command completed successfully
with task-local `CARGO_HOME=/tmp/tsuki-event-workbench-cargo-home` and
`CARGO_TARGET_DIR=/tmp/tsuki-event-workbench-target`. It ran no server/provider and emitted the
expected synthetic input plus rendered prompt. The build emitted existing dead-code warnings,
including legacy route DTO warnings; no command remains running.

Decision fixture run verification: the documented Decision fixture run completed successfully with the
same task-local Cargo roots. It returned `state=completed`, `actions=[]`, one consumed adapter
invocation, `provider_request_budget=null`, and one fixture call with reported token usage. No
server, provider, or production state was accessed; no command remains running.

Contributor inspection verification: the documented Contributor inspection command completed successfully
against `contributor-input.json` with the same task-local Cargo roots. It preserved the synthetic
origin and rendered the named `curiosity` contributor template without starting a server or
provider. Main additionally confirmed that the legacy thought-process run, component-run, and
dry-run-commit routes are now removed, and that event-history uses the renamed strict
`ThoughtProcessEventHistoryRequest` shape; OpenAPI cleanup remains pending this route/DTO diff.

Contributor fixture run verification: the documented Contributor fixture run completed successfully with
`state=completed`, component `deliberation:curiosity`, an empty contribution output, one consumed
adapter invocation, `provider_request_budget=null`, and one call with `usage=null`. It made no
provider request and no external action; no command remains running.

Contract validator verification: `python3 api-specs/tests/validate_contracts.py` completed successfully:
`contract_ok paths=19 schemas=66 operations=21 fixtures=4 refs=resolved`. The checked-in command
rejects duplicate YAML keys, resolves local references, checks unique operation IDs/path
parameters, verifies removed legacy routes/schemas, validates the strict event-history request,
terminal/budget/nullable usage contracts, and validates all four synthetic fixture files.

## Completion handoff

Updated: 2026-09-12T19:25:32+09:00

Completed owned changes:

- `api-specs/openapi.yaml`: removed the three deleted legacy thought-process paths and their
  obsolete run/commit/component schemas; changed event-history to
  `ThoughtProcessEventHistoryRequest` with only `input`, `history_limit`, `history_cutoff_ts`,
  and `exclude_event_ids`, strict unknown-field rejection, and admin session security.
- `docs/core/spec/execution-workbench.md`: added exact Decision and contributor inspect/run CLI
  commands, fixture provenance/no-action behavior, required lease configuration and observed
  container/CI propagation, and the current admin inspection boundaries.
- `api-specs/tests/validate_contracts.py`: checked-in offline validator for OpenAPI uniqueness,
  references, path/route/schema contracts, nullable usage and budget units, terminal outcomes,
  projection outcomes, and fixture examples.
- `core/tests/fixtures/component-experiments/contributor-input.json` and
  `contributor-response.json`: synthetic named-contributor input and empty fixture response.

Exact verification completed:

- `CARGO_HOME=/tmp/tsuki-event-workbench-cargo-home CARGO_TARGET_DIR=/tmp/tsuki-event-workbench-target cargo run --offline --bin tsuki-core-rust -- component inspect-decision --input tests/fixtures/component-experiments/decision-input.json` — passed.
- Same task-local Cargo roots with `component run-decision ... --adapter fixture ... --adapter-invocation-limit 1` — passed; completed no-action output, one adapter invocation, no provider budget.
- Same task-local Cargo roots with `component inspect-contributor --input tests/fixtures/component-experiments/contributor-input.json` — passed.
- Same task-local Cargo roots with `component run-contributor ... --adapter fixture ... --adapter-invocation-limit 1` — passed; completed empty contribution, no provider budget.
- `python3 api-specs/tests/validate_contracts.py` — `contract_ok paths=19 schemas=66 operations=21 fixtures=4 refs=resolved`.
- `git diff --check` over all owned changed paths — passed.

Observed delivery status and boundary:

- `core/config.toml` contains required `[execution].claim_lease_ms = 60000`; startup validates it
  as positive and signed-64-bit-compatible. `core/config.prod.toml` leaves this section inherited
  from the base; `docker/core/Dockerfile` merges both files and copies the merged config into the
  runtime image. Compose and deploy CI carry secrets only; no lease-specific environment mapping
  is required.
- `api-specs/tests/validate_contracts.py` is not yet invoked by `.github/workflows/test.yml`; this
  is a concrete CI follow-up for main, outside this worker's workflow ownership.
- No live provider, server, graph, production data, or external action was used. No full Rust test
  was started by this worker; main supplied the combined offline Cargo checkpoint and the
  `cargo test --offline --bin tsuki-core-rust` main-binary result of 168/168.

Owned files are now ready for main Astra `w4:p2` to integrate. This worker performed no staging,
commit, process stop, or non-owned edit; no command is running.

Final local recheck repeated the validator successfully with the same `contract_ok paths=19
schemas=66 operations=21 fixtures=4 refs=resolved` result, confirmed no trailing whitespace in
new files, and passed `git diff --check` for modified owned files. The earlier hand-entered future
clock labels in this record were corrected above; the exact verification outcomes are retained,
but those labels were not evidence from `date`.

Current record timestamp: 2026-09-12T19:25:32+09:00, obtained from `date --iso-8601=seconds`.

Main's latest handoff, recorded without assigning an inferred command timestamp: the combined
offline Cargo suite passed and the main binary passed 168/168; the graph-scope interface was
accepted. The predecessor `ensure_execution_call_observation_columns` migration and test were
removed. The execution-observation table is introduced by this unreleased change, the schema is
breaking-by-default, and no migration support is claimed. Null timing/error roundtrip and
negative-time/blank-error rejection are verified by main's checkpoint.

Final verification timestamp: 2026-09-12T19:27:06+09:00 from `date --iso-8601=seconds`.
At that check, `python3 api-specs/tests/validate_contracts.py` returned
`contract_ok paths=19 schemas=66 operations=21 fixtures=4 refs=resolved`, and owned modified
files passed `git diff --check`.

## Main integration and delivery

2026-09-12T19:30:37+09:00 — Main accepted the released contracts, docs and four CLI fixtures.
The validator passes both with the existing local Python packages and in a fresh isolated venv
at `/tmp/tsuki-contract-validation-fkxlsM/venv` using the exact dependency versions now pinned in
`api-specs/tests/requirements.txt`. No system Python installation occurred. The validator emits
the same `contract_ok paths=19 schemas=66 operations=21 fixtures=4 refs=resolved` result; the newer
pinned jsonschema emits a non-failing RefResolver deprecation warning. Main adds a CI job with an
isolated Python environment, Node 24, contract/fixture checks, Web tests and `api-specs/**` path
triggers. GitHub Actions execution remains unverified locally; workflow structure is checked.
