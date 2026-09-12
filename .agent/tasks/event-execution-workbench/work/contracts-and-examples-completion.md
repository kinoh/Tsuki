# Contracts and Examples Completion

Updated: 2026-09-12T19:12:00+09:00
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

Updated: 2026-09-12T19:30:00+09:00
Worker/session: independent `gpt-5.6-luna`, Herdr pane `w4:p5`.
Reporting destination: main Astra in Herdr `w4:p2`.
Intent before consequential work: inspect the shared worktree and current Rust/API contract
surfaces, then complete only the owned OpenAPI/docs/fixture/contract-validation paths. Preserve
all pre-existing uncommitted changes; do not stage, commit, run providers, start services, or
edit non-owned implementation/UI/workflow files.
Current state: assignment resumed after Sol API/documentation ownership release; no command is
running from this worker.
Next action: reconcile current status and changed files, then patch the owned contract, fixture,
validation, and documentation files in small reviewable increments.
