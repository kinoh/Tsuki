# Queue-free runtime regression tests

Role: Luna worker, direct main Astra w4:p2; no Sol or subdelegation.
Repository: /home/kino/src/tsuki, shared main, HEAD 5a14349.
Authorization: continue the user's implementation request. Implement this bounded test slice.
State: ready for main integration; bounded runtime regression coverage saved and formatting checks pass. Focused compile remains blocked by shared migration errors. Main retains production service ownership.

## Execution record
- Intent: add only `core/src/application/execution_service_tests.rs` with offline store/runner fixtures and queue-free runtime persistence coverage.
- Constraint: `core/src/application/execution_service.rs` and `core/src/execution_store.rs` remain main-owned; no Git, live service, or process operations.
- First test: canonical supplied input reaches the fake runner and a preexisting unfinished execution is not selected; terminal no-action persistence is asserted.
- Verification checkpoint: the requested offline focused compile reached the crate and confirmed the new file is wired. The latest run is blocked by 85 pre-existing shared-worktree errors in main/Terra-owned migration paths (RecoverySafety/claim symbols, emitter callback type transition, and old thought-process test shapes). The filtered compiler output contains no `execution_service_tests.rs` diagnostics.

## Coverage implemented
- `observe_runtime_execution` consumes the supplied canonical source input, leaves a preexisting unfinished execution at `Started`, and persists both `CompletedNoAction` and `Failed` terminal outcomes.
- Exact source/consumed/produced event IDs and component call input, prompt, output, memory read/change evidence, and nullable provider usage are asserted from the offline store.
- A precreated cognition call receives its final full input snapshot and retains `{reads}`/change evidence while embedding provider identity and counts remain in `call_usage`.
- `RuntimeEmbeddingRequestScope` records embedding success, transport failure, nullable counts, and a finite-budget refusal before transport through trait callbacks only.
- A malformed component event fails with an explicit event-scoped diagnostic; report collection retains an earlier completed component and its evidence when a later component fails.

## Final verification
- `rustfmt --edition 2021 --check core/src/application/execution_service_tests.rs`: pass.
- Scoped whitespace/status check: pass; only the new test file and this record are owned by this handoff.
- `CARGO_HOME=/tmp/tsuki-event-workbench-cargo-home CARGO_TARGET_DIR=/tmp/tsuki-event-workbench-target cargo test --offline --manifest-path core/Cargo.toml --bin tsuki-core-rust execution_service::tests`: blocked before test execution by 85 shared-worktree compile errors; no diagnostics originate from `execution_service_tests.rs`.
- No staging, commit, live service, provider/network call, or process stop performed.

## Exclusive ownership

Create core/src/application/execution_service_tests.rs and update only this record. Main adds
the cfg(test) module declaration in execution_service.rs. Do not edit any other Rust, Web,
API, fixtures, docs, status, or Git index. Other Terra worker is migrating old component tests;
transient unrelated cargo test compile errors may remain until its handoff.

## Required coverage

Read execution_service.rs/execution_store.rs and the top revision in ../brief.md. Write offline
tests using `use super::*`, temporary Db and fake RuntimeExecutionRunner/ExecutionClock:

- observe_runtime_execution consumes its supplied canonical input, not a pending record. A
  preexisting unfinished observation does not get executed. Cover no-action and failed outcomes.
- source/consumed/produced IDs, component input/prompt/output, null provider usage persist exactly.
- precreated cognition (embedding start) gets its final full input snapshot and memory evidence;
  component failure preserves read/change evidence rather than replacing it with null.
- RuntimeEmbeddingRequestScope persists paid provider identity and nullable counts on success or
  failure; finite budget refuses before transport. Use only trait callbacks, no network/graph.
- malformed component events fail explicitly, and report collection preserves completed components
  when a later thought-process stage fails.

Use the existing fixtures/test constructors, not direct Event struct construction or live services.
Tests may call private parent functions. Main is removing attach_observations_to_report's old
non-contract memory wrapper: paid embedding facts already live in call_usage, memory keeps {reads}.
No claim/lease/retry/recovery setup or tests. Observe Started means start without finish, not liveness.

Verification: CARGO_HOME=/tmp/tsuki-event-workbench-cargo-home
CARGO_TARGET_DIR=/tmp/tsuki-event-workbench-target cargo test --offline --manifest-path
core/Cargo.toml --bin tsuki-core-rust execution_service::tests. Record exact pass/fail diagnostics,
rustfmt and scoped diff checks. No server/provider/production process, ignored paths, process
stops, commits or staging. Release both paths with a concise handoff to main.
