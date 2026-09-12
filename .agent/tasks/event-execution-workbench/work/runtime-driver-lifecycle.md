# Runtime Driver Lifecycle

Updated: 2026-09-12T19:24:00+09:00
State: assigned; wait for main's component-accounting commit before editing execution_service.rs.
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
