# Component Workbench Work Item

Updated: 2026-09-12T15:55:36+09:00
State: ready for orchestrator commit; Cargo verification intentionally deferred to serialized integration.
Owner: `gpt-5.6-terra` worker in Herdr `w4:p7` (ownership transferred by the assignment prompt).
Role/model: independent worker, `gpt-5.6-terra` for bounded typed-component refactoring, CLI implementation, and offline tests.
Reporting destination: orchestrator `tsuki-event-orch` in Herdr `w4:p6`.
Repository: `/home/kino/src/tsuki`, branch `main`, shared working tree.
Skill: `/home/kino/.codex/skills/agent-coordination/SKILL.md` using the worker role.
Parent brief: [../brief.md](../brief.md).

## Assignment

Implement reusable typed component execution centered on a complete standalone Decision slice, then cover individual deliberation contributors.

- Define serializable typed input/config/output envelopes for Decision and a single named deliberation contributor. Label captured, imported, and synthetic/edited input origins explicitly.
- Make saved or hand-authored Decision input executable without cognition, a server, Memgraph, production state, or external tools. It must use the same Decision component contract as runtime callers.
- Add CLI parsing/execution for inspecting a saved record without provider invocation and for running with an explicitly selected adapter/config. Offline verification must use an explicit test double/fixture path; never fall back to a real provider.
- Introduce a finite paid-call budget contract with explicit units/counts, consumption, and remaining allowance. A zero/exhausted budget must stop before a call. Unknown provider usage must remain unknown rather than zero.
- Make a single contributor individually runnable; do not route it through the full contributor batch.
- Preserve Decision's ability to return zero actions as a successful output.
- Expose rendered prompt, selected model/settings, duration, per-call usage/error, and typed output in the result envelope without feeding observability back into the model input.
- Add focused offline tests for saved/synthetic Decision input, inspection without provider invocation, zero-action success, budget enforcement, missing fixture failure, and individual contributor execution.

## File Ownership and Integration Boundary

Worker-owned:

- `core/src/application/thought_process_service.rs`.
- `core/src/llm.rs` only when needed for adapter-level call accounting; report before broad changes.
- `core/src/cli.rs` and `core/src/main.rs` for standalone commands.
- New component-workbench/application files under `core/src/application/`.
- Focused test files for this component contract.
- This work record.

Orchestrator-owned/shared; do not edit without first reporting the need:

- `core/src/db.rs`, event/execution persistence files owned by the persistence worker.
- `core/src/app_state.rs`, `core/src/server_app.rs`, `core/src/application/mod.rs`, `core/src/application/pipeline_service.rs`, `core/src/application/event_service.rs`.
- `core/static/debug_ui.html`, `api-specs/*`, `docs/*`, `.agent/tasks/event-execution-workbench/status.md`.

Leave shared module-root declarations as explicit integration notes. Keep persistence behind a result/envelope boundary so the orchestrator can wire the persistence worker's records later.

## Constraints

- Read root `AGENTS.md`, `core/AGENTS.md`, the parent brief, task-state reference, and worker-role reference before editing.
- Use `apply_patch`. Do not read or operate on ignored files, `.env`, production data, or secrets.
- Do not run live providers, servers, production tasks, or integration scenarios.
- Do not add implicit default limits, provider fallback, external action execution, or production memory writes.
- The shared Git index/HEAD is serialized by the orchestrator. Do not stage or commit until the orchestrator explicitly tells you to; report a coherent checkpoint and wait.
- Preserve unrelated concurrent changes. Before each edit and verification, inspect the paths you own for overlapping modifications.

## Completion Evidence

Update this record with changed paths, typed contract details, exact offline test commands/results, uncommitted files, and integration requirements. Report to `tsuki-event-orch`; do not send scope or final reports directly to the director.

## Execution Log

- 2026-09-12T15:40:14+09:00 — Confirmed the worker role/model, task-state and worker-role procedures, root and `core/AGENTS.md`, task brief/status, and a clean worker-owned path set on `main` (currently four commits ahead of `origin/main`). `.agent/` is not ignored. Intended next action: inspect only the assigned component, LLM adapter, and CLI sources plus focused tests, then record a concrete contract plan before modifying code. Herdr control discovery from this sandbox returned `PermissionDenied`; retry via the required approved escalation is pending so the startup checkpoint can be sent to `tsuki-event-orch` in `w4:p6`.
- 2026-09-12T15:47:00+09:00 — Source inspection confirms that `DecisionService::decide` and `PromptDeliberationContributor::contribute` each make one direct `LlmAdapter::respond` call; the runtime config for both has no tools and `max_tool_rounds: 0`. Existing `DecisionContext`, `DeliberationContributions`, `DecisionOutput`, and prompt renderers are serializable/reusable, while `run_deliberation_contributors` is batch-only. Planned change, confined to worker-owned paths: add serializable Decision/contributor input, origin, adapter/config, finite paid-call-budget, per-call observation, and result-envelope contracts in `thought_process_service.rs`; route existing Decision/contributor runtime callers through those contracts; add standalone saved-record inspect/run helpers and strict JSON fixture adapter; add CLI command parsing plus `main.rs` dispatch. The fixture path will be explicit and missing/invalid fixture input will fail; no provider, server, DB, graph, action executor, or production state will be started. No `llm.rs` change is planned because this component slice intentionally uses tool-free one-call adapters and fixture usage can be decoded locally; unknown usage will be represented explicitly, never as zero. Next action: recheck owned-path overlap, then patch implementation and focused offline tests.
- 2026-09-12T15:50:32+09:00 — Initial implementation and focused tests are present only in `core/src/application/thought_process_service.rs`, `core/src/cli.rs`, and `core/src/main.rs`; no tests have run. Before the coordination correction, a global `cargo fmt` was run once. The resulting shared tree also contains concurrent persistence-worker changes in `core/src/db.rs`, `core/src/execution_store.rs`, and `work/execution-persistence.md`; this worker will not infer which portions of `db.rs` are mechanical formatting and will not modify them. Per the orchestrator's correction, global `cargo fmt` and all Cargo compile/test commands are paused until its checkpoint. Next action: run `rustfmt --edition 2021 --check` only on the three owned Rust paths, then continue source-level/static review; the persistence worker/orchestrator will reconcile any global-format effect.
- 2026-09-12T15:51:15+09:00 — The first `rustfmt --edition 2021 --check` invocation named only owned paths, but including `main.rs` caused Rustfmt module discovery to inspect concurrent `core/src/db.rs`; it reported a formatting diff there. This was a check-only command: no files were written, and the chained owned `git diff --check`/`rg` commands did not run after Rustfmt exited nonzero. Subsequent Rustfmt checks must disable child-module traversal so they cannot inspect concurrent persistence sources. The orchestrator was notified.
- 2026-09-12T15:53:45+09:00 — Implemented the Decision/contributor workbench in `core/src/application/thought_process_service.rs`, CLI parsing in `core/src/cli.rs`, and direct standalone dispatch in `core/src/main.rs`. The contracts now carry explicit captured/imported/synthetic/edited/runtime origins; adapter/model settings; runtime-versus-experiment authorization; finite `llm_adapter_call` limit/consumed/remaining accounting; rendered prompts; duration; call-level usage (`unknown` remains a tagged unknown rather than zero); typed output; and failure state. Fixture execution is JSON-only and errors on missing/invalid fixtures, with no adapter fallback. A zero paid budget blocks `response_api` before `LlmAdapter::respond`; fixtures consume zero paid units. `DecisionService` and `PromptDeliberationContributor` now invoke the same component executors as standalone calls; runtime construction carries the selected model/settings where this worker owns it. Focused unit tests cover saved synthetic input plus fixture zero-action success, inspection without adapter access, budget-stop-before-call, missing fixture failure, and single contributor execution/budget consumption. Static checks passed: `rustfmt --edition 2021 --check --config skip_children=true core/src/application/thought_process_service.rs core/src/cli.rs core/src/main.rs` and `git diff --check --` for the same owned paths. No Cargo compile/test command has run. Integration note: `core/src/server_app.rs` still constructs `DecisionService::new`, so its component-debug branch has explicit runtime mode but unknown model settings; orchestrator-owned wiring should adopt `with_execution_config(..., runtime_component_config)` or equivalent if that branch must persist selected settings. Uncommitted owned implementation paths: the three files above plus this work record. Next action: await the persistence worker checkpoint, then run focused offline tests with `CARGO_TARGET_DIR` under `/tmp` and report exact results.
- 2026-09-12T15:55:36+09:00 — Orchestrator instructed this worker to finalize without waiting for persistence and to leave integrated Cargo tests to the serialized post-commit phase. Final owned files for that commit: `core/src/application/thought_process_service.rs`, `core/src/cli.rs`, `core/src/main.rs`, and this work record. Final static evidence remains the scoped Rustfmt and owned `git diff --check` commands above; Cargo compile/test verification is intentionally **not run**. Do not stage or commit from this worker. Integration requirement remains the `server_app.rs` `DecisionService::new` metadata wiring note; no shared files were edited.
