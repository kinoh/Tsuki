# Backend worker assignment

## Director follow-up acceptance fixes
Base implementation committed by director after six fixture tests passed. Ownership remains with this worker for the following bounded fixes; no Git mutations.

1. RecordingActionAdapter currently pushes a rejected invocation into attempts, so limit=0 reports consumed=1. Count only actual inner.respond calls; refused invocation must leave consumed=0/calls=[] while preserving concrete Action failure. Test this and exhaustion after one actual call.
2. Validate all concrete cognition/Decision/contributor input contracts before creating an execution; duplicate available action names currently can return Err after start with no terminal observation. Make preflight validation reusable from HTTP. Map preflight errors to 400 and persistence/orchestration errors to 500 (currently all map to 400). Preserve service validation for non-HTTP callers. Add tests that invalid complete inputs cause no persistence/provider activity and storage failures are not client-validation errors.
3. Add explicit logs for full execution start/end, component start/end with execution_id/component_call_id/component/state and concrete error. No prompt/input bodies in logs. Existing generic Action logs alone cannot correlate a whole experiment.
4. Preserve actual Action rendered prompts in the full result envelope's rendered_prompt (capture actual LlmRequest.input in RecordingActionAdapter; join actual requests with labeled ordinals, do not invent a prompt for perform_task inspection). Initial component call's prompt can remain null because later prompts depend on prior action results; UI will read the completed full Action envelope prompt. This uses the existing schema field; no new API fields.
5. Broaden relevant verification to existing component experiment/thought process tests because shared helpers changed. Use same external target path. Do not touch UI/docs/OpenAPI. Report results and update this record.

Role worker, model gpt-5.6-terra. Report directly to Astra via final response and this record. Do not delegate.

## Execution record

- Last updated: 2026-09-27 JST
- Authorization and scope confirmed: implement only the isolated full-experiment/template backend plus focused Rust tests; no commit or staging. `core/src/application/*.rs`, `core/src/server_app.rs`, relevant server DTOs, and this record are owned by this worker. UI/API specs/docs are excluded.
- Observed initial worktree: `work/ui.md` is modified by the UI worker; it is outside this worker's ownership and will not be touched. No ignored-file operation is planned.
- Intended action: inspect the existing component experiment persistence, isolated cognition/action execution, runtime prompt/module configuration, and admin routes; then add a bounded `full_experiment` application service and endpoint DTO/routes that reuse those facilities without production effects. Subsequent record entries will capture each edit and Cargo verification outcome.
- Observed reusable seams: `capture_basic_thought_process_config` captures effective prompts/model and active modules; `execute_component_experiment_with_adapter` accepts a supplied adapter; isolated cognition and action dispatch already retain exact typed inputs. The component persistence layer was split so an enclosing execution can finish multiple calls without creating duplicate execution records.
- Director review incorporated: result components are untagged envelopes; components start persistence before adapters; contributor input/render/decode reuses existing services; configuration/name/template validation occurs before provider work. Template/full DTOs and `/admin/thought-process/experiments/template|full` routes were added.
- Action representation decision: the persisted Action component-call input remains the immutable start observation with empty `fixture_effects`. The successful full result contains the flat Action envelope plus `replay_input` with captured fixture effects; it is persisted as `executions.output`. This permits replay without rewriting the original component call.
- Cargo check outcome: `CARGO_TARGET_DIR=/tmp/tsuki-workbench-cargo-target cargo check --bin tsuki-core-rust` passed (only pre-existing/general dead-code warnings). An earlier check also exposed the repository's missing `core/static/debug_ui.html` include, but the subsequent binary check passed after the UI worker created/updated the asset.
- Actual Action accounting now uses a recording tool-free adapter: only real `respond` attempts are recorded with elapsed time, usage/provider traces, and errors. `perform_task` inspect produces zero attempts. Invocation-limit refusal is represented as a finished failed Action/full execution after the Action call has been started.
- Verification completed:
  - `cd core && CARGO_TARGET_DIR=/tmp/tsuki-workbench-cargo-target cargo check --bin tsuki-core-rust` passed. The general dead-code warnings are pre-existing/non-blocking.
  - `cd core && CARGO_TARGET_DIR=/tmp/tsuki-workbench-cargo-target cargo test --bin tsuki-core-rust application::full_experiment_service::tests` passed: 6 fixture-only tests. They cover complete DAG/persistence/replay input, decision failure short-circuit, no-action terminal state, rejected shared paid limit before persistence/network, zero adapter attempts for `perform_task` inspect, and started Action invocation-limit failure.
  - `cd core && cargo fmt` and repository-root `git diff --check` passed.
- Current state: implementation and focused verification complete. No ignored files, environment files, processes, staging, or commits were touched. UI/status/debug-ui files are concurrent work owned by others and were left unchanged.
- Handoff: Astra should integrate/inspect the backend changes, run broader verification as appropriate, and serialize staging/commit.

## Follow-up execution record

- Completed the five director acceptance fixes plus the later Action failure-path check. `RecordingActionAdapter` records only calls that reach its inner adapter; rejected limits leave `consumed=0` and `calls=[]`. It captures the exact request input for successful/failed actual calls, and the Action envelope now stores labeled recorded prompts in `rendered_prompt`.
- Added reusable `preflight_full_experiment`, which validates config plus concrete cognition/contributor/Decision input contracts before persistence. HTTP invokes preflight as 400; all execution/persistence errors map to 500. The service retains preflight for non-HTTP callers.
- Added `FULL_EXPERIMENT_START|END` and `FULL_EXPERIMENT_COMPONENT_START|END` logs with execution/component IDs, component, state, and concrete error only (no input/prompt body).
- Action replay capture runs only when every Action succeeded. An unsupported-but-available action now remains a persisted failed Action/full execution with no `replay_input`, rather than returning from replay capture and leaving its call unfinished.
- Follow-up verification completed with the external target:
  - `cargo test --bin tsuki-core-rust application::full_experiment_service::tests`: 10 passed.
  - `cargo test --bin tsuki-core-rust application::component_experiment_service::tests`: 7 passed.
  - `cargo test --bin tsuki-core-rust application::thought_process_service::tests`: 36 passed.
  - `cargo test --bin tsuki-core-rust full_experiment_http_error_classes_keep_storage_out_of_client_errors`: 1 passed.
  - `cargo fmt`, `git diff --check`: passed.
- No ignored files, processes, staging, or commits touched. Remaining modified UI/status files are concurrent work and outside this assignment.

Read ../brief.md and repository/core AGENTS. Implement full isolated execution and template API per exact brief contract. Allowed writes: core/src/application/*.rs (only necessary experiment/thought-process service changes and new service/test module), core/src/server_app.rs, relevant core/src server DTO module if necessary, and this record. UI/API spec/docs owned by others. Reuse component validation, rendering, decoding, cognition composer, shared action sequencing. Avoid duplicate orchestration semantics or invoking normal runtime dry-run with production capabilities. Construct adapters with one shared ProviderRequestBudget and tool-free configuration. Persist single full_experiment record and per-node calls including exact typed input, origin/settings/prompt/output, provider usage, failures. Preserve partial observations on errors. No external effects/canonical writes/production memory/usage. Template should use effective runtime model/prompts and actual active contributor modules, explicit synthetic empty-memory snapshot with available actions from actual configured contract. No hardcoded prompt instructions; no arbitrary paid default. Live limits 0 in draft template require choice; validate execution limits fail-fast. Action can generate tool-free response via existing executor inspect path; record its exact input and realized effects as fixtures for isolated replay. If this requires contract refinement, ask director explicitly.

Add focused fixture-only Rust tests for full graph, persistence linkage, no action, failure short-circuit, shared paid limit rejection without network. Coordinate Cargo resource: you own Cargo testing; use a nonignored external target path under /tmp if repo target is ignored, do not inspect .env or ignored files. No stage/commit (director serializes). No stop existing processes. Initial state assigned, next investigate and implement. Include commands/check outcomes and limitations in final report.
