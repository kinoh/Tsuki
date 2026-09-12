# LLM Call Accounting Work Item

Updated: 2026-09-12T17:27:36+09:00
State: ready for orchestrator commit; focused offline verification passed.
Owner: `tsuki-component-lab`, independent `gpt-5.6-terra` worker in Herdr `w4:p7` (ownership transferred by the continuation prompt).
Role/model: independent worker, `gpt-5.6-terra`; this is a bounded continuation of the component worker's call-observation contract.
Reporting destination: orchestrator `tsuki-event-orch` in Herdr `w4:p6`.
Repository: `/home/kino/src/tsuki`, branch `main`, shared working tree.
Skill: `/home/kino/.codex/skills/agent-coordination/SKILL.md` using the worker role.
Parent brief: [../brief.md](../brief.md).

## Assignment

Make Response API accounting complete across tool loops and preserve per-provider-call inspection data for later execution persistence.

- Count and record every provider LLM call made by `ResponseApiAdapter::respond`, including the initial call and each tool-loop follow-up, rather than only the final response.
- Expose a typed per-call trace with ordinal, provider response ID when available, elapsed time, usage with nullable fields, and explicit error. Overall adapter errors must retain completed/failed call observations rather than discarding them.
- Keep existing aggregate response usage coherent: sum only known quantities and represent an unknown/partially unknown quantity explicitly rather than manufacturing zero.
- Call the injected usage recorder once for every successful provider response that reports usage, with the actual response ID. A recorder failure must be logged with the response identity and must not erase the call observation.
- Update the component workbench's adapter-result mapping so it can expose provider-call observations when available while preserving strict fixture behavior and one adapter-call budget semantics.
- Add offline pure/test-double regression coverage for multiple LLM rounds, unknown/partial usage, per-round recorder calls, and a failed follow-up retaining earlier call evidence. Do not make network/provider calls.

## File Ownership and Integration Boundary

Worker-owned:

- `core/src/llm.rs`.
- Minimal directly required edits and tests in `core/src/application/thought_process_service.rs` for the call-observation mapping.
- This work record.

Orchestrator/shared; do not edit:

- `core/src/db.rs`, `core/src/execution_store.rs`, `core/src/main.rs`, `core/src/cli.rs`.
- `core/src/app_state.rs`, `core/src/server_app.rs`, other application services, UI/API specs, docs, and overall status.

## Constraints

- Re-read the parent brief and this record; prior component context may be reused because this work directly continues its call contract.
- Use `apply_patch`; preserve concurrent persistence changes and inspect overlap before every edit.
- Do not run live providers or production services. Dependency downloads are authorized only as test preparation.
- Do not stage or commit; the orchestrator serializes Git operations.
- Until the persistence worker reaches a coherent checkpoint, run only child-module-disabled Rustfmt/diff checks on owned files. The orchestrator will explicitly announce when focused Cargo tests are safe.

## Completion Evidence

Update this record with exact changes, tests/checks, uncommitted paths, and integration requirements, then report to `tsuki-event-orch`.

## Execution Log

- 2026-09-12T15:59:07+09:00 — Confirmed the worker role/model, worker and task-state procedures, parent brief, assignment ownership, and the shared repository state. `core/src/llm.rs` and `core/src/application/thought_process_service.rs` are currently clean; concurrent persistence changes are confined to its recorded paths (`core/src/db.rs`, `core/src/execution_store.rs`, and its work record), which this worker will not touch. Intended next action: inspect only the owned LLM adapter and its existing component mapping/tests; then record a concrete implementation plan before editing. Per the assignment, no Cargo command will run until the orchestrator announces the persistence checkpoint; only child-module-disabled Rustfmt and owned diff checks are permitted meanwhile.
- 2026-09-12T16:05:00+09:00 — Discovery found that `ResponseApiAdapter` currently only extracts/records final-response usage and returns a plain `LlmError`, losing successful initial-round usage if a tool-loop follow-up fails. Plan: introduce a private injectable Response API transport returning a normalized response so unit tests can drive multi-round and failed-round behavior without network calls; add public typed provider-call observations to `LlmResponse` and `LlmError`; record each successful normalized response before continuing the loop; aggregate each usage field only when it is known for every successful provider call; and map those provider observations into the existing single adapter-call component observation. The component paid-call budget will remain one unit per `LlmAdapter::respond`, regardless of provider rounds. Tests will use the transport, tool-handler, and usage-recorder doubles in `llm.rs`, plus a focused component mapping assertion. Affected paths are only `core/src/llm.rs`, `core/src/application/thought_process_service.rs`, and this work record. Next action: recheck those paths, then patch this plan; Cargo compilation/tests remain deferred.
- 2026-09-12T17:20:06+09:00 — Resumed after the usage-limit interruption. Reconciled partial owned changes: `LlmResponse` now has an initially empty `provider_calls` field; `LlmProviderCall` and an accessor-backed `LlmError` call list were introduced; and existing fixture/static adapter constructors initialize `provider_calls` to an empty vector. `ResponseApiAdapter` has not yet populated the trace, so the implementation is incomplete. Concurrent unowned modifications remain in `brief.md`, `execution-persistence.md`, `db.rs`, `main.rs`, and `execution_store.rs`; none were read for this resume or will be edited. Next action: complete the owned Response API transport/accounting refactor and component mapping, then perform only scoped Rustfmt/diff checks until the orchestrator authorizes Cargo verification.
- 2026-09-12T17:21:12+09:00 — Orchestrator recovery reported persistence focused tests passing 11/11 and explicitly authorized focused offline Cargo verification with `CARGO_HOME=/tmp/tsuki-event-workbench-cargo-home` and `CARGO_TARGET_DIR=/tmp/tsuki-event-workbench-target`. It confirmed that the empty `provider_calls` initializers in `ResponseApiAdapter`, fixture, and static test adapter are expected compatibility edits and must remain until populated by the complete implementation. Intended next consequential operation: patch the complete owned accounting refactor and tests, then run the focused tests with those exact cache/output roots; no live provider/service will be invoked and no Git staging/commit is authorized.
- 2026-09-12T17:25:28+09:00 — Completed the adapter refactor in the owned paths. `ResponseApiAdapter` now uses an internal transport seam (the production implementation still uses the same OpenAI client), records a `LlmProviderCall` for every successful response and terminal failed attempt, calls the usage recorder per successful response with reported usage and its actual response ID, and returns prior observations in `LlmError`. Aggregate `LlmUsage` now sums a field only when that field is known for every provider call; any unknown/partial field remains `null`, never `0`. `ComponentCallObservation` now nests the adapter's provider-call list while preserving one top-level paid adapter-call unit. Fixture and existing static adapters remain explicit empty-provider-call paths. Focused offline evidence: `env CARGO_HOME=/tmp/tsuki-event-workbench-cargo-home CARGO_TARGET_DIR=/tmp/tsuki-event-workbench-target cargo test --bin tsuki-core-rust llm::tests -- --nocapture` passed **4/4** (multi-round per-call recording/recorder IDs, partial aggregation, failed follow-up retention, and recorder-failure retention). Compilation emitted 17 pre-existing/unrelated dead-code or ignored-`Result` warnings, including concurrent persistence files; no test failed. Intended next action: run the focused component provider-observation mapping test with the same `/tmp` roots, then re-run scoped Rustfmt/diff checks and report the coherent checkpoint.
- 2026-09-12T17:25:59+09:00 — Attempted the focused component mapping test with the authorized command `env CARGO_HOME=/tmp/tsuki-event-workbench-cargo-home CARGO_TARGET_DIR=/tmp/tsuki-event-workbench-target cargo test --bin tsuki-core-rust thought_process_service::tests::component_observation_preserves_provider_calls_without_spending_extra_budget -- --nocapture`. It did not reach test execution because concurrent, unowned `core/src/server_app.rs` routes reference undefined `admin_list_executions`, `admin_get_execution`, and `admin_resolve_completion_unknown` handlers (E0425 at lines 554, 555, and 558). The prior `llm::tests` command proves the owned accounting code compiled and passed before this later shared-tree integration change. Scoped static checks passed after the failed attempt: `rustfmt --edition 2021 --check --config skip_children=true core/src/llm.rs core/src/application/thought_process_service.rs` and owned `git diff --check`. Next action: report the integration blocker; do not retry Cargo until the orchestrator resolves or confirms the server integration checkpoint.
- 2026-09-12T17:26:50+09:00 — Orchestrator confirmed the three server route handlers are now defined and its scoped Rustfmt/diff checks pass. Intended next operation: retry the exact focused component mapping Cargo test with the authorized `/tmp` Cargo home/target roots, then update this record with final evidence and report commit-ready paths. Still no staging or commit authority.
- 2026-09-12T17:27:36+09:00 — Retried the focused component mapping test after the server integration checkpoint. `env CARGO_HOME=/tmp/tsuki-event-workbench-cargo-home CARGO_TARGET_DIR=/tmp/tsuki-event-workbench-target cargo test --bin tsuki-core-rust thought_process_service::tests::component_observation_preserves_provider_calls_without_spending_extra_budget -- --nocapture` passed **1/1**. The test proves that two provider-call observations are preserved under one component adapter call and one paid budget unit. The build reported 16 existing/unrelated dead-code or ignored-`Result` warnings; no failure occurred. Final scoped static evidence passed: `rustfmt --edition 2021 --check --config skip_children=true core/src/llm.rs core/src/application/thought_process_service.rs` and owned `git diff --check`. Complete focused evidence is now **5/5** tests: the prior `llm::tests` 4/4 plus component mapping 1/1. Commit-ready owned paths: `core/src/llm.rs`, `core/src/application/thought_process_service.rs`, and this work record. No shared files need integration edits; no files were staged or committed by this worker. The prior server integration failure is resolved and should remain only as historical evidence.
