# Event Execution Workbench Status

Updated: 2026-09-12T15:37:03+09:00
State: first persistence and component work items ready; worker startup pending.
Owner: `tsuki-event-orch`, independent `gpt-5.6-sol` orchestrator in Herdr `w4:p6`.
Brief: [brief.md](brief.md).
Repository: `/home/kino/src/tsuki`, branch `main`, initial HEAD `dbae0ea`.
Initial uncommitted changes: none.

## Sessions

- Director: Herdr `w4:p2`, user-facing Astra session.
- Orchestrator: created sibling pane `w4:p6`; starting `tsuki-event-orch` with model `gpt-5.6-sol`, `--approve-for-me --no-alt-screen`.

## Work Items

- [execution-persistence](work/execution-persistence.md): durable records, claim/recovery transitions, causality references, usage persistence, and focused DB tests. Planned `gpt-5.6-sol` worker; complex transactional/uncertainty semantics justify the model.
- [component-workbench](work/component-workbench.md): reusable typed Decision/contributor execution, standalone CLI, explicit fixture/provider boundary, budgets, and focused offline tests. Planned `gpt-5.6-terra` worker.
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

## Pending Operations and Next Actions

- Start the two recorded independent workers in sibling Herdr panes and record their pane/name ownership immediately.
- Inspect and implement the orchestrator-owned canonical persistence/publication failure boundary without overlapping worker paths.
- Implement persistence/isolation correctness first, then the complete standalone Decision milestone and the remaining execution-management, component, observability, UI, documentation, and verification scope.
