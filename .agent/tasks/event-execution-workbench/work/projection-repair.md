# Conversation Recall Projection Repair Work Item

Updated: 2026-09-12T18:30:00+09:00
State: assigned; runtime paths were serialized in `41ccce9` and source implementation may begin.
Owner: `tsuki-event-store`, independent `gpt-5.6-sol` worker in Herdr `w4:p5` (ownership transfers with the assignment prompt).
Role/model: related continuation for the existing persistence/runtime worker; projection transaction and canonical-history safety reuse its DB/event-store context and require advanced consistency reasoning.
Reporting destination: orchestrator `tsuki-event-orch` in Herdr `w4:p6`.
Repository: `/home/kino/src/tsuki`, branch `main`, shared working tree.
Parent brief: [../brief.md](../brief.md).

## Assignment

Make canonical conversation history and its Memgraph search projection visibly and operationally distinct. Projection failure must never rewrite or roll back canonical history, and repair must replay only the projection operation from the saved canonical event.

- Create a durable `conversation-recall` projection state atomically whenever an eligible user-input or assistant-response event is appended to canonical storage, including the atomic event-plus-execution ingress path. Ineligible events must not create misleading projection work.
- Record every projection attempt as projected or failed with nullable concrete error and attempt timestamps/count. If updating attempt state itself fails, log the event/projection/error and leave the already-created pending state as visible lag.
- Provide a focused projection application boundary, rather than making generic execution orchestration own projection behavior. It must list pending/failed states and retry one exact saved event without appending, publishing, or modifying the canonical event.
- Retry must accept only the known `conversation-recall` projection, fail fast for missing/ineligible canonical events or invalid state, and leave a failed state with the new concrete error when Memgraph/test-double projection fails again.
- Add authenticated admin list/detail/retry APIs, matching OpenAPI, and a repair action in the execution/event inspection UI. Inspection and list calls must not contact the projection provider/store beyond database reads; retry is the only explicit state-changing operation.
- Add offline DB and service tests for atomic pending-state creation/rollback, successful attempt, failed attempt, retry success/failure, ineligible events, and proof that canonical event identity/content/count are unchanged.

## File Ownership

- New focused projection application/store modules under `core/src/application/` or `core/src/`.
- `core/src/db.rs`, `core/src/event_store.rs`, and `core/src/application/event_service.rs`; runtime ownership was released by `41ccce9`.
- `core/src/debug_api.rs` only after `component-experiments` is serialized or explicitly coordinated.
- This work record.

Orchestrator retains shared roots, `core/src/server_app.rs`, static UI, OpenAPI, docs, overall status, staging, and commits. Report an exact shared-root need instead of editing it, and do not edit `core/src/debug_api.rs` while the component worker owns it.

## Constraints and Evidence

- Use `apply_patch`; no live provider, Memgraph, server, production data, ignored-path, or deployment operation.
- Use test doubles and task-specific `/tmp` Cargo roots. Do not run repository integration scenarios that restore snapshots.
- Preserve fail-fast behavior and correlated logs. Do not infer projection success from absence of an error record, and never represent unknown state as success.
- Record the exact transaction/repair contract and verification results before handoff.
