# Fallible conversation recall

Role: Terra worker tsuki-web-v2, direct main Astra w4:p2. Shared /home/kino/src/tsuki main.
Authorization: bounded follow-up within the user's event-workbench implementation request.
State: released to main. Service implementation is complete; the shared test target remains
blocked by non-owned thought-process test migration.

## Execution record

### 2026-09-12T20:49:39+09:00 — intent

Confirmed the Terra worker role, direct main target `w4:p2`, exclusive service/record ownership,
and the user's explicit implementation authorization. Read the coordination worker/task-state
instructions, root/core repository rules, this assignment, and the current service/caller state.
`format_recalled_event_history` currently returns `String` and hides search failures as `none`;
canonical-load and window failures also continue with partial data, while a clock failure becomes
epoch zero. The planned bounded change is to make the public formatter and its window helpers
fallible, add a minimal local event-read trait implemented by the existing `EventStore` for
offline stubs, propagate/log concrete failures, and add service-local offline tests. The p7
worker owns the thought-process caller and may concurrently change it; this worker will not edit
or stage that path. No Git mutation, provider/server start, or process operation is planned.

### 2026-09-12T20:49:39+09:00 — implementation checkpoint

Changed the owned service implementation to return `Result<String, String>` and introduced a
service-local `ConversationRecallEventReader` boundary, implemented by the existing `EventStore`,
so read failures can be tested without an AppState/database/graph process. Search failure, clock
failure, missing canonical event for a projection, canonical-event load failure, anchor timestamp
failure, neighbor-window failure, selected-text failure, and timestamp-formatting failure now log
their concrete correlated cause and return `Err`. Disabled recall, empty query, no search
candidates, no recallable ranked anchors, and no expanded recallable events return `Ok("none")`.
Window expansion now returns `Result` and aborts before returning partial windows. The clock uses
checked Unix-millisecond conversion rather than an epoch-zero fallback; formatting no longer uses
the generic history formatter's timestamp fallback.

Added service-local Tokio stubs/tests that distinguish empty search from search error, prove
dangling/unreadable canonical projections fail, and prove window/clock failures propagate. The
caller has not been edited because p7 owns it. Next actions are scoped rustfmt and offline Cargo
tests; any thought-process caller error will be recorded as a concurrent ownership boundary.

### 2026-09-12T20:50+09:00 — scoped verification boundary

The first rustfmt invocation used the repository-relative path after changing into `core/` and
therefore did not find the file; it made no change. Retrying as
`rustfmt --edition 2021 src/application/conversation_recall_service.rs` succeeded. The required
offline command from `core/`, `env CARGO_HOME=/tmp/tsuki-event-workbench-cargo-home
CARGO_TARGET_DIR=/tmp/tsuki-event-workbench-target cargo test
conversation_recall_service::tests --offline --no-fail-fast`, compiled the shared tree but failed
before this service's tests could run due to 114 concurrent non-owned errors. The first errors
are removed queue/claim types still referenced by
`application/component_experiment_service.rs` tests and incompatible older
`thought_process_service.rs` tests/types. The caller ownership is p7 as assigned; no caller or
other non-owned path was edited. This is an unverified integration boundary, not a service-test
result. Next action: notify main and rerun the same scoped offline command only after the shared
component/thought-process checkpoint is coherent.

### 2026-09-12T20:51+09:00 — non-test compile boundary

Ran the narrower offline non-test command from `core/`: `env
CARGO_HOME=/tmp/tsuki-event-workbench-cargo-home
CARGO_TARGET_DIR=/tmp/tsuki-event-workbench-target cargo check --bin tsuki-core-rust --offline`.
It reached the binary and reported only two concurrent thought-process errors: the p7 caller at
`thought_process_service.rs:1250` still passes the newly fallible recall result where a `String`
is required, and an unrelated `record_event` return-shape update at line 3388. It reported no
error in `conversation_recall_service.rs`, so the owned non-test implementation type-checks at
this shared-tree checkpoint. The Cargo unit-test target remains blocked by the broader unrelated
test migration recorded above. No non-owned file was changed.

### 2026-09-12T20:57:33+09:00 — final verification and release

The concurrent p7 caller update has landed in the shared tree. From `core/`,
`env CARGO_HOME=/tmp/tsuki-event-workbench-cargo-home
CARGO_TARGET_DIR=/tmp/tsuki-event-workbench-target cargo check --bin tsuki-core-rust --offline`
now succeeds (warnings only), including the newly fallible recall call path. `rustfmt --edition
2021 --check src/application/conversation_recall_service.rs` and `git diff --check` for both
owned paths succeed. The scoped offline unit command was retried after that caller update, but
the test binary still cannot compile because of 83 non-owned
`application/thought_process_service.rs` test migration errors (obsolete action/contribution
types, experiment envelope expectations, and emitter signatures); it stops before executing the
selected recall tests. This does not alter the successful non-test type-check evidence for the
owned service. No Git mutation, provider/server action, or process operation occurred. The
service and durable record are released to main; main can rerun the scoped unit target after the
thought-process test migration is coherent.

### 2026-09-12T20:57:33+09:00 — delivery

Released directly to main `w4:p2` through Herdr with the implementation summary, successful
format/diff and offline binary-check evidence, and the 83-error non-owned test-compilation
boundary. Herdr accepted the prompt. No additional ownership remains for this worker.

## Exclusive writes

core/src/application/conversation_recall_service.rs and this record only. No thought-process,
runtime, API, Web, fixture, docs, Git or process changes. Main coordinates the caller with p7.

## Implementation

Change format_recalled_event_history to Result<String,String> (no compatibility wrapper).
Only disabled recall, empty query, and genuine no results are Ok("none"). Search, canonical
event load and neighbor window failures must be concrete Err, logged; do not continue with
silently partial results. A dangling projection must report missing canonical event. Propagate
errors through expand_recall_windows/load_neighbor_conversation_events. Do not change ranking,
limits or prompt formatting. Eliminate clock failure -> epoch zero and silent serialization/
formatting substitutions on this path. Keep patch bounded to this actual capability boundary.

Add offline tests proving errors are distinguishable from an empty result and window/search
errors propagate. Extract minimal injected read interfaces/functions only where needed for tests;
no production service/graph/provider. Read core/AGENTS.md and coordination worker/task-state skills.
Use established offline Cargo /tmp roots. Other worker is migrating inline tests; report transient
cross-file diagnostics, do not edit other owners' paths. Record evidence and release to main.
