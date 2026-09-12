# Execution Persistence Work Item

Updated: 2026-09-12T17:20:40+09:00
State: commit-ready; implementation and focused offline verification complete.
Owner: `tsuki-event-store`, independent `gpt-5.6-sol` worker in Herdr `w4:p5`.
Role/model: independent worker, `gpt-5.6-sol` because durable claim, recovery, and unknown-side-effect semantics require a coherent transactional design.
Reporting destination: orchestrator `tsuki-event-orch` in Herdr `w4:p6`.
Repository: `/home/kino/src/tsuki`, branch `main`, shared working tree.
Skill: `/home/kino/.codex/skills/agent-coordination/SKILL.md` using the worker role.
Parent brief: [../brief.md](../brief.md).

## Assignment

Implement the durable persistence substrate for event execution and component inspection.

- Add explicit execution, component-call, source/consumed/produced event-reference, usage, and projection-state records with typed Rust representations.
- Support atomic claiming of pending eligible execution work, status transitions, lease/restart recovery, and explicit terminal states including completed-with-no-action, failed, budget-stopped, and completion-unknown.
- A stale running claim must never silently become retryable when a paid call or external side effect may already have completed. Represent the uncertainty and require an explicit operator disposition.
- Preserve exact source/consumed/produced event IDs; do not infer causality from timestamps.
- Record unknown usage as unknown rather than zero. Include a call kind that can represent both LLM and embedding calls.
- Add focused offline DB/store tests for claim exclusivity, stale-claim recovery, no-action completion, unknown completion, event-reference persistence, and unknown usage.
- Fail fast on invalid transitions and log errors with execution/component/call identities at the application boundary exposed by this work.

## File Ownership and Integration Boundary

Worker-owned:

- `core/src/db.rs` for schema and low-level persistence changes.
- New top-level execution persistence/model files under `core/src/`, with names chosen to make responsibility explicit.
- Focused unit/integration test files needed only for this persistence substrate.
- This work record.

Orchestrator-owned/shared; do not edit without first reporting the need:

- `core/src/main.rs`, `core/src/cli.rs`, `core/src/app_state.rs`, `core/src/server_app.rs`.
- `core/src/application/mod.rs`, `core/src/application/pipeline_service.rs`, `core/src/application/event_service.rs`, `core/src/application/thought_process_service.rs`.
- `core/static/debug_ui.html`, `api-specs/*`, `docs/*`, `.agent/tasks/event-execution-workbench/status.md`.

Design the persistence API so the orchestrator can wire it through the shared files. New module declarations in shared module roots must be left as an explicit integration note rather than edited.

## Constraints

- Read root `AGENTS.md`, `core/AGENTS.md`, the parent brief, task-state reference, and worker-role reference before editing.
- Use `apply_patch`. Do not read or operate on ignored files, `.env`, production data, or secrets.
- Do not run live providers, servers, production tasks, or integration scenarios.
- Use task-specific fresh `/tmp` paths for DB tests; do not reuse repository ignored data.
- The shared Git index/HEAD is serialized by the orchestrator. Do not stage or commit until the orchestrator explicitly tells you to; report a coherent checkpoint and wait.
- Preserve unrelated concurrent changes. Before each edit and verification, inspect the paths you own for overlapping modifications.

## Completion Evidence

Update this record with changed paths, transition guarantees, exact offline test commands/results, uncommitted files, and any integration requirements. Report to `tsuki-event-orch`; do not send scope or final reports directly to the director.

## Execution State

- Actual startup HEAD: `1ae556d`; owned paths were clean at 2026-09-12T15:40:24+09:00.
- Confirmed worker role/model and reporting destination; no staging or commit is authorized yet.
- Observed: `core/src/db.rs` owns all current libSQL schema and operations through one mutex-guarded connection; no existing execution claim or database-focused tests exist. Existing usage rows already retain token fields as nullable values, but do not correlate calls to executions/components or distinguish LLM from embedding calls.
- Decision: add `core/src/execution_store.rs` as the typed persistence/application boundary and extend `core/src/db.rs` with its schema and atomic SQL. The orchestrator must declare `mod execution_store;` in the shared crate root.
- Decision: operational claim times use explicit Unix milliseconds, avoiding timestamp-string ordering assumptions and allowing fixed-clock tests. Event causality uses stored IDs and explicit `source`/`consumed`/`produced` relations only.
- Decision: before a paid call or external side effect, the claimant must checkpoint recovery safety as `completion_may_be_unknown`. Stale recovery turns such executions into terminal `completion_unknown`; only an explicit operator disposition may retry or finalize them. Stale `retryable` work is requeued.
- Intended owned edits: `core/src/db.rs`, new `core/src/execution_store.rs`, and this work record. Focused offline tests will live with the new store module and use a fresh task-specific `/tmp` database path.
- New integration requirement from the orchestrator: expose `ExecutionStore::persist_event_with_execution(&self, event: &Event, execution: NewExecution, source_reference: NewExecutionEventReference) -> DbResult<PersistedEventExecution>`. It will validate exact execution/event ID agreement, require a source reference without a component call, then insert the canonical event, pending execution, and source reference in one transaction using ordinary `INSERT` failure semantics.
- Verification addition: force both execution-insert and reference-insert failures after the event insert and prove the transaction leaves no partial event or execution.
- Coordination check: the component worker ran a repository-wide formatter once while these files were open. Rechecked `git status`, the complete owned diff, and `git diff --check`; only mechanical formatting of this worker's additions was present, with no foreign semantic edit or whitespace error. The component worker is now restricted to its owned files.
- Implemented in owned files: typed execution/component-call/event-reference/per-call-usage/projection records; pending/running and explicit terminal transitions; single-statement exclusive claim; lease renewal; risk-aware stale recovery; explicit completion-unknown disposition; inspect/list APIs; identity-rich store-boundary error logs; and atomic canonical event + pending execution + source-reference persistence with rollback reporting.
- Added focused offline tests for atomic ingress success/rollback/mismatch, multi-connection claim exclusivity, stale recovery and disposition, no-action and unknown terminal states, exact event references, nullable usage for LLM/embedding calls, component inspection, and projection repair state.
- Orchestrator added the required shared `mod execution_store;` declaration to `core/src/main.rs`; that shared file remains orchestrator-owned and is intentionally not part of this worker's changes.
- Owned `rustfmt --edition 2021 core/src/db.rs core/src/execution_store.rs` completed; `git diff --check` passes.
- First focused command without the prepared Cargo home failed before compilation because the sandbox could not write `/home/kino/.cargo`; its escalated retry was explicitly stopped by this worker when the orchestrator supplied the task-local Cargo paths. Neither attempt ran tests.
- Focused command `CARGO_HOME=/tmp/tsuki-event-workbench-cargo-home CARGO_TARGET_DIR=/tmp/tsuki-event-workbench-target cargo test execution_store::tests --no-fail-fast` then compiled and passed all 11 persistence tests (11 passed, 0 failed, 93 filtered out). It reported existing/general dead-code and unused-result warnings, with no test failure.
- After that pass, this worker made three small owned corrections: preserve `started_at_ms` when an operator confirms an unknown completion, preserve the earlier unknown reason until a retried execution finishes, and extend mismatch coverage to the event ID.
- Resume reconciliation: actual HEAD is now `ce55331`; owned changes remain unstaged/uncommitted, `core/src/main.rs` still has the orchestrator-owned `mod execution_store;`, and unrelated current changes are confined to orchestrator/other-worker paths. No foreign semantic edit was found in `core/src/db.rs` or `core/src/execution_store.rs`.
- Final focused rerun by `tsuki-event-orch` after those SQL/test corrections used `CARGO_HOME=/tmp/tsuki-event-workbench-cargo-home CARGO_TARGET_DIR=/tmp/tsuki-event-workbench-target cargo test execution_store::tests --no-fail-fast` from `core/`: 11 passed, 0 failed, 93 filtered out. This is the final post-change test evidence.
- A later worker invocation ran scoped rustfmt successfully but invoked Cargo from the repository root, so Cargo failed before compilation with `could not find Cargo.toml`; it did not supersede the orchestrator's successful post-change rerun.
- Final static checks: `rustfmt --edition 2021 --check core/src/db.rs core/src/execution_store.rs` passed; `git diff --check -- core/src/db.rs core/src/execution_store.rs core/src/main.rs .agent/tasks/event-execution-workbench/work/execution-persistence.md` passed; the owned files are not staged.
- Commit-ready owned paths: `core/src/db.rs`, `core/src/execution_store.rs`, `.agent/tasks/event-execution-workbench/work/execution-persistence.md`. Required shared integration already present: `core/src/main.rs:13` declares `mod execution_store;` and remains orchestrator-owned.
- Integration contract: runtime ingress should call `ExecutionStore::persist_event_with_execution(&self, event: &Event, execution: NewExecution, source_reference: NewExecutionEventReference) -> DbResult<PersistedEventExecution>` and publish only after success. Claimants must set `RecoverySafety::CompletionMayBeUnknown` before a paid call or external effect and restore `Retryable` only after its result is durably recorded.
- No further worker action is pending. Staging and commit remain exclusively with `tsuki-event-orch`.
- No live provider, server, production data, or integration scenario has been used.
