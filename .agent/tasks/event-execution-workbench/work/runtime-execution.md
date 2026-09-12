# Durable Runtime Execution Work Item

Updated: 2026-09-12T16:25:00+09:00
State: planned; ownership transfers from `tsuki-event-orch` to `tsuki-event-store` when prompted.
Owner: `tsuki-event-orch` until transfer.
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
