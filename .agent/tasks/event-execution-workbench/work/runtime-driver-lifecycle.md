# Runtime Driver Lifecycle

Updated: 2026-09-12T19:36:07+09:00
State: implementation and focused offline verification complete; released to main for review/integration commit.
Role/model/owner: independent Terra worker `tsuki-component-lab`, `gpt-5.6-terra`, Herdr `w4:p7`.
Reports to: main Astra `w4:p2`; no orchestration/delegation/staging/commits.
Repository: `/home/kino/src/tsuki`, shared `main`; [brief](../brief.md).

## Concrete gap

The current lifecycle loop awaits `process_next_runtime_execution` before it checks persisted
lease deadlines. Store-level recovery tests do not prove an in-flight execution is made visibly
completion-unknown at expiry; a slow local provider future prevents that loop from servicing the
deadline. Also verify a late terminal-write rejection after recovery does not silently end the
only queue drainer forever. Fix this driver-level gap with controlled offline tests.

## Required behavior

- Startup recovers stale runtime-kind claims only, then drains persisted eligible work.
- Service stored lease deadlines even while a local execution future remains in flight.
- Lease expiry is recovery/visibility policy, NOT permission to cancel a live external effect or
  to launch a second attempt. Keep the original operation tracked; never drop/cancel its future
  merely because a lease expires. An expired possibly completed request becomes nonclaimable
  completion_unknown. Keep original single-drainer ordering unless main agrees otherwise.
- A late result cannot overwrite a recovered terminal decision. Once that operation settles,
  deliberate handling of its rejected write must not disable unrelated pending work. Actual
  persistence/runtime failures remain explicitly logged, not broadly swallowed as late results.
- Wake based on ingress notification and persisted deadlines, no arbitrary polling interval,
  provider timeout, retry loop, or tuning defaults. Missing/invalid lease config still fails fast.
- Tests must exercise the lifecycle driver (not just manually call store recovery) with controlled
  runner/timer/clock capabilities and isolated temporary storage: slow paid-effect boundary,
  deadline visibility, no duplicate start, late result guard, and subsequent work processing.

## Exclusive write ownership

- `core/src/application/execution_lifecycle_service.rs`
- `core/src/application/execution_service.rs`, only the minimal claim/driver integration and tests
  required here; preserve the committed component/embedding accounting.
- This work record.

Do not edit stores/database, thought-process, graph, Gemini, config/server/CLI, UI, API/docs, or
overall status. Main owns those paths. If another contract is required, report the exact proposed
change instead of silently expanding ownership. No live provider/graph/server/production,
ignored-path operations, existing process stops, or system installs. Use apply_patch/scoped
Rustfmt and established task-local `/tmp` Cargo roots. Record actual clock timestamps and exact
commands. Release paths and report remaining limitations at the coherent handoff.

## Execution Log

- 2026-09-12T19:28:54+09:00 — Confirmed the Terra worker role/model, exclusive paths, direct main-Astra `w4:p2` reporting, and current committed `HEAD 96129cf`; the released component/accounting changes are clean in the owned Rust paths and will be preserved. Read-only diagnosis confirms `run_runtime_execution_worker` currently awaits `process_next_runtime_execution` before inspecting `earliest_running_lease_expiry`, so an in-flight paid future blocks recovery. Planned bounded design: extract from `execution_service.rs` a claim-preserving `process_claimed_runtime_execution` primitive and runtime-runner factory; the lifecycle service will own one explicit in-flight claim/task, select its settlement against ingress/deadline wakeups, recover only runtime-kind deadlines without aborting that task, and classify only a rejected `finish_execution` following persisted `CompletionUnknown` as an expected late settlement. A focused lifecycle test will use a manual clock and slow runner: expiry marks the first execution completion-unknown while its paid future remains running, a second claim cannot start, then late settlement is guarded and a separate pending execution completes. No store/config/dependency contract change is proposed or authorized.

- 2026-09-12T19:36:07+09:00 — Reconciled current `HEAD 6824035` and completed the bounded driver change in the three owned paths only. `execution_service.rs` now exposes the minimal `claim_next_runtime_execution`, `process_claimed_runtime_execution`, and `runtime_execution_runner` boundaries, preserving the committed accounting/report persistence inside the claimed-operation path. `execution_lifecycle_service.rs` owns one `InFlightRuntimeExecution` JoinHandle and selects its settlement against ingress notifications and the persisted earliest runtime-kind lease deadline; it never uses an arbitrary poll/retry/timeout default. Expiry calls runtime-kind recovery while retaining that JoinHandle, and no new claim is attempted until it settles. A rejected late `finish_execution` is accepted only after rereading a persisted `CompletionUnknown` record; all other runner, join, and persistence errors still fail the driver with their concrete error.

  The driver-level isolated-storage test uses a controlled runner and manual clock: it claims `first` at logical `10`, holds its paid-effect boundary, advances to `21` (past the explicit 10ms lease), services the driver deadline, observes `first` as `completion_unknown`, verifies `try_start_next` returns `AlreadyInFlight` and `second` still has attempt count zero, then releases/settles `first`. The expected rejected terminal write is logged as `RUNTIME_EXECUTION_LATE_SETTLEMENT_REJECTED`; the driver starts and completes unrelated `second` exactly once. This exercises the driver path rather than invoking store recovery directly.

  Offline evidence from `/home/kino/src/tsuki/core` (no live providers/services): `rustfmt --edition 2021 --check --config skip_children=true src/application/execution_lifecycle_service.rs src/application/execution_service.rs`; `CARGO_HOME=/tmp/tsuki-event-workbench-cargo-home CARGO_TARGET_DIR=/tmp/tsuki-event-workbench-target cargo test --offline --bin tsuki-core-rust execution_lifecycle_service::tests -- --nocapture` — 2 passed, 0 failed; `CARGO_HOME=/tmp/tsuki-event-workbench-cargo-home CARGO_TARGET_DIR=/tmp/tsuki-event-workbench-target cargo test --offline --bin tsuki-core-rust execution_service::tests -- --nocapture` — 12 passed, 0 failed; and `git diff --check --` for all three owned paths — passed. The test runs emitted pre-existing compiler dead-code warnings and the expected late `finish_execution` transition error before it was deliberately guarded; neither is a test failure. No store/config/dependency contract change is needed. No staging or commit performed. Main needs only review/integration/commit of the released owned paths.
