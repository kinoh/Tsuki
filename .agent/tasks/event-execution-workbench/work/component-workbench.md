# Component Workbench Work Item

Updated: 2026-09-12T15:37:03+09:00
State: ready for worker startup.
Owner: transfers from `tsuki-event-orch` to the worker named in `status.md` when prompted.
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
