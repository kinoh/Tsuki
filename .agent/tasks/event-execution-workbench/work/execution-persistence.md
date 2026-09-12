# Execution Persistence Work Item

Updated: 2026-09-12T15:37:03+09:00
State: ready for worker startup.
Owner: transfers from `tsuki-event-orch` to the worker named in `status.md` when prompted.
Role/model: independent worker, `gpt-5.6-sol` because durable claim, recovery, and unknown-side-effect semantics require a coherent transactional design.
Reporting destination: orchestrator `tsuki-event-orch` in Herdr `w4:p6`.
Repository: `/home/kino/src/tsuki`, branch `main`, shared working tree.
Skill: `/home/kino/.codex/skills/agent-coordination/SKILL.md` using the worker role.
Parent brief: [../brief.md](../brief.md).

## Assignment

Implement the durable persistence substrate for event execution and component inspection.

- Add explicit execution, component-call, source/consumed/produced event-reference, usage, and projection-state records with typed Rust representations.
- Support atomic claiming of pending eligible execution work, status transitions, lease/restart recovery, and explicit terminal states including completed-with-no-action, failed, budget-stopped, and completion-unknown.
- A stale running claim must never silently become retryable when a paid call or external side effect may already have completed. Represent the uncertainty and require an explicit operator disposition.
- Preserve exact source/consumed/produced event IDs; do not infer causality from timestamps.
- Record unknown usage as unknown rather than zero. Include a call kind that can represent both LLM and embedding calls.
- Add focused offline DB/store tests for claim exclusivity, stale-claim recovery, no-action completion, unknown completion, event-reference persistence, and unknown usage.
- Fail fast on invalid transitions and log errors with execution/component/call identities at the application boundary exposed by this work.

## File Ownership and Integration Boundary

Worker-owned:

- `core/src/db.rs` for schema and low-level persistence changes.
- New top-level execution persistence/model files under `core/src/`, with names chosen to make responsibility explicit.
- Focused unit/integration test files needed only for this persistence substrate.
- This work record.

Orchestrator-owned/shared; do not edit without first reporting the need:

- `core/src/main.rs`, `core/src/cli.rs`, `core/src/app_state.rs`, `core/src/server_app.rs`.
- `core/src/application/mod.rs`, `core/src/application/pipeline_service.rs`, `core/src/application/event_service.rs`, `core/src/application/thought_process_service.rs`.
- `core/static/debug_ui.html`, `api-specs/*`, `docs/*`, `.agent/tasks/event-execution-workbench/status.md`.

Design the persistence API so the orchestrator can wire it through the shared files. New module declarations in shared module roots must be left as an explicit integration note rather than edited.

## Constraints

- Read root `AGENTS.md`, `core/AGENTS.md`, the parent brief, task-state reference, and worker-role reference before editing.
- Use `apply_patch`. Do not read or operate on ignored files, `.env`, production data, or secrets.
- Do not run live providers, servers, production tasks, or integration scenarios.
- Use task-specific fresh `/tmp` paths for DB tests; do not reuse repository ignored data.
- The shared Git index/HEAD is serialized by the orchestrator. Do not stage or commit until the orchestrator explicitly tells you to; report a coherent checkpoint and wait.
- Preserve unrelated concurrent changes. Before each edit and verification, inspect the paths you own for overlapping modifications.

## Completion Evidence

Update this record with changed paths, transition guarantees, exact offline test commands/results, uncommitted files, and any integration requirements. Report to `tsuki-event-orch`; do not send scope or final reports directly to the director.
