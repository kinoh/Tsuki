# Durable Runtime Execution Work Item

Updated: 2026-09-12T19:30:00+09:00
State: worker checkpoint complete and commit-ready; shared lifecycle integration and mandatory embedding accounting remain parent work.
Owner: `tsuki-event-store`, independent `gpt-5.6-sol` worker in Herdr `w4:p5` (ownership transferred by the explicit assignment prompt).
Role/model: related continuation for the existing independent `gpt-5.6-sol` worker in Herdr `w4:p5`; durable claim, recovery, and uncertain-side-effect integration require the same transactional context.
Reporting destination: orchestrator `tsuki-event-orch` in Herdr `w4:p6`.
Repository: `/home/kino/src/tsuki`, branch `main`, shared working tree.
Parent brief: [../brief.md](../brief.md).

## Assignment

Integrate the committed execution store into runtime ingress and processing so persisted eligible events, rather than broadcast delivery, are the source of truth.

- Atomically persist each eligible canonical input event, a pending runtime execution, and its source reference. Publish/project the already-persisted event only after that transaction succeeds; never append it twice.
- Make pipeline ingress return after durable enqueue. Process work by atomically claiming pending executions from the database. Preserve repeated genuine sensory inputs as distinct work; diagnostic/invalid input must not enqueue reasoning.
- Recover stale claims at runtime startup. Requeue only executions still marked retryable; leave completion-risk work as visible `completion_unknown` requiring explicit operator disposition.
- Store the exact typed runtime input/config, consumed history event references, component inspection envelopes, produced event references, and explicit completed/completed-no-action/failed/budget-stopped outcomes.
- Before the first paid LLM call or external action that might complete without a durable acknowledgement, checkpoint `completion_may_be_unknown`. Restore retryability only after the relevant result is durably recorded. Do not automatically repeat uncertain work.
- Ensure dry-run/experiment paths never mutate cognition memory, canonical conversation, external tools, messages, or production usage accounting. Fix the known cognition mode wiring defect as part of this boundary.
- Add focused offline tests using database/test doubles for enqueue-before-publication, durable claim processing, restart recovery, diagnostic exclusion, repeated input preservation, no-action completion, and experiment isolation. No live providers, servers, graph, or production data.

## File Ownership and Integration Boundary

Worker-owned for this continuation:

- New `core/src/application/execution_service.rs` and focused tests.
- `core/src/application/debug_service.rs` and `core/src/application/pipeline_service.rs`.
- Minimal required integration in `core/src/application/event_service.rs`, `core/src/application/thought_process_service.rs`, and `core/src/execution_store.rs`.
- This work record.

Orchestrator-owned/shared; report a concrete need before editing:

- `core/src/application/mod.rs`, `core/src/app_state.rs`, `core/src/server_app.rs`, `core/src/main.rs`, `core/src/cli.rs`.
- `core/src/llm.rs`, currently owned by the call-accounting continuation.
- `core/static/debug_ui.html`, API specs, docs, and overall status.

The worker may design a narrow application boundary that the orchestrator wires through shared roots/server startup. Avoid new arbitrary polling/lease defaults: accept explicit clock/claim parameters in the processor contract, and let orchestration supply a documented lifecycle policy.

## Coordination Constraints

- Re-read the current brief, committed execution persistence API, worker/task-state instructions, and this record before editing.
- Use `apply_patch`; preserve concurrent LLM-accounting paths and recheck overlap before every edit.
- Do not stage or commit. The orchestrator serializes Git operations.
- Use only task-specific `/tmp` Cargo paths. No live providers, server startup, Memgraph, production services/data, or ignored repository paths.
- Report coherent checkpoints and exact tests to `tsuki-event-orch`; do not send final/scope reports directly to the director.

## Completion Evidence

Record implemented guarantees, changed paths, exact offline commands/results, integration steps left for the orchestrator, and any defects or scope blockers. The work is complete only when runtime processing is demonstrably driven by durable claims and ambiguous effects cannot be silently retried.

## Execution State

- Accepted the unchanged assignment at HEAD `ab6ae11`; no staging or commit is authorized.
- Initial owned-path reconciliation found only `core/src/application/thought_process_service.rs` modified, as expected for the active LLM-accounting worker. `core/src/llm.rs` and its work record are also active outside this assignment. This worker will not edit the overlapping thought-process path until it is serialized or the orchestrator explicitly coordinates the overlap.
- Intended first action: inspect the committed execution store, current ingress/event/pipeline/application wiring, thought-process component boundaries, and focused tests. Record the execution-service API and required shared-root/AppState/server integration before editing.
- No processes, tests, servers, providers, graph operations, or database operations have been started for this continuation.
- 2026-09-12T17:33:00+09:00 — Reconciled HEAD `80e50dd`: the LLM-accounting worker's `core/src/llm.rs` and `core/src/application/thought_process_service.rs` changes are committed, and the user explicitly cleared the thought-process path for the minimal execution-aware emitter and cognition-mode edits. Remaining unrelated shared-tree modifications are orchestrator-owned `api-specs/openapi.yaml`, `core/src/debug_api.rs`, and `core/src/server_app.rs`; this worker will not edit or stage them. Runtime design will preserve the committed provider-call observations, leave `llm.rs` untouched, snapshot typed input/config at enqueue, use an execution-specific event collector, and expose claim/recovery APIs with caller-supplied times and lease expiry. No semantic tests or processes have run yet.
- 2026-09-12T18:20:00+09:00 — First compiling runtime checkpoint after orchestrator added only `pub mod execution_service;`: `cargo check --bin tsuki-core-rust --offline` passed with the authorized task Cargo roots, and `application::execution_service::tests` passed 6/6. The pipeline now returns after atomic enqueue, and the generic processor demonstrates claim, pre-provider completion-risk checkpoint, component/usage/reference persistence, no-action completion, recovery, repeated-input preservation, and an isolated experiment claim using DB/test doubles. This is interim evidence, not completion; lifecycle wiring and inspection fidelity remain active.
- 2026-09-12T18:22:00+09:00 — Integration review found two claim-boundary conflicts with durable component experiments. The generic `claim_next` can cross-claim foreign execution kinds, while HTTP/CLI experiment workers also need an atomic exact-ID claim to avoid cross-claiming concurrent executions of the same kind. Ownership therefore expands, as explicitly authorized, to clean `core/src/db.rs` and `core/src/execution_store.rs`: add a kind-filtered next claim for runtime and an exact-ID + expected-kind claim with fail-fast mismatch/ineligible/transition diagnostics, plus focused isolation tests. Runtime processing must use only `RUNTIME_EXECUTION_KIND`.
- 2026-09-12T18:22:00+09:00 — Inspection review also found that current debug observations are insufficiently typed: Decision exposes only a rendered prompt, contributors omit their rendered prompt, and cognition/action use ad-hoc JSON. Before final evidence, observations will carry separate `input` and `rendered_prompt`, using `DecisionComponentInput` / `ContributorComponentInput` with `origin: Runtime` and explicit typed cognition/action envelopes. Runtime persistence will map these fields directly and focused tests will assert Decision/contributor prompt and input fidelity. `PreparedRuntimeExecution` was already reconciled after the first compile; it now stores consumed events plus config, while the exact persisted typed ingress is validated during prepare.
- 2026-09-12T19:05:00+09:00 — Resumed from this durable record and reconciled the shared tree. Owned implementation paths plus orchestrator-owned `core/src/application/mod.rs` remain modified; unrelated `component-experiments.md` and debug/monitor UI changes are outside this worker's scope and will not be edited or staged. `git diff --check` over owned paths and the shared module declaration is currently clean. The newly fallible synchronous canonical emitter was found already changed to fail fast on `record_event` failure, but it lacks focused failure evidence; runtime inspection still derives model/settings from the enclosing runtime config instead of mapping the component observation fields directly. Next action is a scoped compile to expose concrete defects, followed by the minimal direct-mapping/failure-test changes, runtime-owned `Result` audit, scoped formatting, and focused offline tests. No staging or commit is authorized.
- 2026-09-12T19:05:00+09:00 — Paid Gemini embedding accounting remains an explicit completion gap: cognition/activation reaches chargeable embedding transport without an execution-correlated observation capability. This worker will not claim complete accounting. Unless a narrow in-scope capability can be demonstrated without a graph-wide refactor, the final handoff will record exact required signatures/files as a mandatory follow-up; `core/src/llm.rs` remains untouched.
- 2026-09-12T19:20:00+09:00 — Restored and formatted a coherent compiling checkpoint. Runtime now calls `ExecutionStore::claim_next_of_kind(RUNTIME_EXECUTION_KIND, worker_id, claim_token, now_ms, lease_expires_at_ms)`; an execution-service test proves an earlier eligible `component_experiment` remains pending while `event_processing` completes. The store also exposes `claim_execution_by_id(execution_id, expected_execution_kind, worker_id, claim_token, now_ms, lease_expires_at_ms) -> DbResult<ExecutionClaim>` backed by one guarded `UPDATE ... RETURNING`; missing ID, kind mismatch, non-pending transition, and not-yet-eligible states produce distinct fail-fast diagnostics. Store tests prove same-kind cross-claim isolation, kind-mismatch non-mutation, and ineligible non-mutation.
- 2026-09-12T19:20:00+09:00 — Runtime thought-process observations now preserve separate typed input and rendered-prompt fields. Decision and contributor observations serialize the existing `DecisionComponentInput` / `ContributorComponentInput` with `origin: Runtime`; cognition serializes `ThoughtProcessInput`; successfully resolved action calls serialize `RuntimeActionComponentInput`. Observation payloads carry model/settings from their concrete component configuration, and runtime inspection maps `input`, `rendered_prompt`, `model`, and `settings` directly instead of reconstructing them from a generic runtime prompt/config. Focused assertions cover contributor/Decision typed inputs, exact rendered prompts, model/settings, action typed input, and direct inspection mapping.
- 2026-09-12T19:20:00+09:00 — Completed the runtime-owned fallible-result audit. `emit_event_blocking` no longer discards `record_event`: `require_canonical_event_recorded` panics with the concrete persistence error, and a `should_panic` assertion proves the failure cannot be reported as success. The execution-aware emitter separately captures `record_event` failure with event ID, logs `RUNTIME_EXECUTION_EVENT_ERROR`, and returns `CompletionUnknown` so uncertain work is not retried. The only compiler `unused_must_use` warning is `scheduler_notice_service.rs:36`, explicitly orchestrator-owned. `event_service`'s pre-existing ignored broadcast-send result is best-effort notification rather than canonical persistence; canonical append and projection errors are separately handled. Other new warnings are dead-code warnings for the runtime processor APIs pending orchestrator server lifecycle wiring; remaining warnings are existing crate dead code.

## Verification Checkpoint

All commands ran from `core/` with `CARGO_HOME=/tmp/tsuki-event-workbench-cargo-home` and `CARGO_TARGET_DIR=/tmp/tsuki-event-workbench-target`; all tests are offline and use test doubles/isolated temporary databases.

- `cargo check --bin tsuki-core-rust --offline` — passed; 65 warnings, classified above, with no runtime-owned `unused_must_use` or unused-variable warning.
- `cargo test --bin tsuki-core-rust execution_store::tests --offline -- --nocapture` — 15 passed, 0 failed, 114 filtered; includes atomic three-record rollback and both claim isolation boundaries.
- `cargo test --bin tsuki-core-rust application::execution_service::tests --offline -- --nocapture` — 9 passed, 0 failed, 121 filtered; includes runtime foreign-kind isolation, durable artifact/reference persistence, restart recovery, no-action completion, experiment isolation, repeated input, and direct component inspection fidelity.
- `cargo test --bin tsuki-core-rust application::thought_process_service::tests --offline -- --nocapture` — 24 passed, 0 failed, 106 filtered; includes typed contributor/Decision/action observation fidelity, dry-run behavior, provider-call preservation, and synchronous persistence-failure propagation.
- `cargo test --bin tsuki-core-rust application::debug_service::tests --offline -- --nocapture` — 8 passed, 0 failed, 122 filtered.
- `cargo test --bin tsuki-core-rust application::event_service::tests --offline -- --nocapture` — 3 passed, 0 failed, 127 filtered; canonical failure prevents publication/projection, projection lag is visible, and already-persisted events publish/project without a second append.

## Mandatory Embedding Accounting Follow-up

The current checkpoint does **not** provide complete paid-call accounting: `AppCognition -> retrieve_concepts -> ConceptGraphActivationReader::concept_search_multimodal -> GeminiMultimodalEmbeddingClient::embed_router_input` invokes a paid Gemini request without an execution/component correlation sink. Unknown embedding tokens therefore cannot yet be persisted as `PaidCallKind::Embedding`.

The required follow-up must pass an explicit request-scoped capability; task-local/global execution inference is prohibited. The proposed narrow contract is:

```rust
pub(crate) struct ExecutionPaidCallContext {
    pub(crate) execution_id: String,
    pub(crate) component_call_id: String,
    pub(crate) observer: Arc<dyn ExecutionPaidCallObserver>,
    pub(crate) provider_request_budget: Option<ProviderRequestBudget>,
}

#[async_trait]
pub(crate) trait ExecutionPaidCallObserver: Send + Sync {
    async fn before_request(
        &self,
        context: &ExecutionPaidCallContext,
        kind: PaidCallKind,
        model: &str,
        started_at_ms: i64,
    ) -> Result<String, String>; // durable completion-risk checkpoint + call ID

    async fn after_request(
        &self,
        context: &ExecutionPaidCallContext,
        call_id: &str,
        provider_call_id: Option<&str>,
        finished_at_ms: i64,
        usage: Option<&LlmUsage>,
        error: Option<&str>,
    ) -> Result<(), String>; // durable observation; nullable usage stays unknown
}
```

`before_request` must reserve the explicitly supplied experiment `ProviderRequestBudget` before transport, checkpoint `completion_may_be_unknown`, and pre-create the cognition component call. `after_request` must durably record `PaidCallKind::Embedding` with nullable token fields; persistence failure must leave the execution at completion risk. The context must be threaded explicitly through `CognitionComponent::build_decision_context`, `retrieve_concepts`, `ConceptGraphActivationReader::concept_search_multimodal`, and `GeminiMultimodalEmbeddingClient::{embed_router_input, embed_text}`. Required files are `core/src/application/execution_service.rs`, `core/src/application/thought_process_service.rs`, `core/src/application/concept_retrieval_service.rs`, `core/src/activation_concept_graph.rs`, and `core/src/multimodal_embedding.rs`; `core/src/execution_store.rs` already has the needed component-call and nullable `record_call_usage` persistence APIs. Construction/lifecycle wiring remains in orchestrator-owned `core/src/app_state.rs` / `core/src/server_app.rs`. This is mandatory before the parent task claims complete provider/embedding accounting.

## Orchestrator Integration Boundary

- Shared module root is already present and compile-verified: `core/src/application/mod.rs` declares `pub mod execution_service;`. The earlier committed crate root `core/src/main.rs` declares `mod execution_store;` at line 13.
- At server startup, call `recover_stale_runtime_executions(state: &AppState, now_ms: i64) -> Result<StaleRecoveryResult, String>` once and surface both requeued and `completion_unknown` IDs in concrete logs.
- Start one durable drain task with an explicit lifecycle policy. For each claim, construct `RuntimeExecutionClaimRequest { worker_id, claim_token, claimed_at_ms, lease_expires_at_ms }` using a new unique token and the caller-selected lease interval, then call `process_next_runtime_execution(state, request, Arc<dyn ExecutionClock>) -> Result<Option<ExecutionRecord>, String>` repeatedly until it returns `None`. Await `wait_for_runtime_execution_work()` before the next drain. The `Notify` permit plus drain-until-empty avoids a polling default and handles coalesced ingress wakes; `debug_service` calls `wake_runtime_execution_worker()` only after the atomic transaction and publication/projection attempt.
- Standalone contributor/action endpoints that choose dry-run mode must call `build_prompt_deliberation_contributors_for_mode(state, runtime, base_instructions, mode)` and `ActionExecutionService::with_default_executors_for_mode(emit_event, runtime, state, user_reply_instructions, perform_task_instructions, mode)` so experiments do not create production usage records.
- The orchestrator owns the known `scheduler_notice_service.rs:36` discarded `handle_input` result and must log/propagate its concrete error rather than use `let _ =`.

## Commit-ready Handoff

Worker-owned paths ready for orchestrator review/staging, with no staging or commit performed here:

- `.agent/tasks/event-execution-workbench/work/runtime-execution.md`
- `core/src/application/execution_service.rs` (new)
- `core/src/application/debug_service.rs`
- `core/src/application/event_service.rs`
- `core/src/application/pipeline_service.rs`
- `core/src/application/thought_process_service.rs`
- `core/src/db.rs`
- `core/src/execution_store.rs`

Shared declaration to include with integration: `core/src/application/mod.rs`. Unrelated modified `component-experiments.md`, `core/static/debug_ui.html`, and `core/static/monitor_ui.html` remain outside this worker's ownership. The earlier reported component-worker crate formatting overlap was rechecked before scoped formatting: owned diffs contain the intended semantic/runtime changes only, `rustfmt --check` on every owned Rust path passed, and `git diff --check` passed across the full shared tree. Final `cargo check --bin tsuki-core-rust --offline` passed after all worker edits with the same 65-warning classification above.
