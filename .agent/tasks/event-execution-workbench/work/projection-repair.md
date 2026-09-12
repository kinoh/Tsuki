# Conversation Recall Projection Repair Work Item

Updated: 2026-09-12T18:28:00+09:00
State: planned; runtime-owned event/DB paths must be serialized before ownership transfers.
Owner: `tsuki-event-orch`, independent `gpt-5.6-sol` orchestrator in Herdr `w4:p6`.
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

## Expected Ownership After Runtime Handoff

- New focused projection application/store modules under `core/src/application/` or `core/src/`.
- `core/src/db.rs`, `core/src/event_store.rs`, and `core/src/application/event_service.rs` after `runtime-execution` is serialized.
- `core/src/debug_api.rs` only after `component-experiments` is serialized or explicitly coordinated.
- This work record.

Orchestrator retains shared roots, `core/src/server_app.rs`, static UI, OpenAPI, docs, overall status, staging, and commits. Do not begin source edits while `tsuki-event-store` owns the overlapping runtime paths.

## Constraints and Evidence

- Use `apply_patch`; no live provider, Memgraph, server, production data, ignored-path, or deployment operation.
- Use test doubles and task-specific `/tmp` Cargo roots. Do not run repository integration scenarios that restore snapshots.
- Preserve fail-fast behavior and correlated logs. Do not infer projection success from absence of an error record, and never represent unknown state as success.
- Record the exact transaction/repair contract and verification results before handoff.

