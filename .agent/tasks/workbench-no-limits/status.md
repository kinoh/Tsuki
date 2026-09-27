# Status

2026-09-27: complete; implementation accepted by Astra director w4:p2.

- User requirement: remove unnecessary workbench call-limit settings. The brief defines the bounded scope.
- Director UI/contracts/docs commit: e9349d3. Backend changes were delivered by independent Terra session workbench-no-limits, pane w4:pE; worker is idle and ownership is transferred to director.
- Result: no paid-provider or adapter-invocation limit fields/controls/refusal paths in full or standalone experiments. Actual calls, usage, failures, isolation and replay behavior remain observable. Generic runtime budget infrastructure is outside this change.
- Director inspected the backend diff, confirmed template/config/envelope alignment with OpenAPI, removal of experiment-specific budget constructors, preserved tool-free/no-usage-write configuration, and two-action observation coverage.
- Verification: cargo check --bin tsuki-core-rust passed; cargo test --bin tsuki-core-rust passed 173/173. Worker commands used CARGO_TARGET_DIR=/tmp/tsuki-workbench-cargo-target from core. Web behavior tests passed 17/17; python3 api-specs/tests/validate_contracts.py passed (22 paths, 91 schemas, 24 operations, 8 fixtures). Browser fixture smoke /tmp/tsuki-workbench-browser.py passed: read-only inspection, exact node replay, whole editing/execution, no budget controls, mobile width, no JS errors. git diff --check passed.
- No paid provider calls, process stops, runtime env additions, or deployment operations. Existing local backend still needs updated process startup to expose the previously added routes; current process was not restarted under the user's standing process restriction. UI assets are served from disk.
- Commits: task assignment 0595a42, UI/API/docs e9349d3, backend and completion record in the final commit containing this file.
