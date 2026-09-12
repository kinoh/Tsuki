# Event Execution Workbench Status

Updated: 2026-09-12T15:57:22+09:00
State: standalone component milestone committed; persistence active; LLM call-accounting continuation ready.
Owner: `tsuki-event-orch`, independent `gpt-5.6-sol` orchestrator in Herdr `w4:p6`.
Brief: [brief.md](brief.md).
Repository: `/home/kino/src/tsuki`, branch `main`, initial HEAD `dbae0ea`.
Initial uncommitted changes: none.

## Sessions

- Director: Herdr `w4:p2`, user-facing Astra session.
- Orchestrator: created sibling pane `w4:p6`; starting `tsuki-event-orch` with model `gpt-5.6-sol`, `--approve-for-me --no-alt-screen`.
- Persistence worker: `tsuki-event-store`, independent `gpt-5.6-sol` in Herdr `w4:p5`, active on [execution-persistence](work/execution-persistence.md). Work-record ownership transferred when prompted.
- Component worker: `tsuki-component-lab`, independent `gpt-5.6-terra` in Herdr `w4:p7`, active on [component-workbench](work/component-workbench.md). Work-record ownership transferred when prompted.

## Work Items

- [execution-persistence](work/execution-persistence.md): durable records, claim/recovery transitions, causality references, usage persistence, and focused DB tests. Planned `gpt-5.6-sol` worker; complex transactional/uncertainty semantics justify the model.
- [component-workbench](work/component-workbench.md): reusable typed Decision/contributor execution, standalone CLI, explicit fixture/provider boundary, budgets, and focused offline tests. Planned `gpt-5.6-terra` worker.
- [llm-call-accounting](work/llm-call-accounting.md): every tool-loop provider call, unknown-aware aggregation, per-call errors/usage, and component-envelope mapping. Related `gpt-5.6-terra` continuation in `w4:p7`.
- Orchestrator-owned integration: ingress/event publication correctness, pipeline execution management, AppState/server/API/UI wiring, architectural docs/ADR, full verification, and serialized commits.

## Checks and Evidence

- Read root/core AGENTS and documentation policy.
- Read coordination director/task-state and Herdr skills.
- Confirmed `HERDR_ENV=1`; Herdr control requires sandbox escalation in director environment and read-only discovery succeeded with automatic approval.
- `.agent/` paths are not ignored. No runtime, LLM, database, test, or deployment process was started.
- Scope facts and authorization are recorded in brief.
- Initial task records committed as `c86cb21`.
- First startup exited because Codex rejects simultaneous `--sandbox workspace-write` and `--approve-for-me`. Confirmed the pane returned to a shell before retrying with only `--approve-for-me`, which already selects workspace-write. No agent turn or implementation ran in the failed attempt.
- Orchestrator startup succeeded in `w4:p6`; it read the brief, status, root/core instructions, documentation policy, Agent Coordination orchestrator/task-state references, and Herdr skill. `HERDR_ENV=1` and Herdr client/server protocol 22 compatibility were verified.
- Ownership transferred from the director to `tsuki-event-orch` at 2026-09-12T15:35:11+09:00. Actual Git state was clean at `06ce242`; `main` was two task-record commits ahead of `origin/main`.
- `0f920f4 fix: gate event publication on persistence` makes canonical append the gate before broadcast and conversation-recall projection, returns typed persistence/projection outcomes, logs correlated failures, and adds focused failure-order tests.
- `98ac320 fix: propagate canonical event failures` separates ingress persistence from reasoning disposition and propagates canonical failures through WebSocket pipeline, trigger/admin endpoints, scheduler, and self-improvement processing instead of continuing dependent behavior.
- `06becd7 feat: add standalone component workbench` implements typed Decision/contributor inputs and origins, shared runtime/standalone executors, strict fixtures, explicit finite paid-call budgets, no-action success, and standalone inspect/run CLI. Scoped static checks passed; Cargo verification remains pending integrated persistence compilation.
- `rustfmt --edition 2021 --check core/src/application/event_service.rs` and formatting of the other changed Rust files succeeded; `git diff --check` succeeded before both implementation commits.
- Initial focused Rust test preparation found the pinned `rmcp` Git dependency absent from the local Cargo cache. The director clarified that pinned dependency downloads are authorized while offline verification still forbids live provider/production-service calls. `env CARGO_HOME=/tmp/tsuki-event-workbench-cargo-home CARGO_TARGET_DIR=/tmp/tsuki-event-workbench-target cargo fetch --locked` then completed successfully with escalation. Focused/full compilation waits for the two active workers to reach coherent checkpoints so their shared-worktree partial edits are not mistaken for integration failures.

## Pending Operations and Next Actions

- Inspect and implement the orchestrator-owned canonical persistence/publication failure boundary without overlapping worker paths.
- Implement persistence/isolation correctness first, then the complete standalone Decision milestone and the remaining execution-management, component, observability, UI, documentation, and verification scope.

## Pending Operations

- `tsuki-event-store` is implementing the durable persistence substrate in the shared worktree. Inspect with `herdr agent get/read tsuki-event-store`; do not rerun or reassign until its work record and actual files are reconciled.
- `tsuki-component-lab` is implementing typed standalone Decision/contributor execution in the shared worktree. Inspect with `herdr agent get/read tsuki-component-lab`; do not rerun or reassign until its work record and actual files are reconciled.
- Both workers were instructed not to stage or commit. The orchestrator owns serialized staging/commits after each reported coherent checkpoint.
