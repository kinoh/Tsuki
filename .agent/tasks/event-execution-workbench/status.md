# Event Execution Workbench Status

Updated: 2026-09-12T18:48:56+09:00
State: persisted Decision/contributor experiments are worker-complete and under server/API integration; projection repair is finishing focused verification; kind-isolated runtime recovery and lease-safe lifecycle integration are active.
Owner: `tsuki-event-orch`, independent `gpt-5.6-sol` orchestrator in Herdr `w4:p6`.
Brief: [brief.md](brief.md).
Repository: `/home/kino/src/tsuki`, branch `main`, initial HEAD `dbae0ea`.
Initial uncommitted changes: none.

## Sessions

- Director: Herdr `w4:p2`, user-facing Astra session.
- Orchestrator: created sibling pane `w4:p6`; starting `tsuki-event-orch` with model `gpt-5.6-sol`, `--approve-for-me --no-alt-screen`.
- Persistence worker: `tsuki-event-store`, independent `gpt-5.6-sol` in Herdr `w4:p5`; [execution-persistence](work/execution-persistence.md) is committed and its related runtime-execution continuation is done/commit-ready.
- Component worker: `tsuki-component-lab`, independent `gpt-5.6-terra` in Herdr `w4:p7`; the initial component workbench and LLM-call accounting are committed, and provider-request-budget is reclaimed for the orchestrator's commit.

## Work Items

- [execution-persistence](work/execution-persistence.md): complete in `fbebd54`; durable records, claim/recovery transitions, causality references, usage persistence, and focused DB tests.
- [component-workbench](work/component-workbench.md): complete in `06becd7`; reusable typed Decision/contributor execution, standalone CLI, strict fixtures, internal adapter-invocation budgets, and focused offline tests.
- [llm-call-accounting](work/llm-call-accounting.md): complete in `80e50dd`; every tool-loop provider call, unknown-aware aggregation, per-call errors/usage, and component-envelope mapping.
- [runtime-execution](work/runtime-execution.md): complete in `41ccce9`; atomic ingress enqueue, durable claim processing, restart recovery, execution/component/event-reference persistence, and experiment isolation.
- [provider-request-budget](work/provider-request-budget.md): complete in `45c0590`; concurrency-safe finite allowance is enforced before every actual LLM or paid embedding provider request and is wired into both main and standalone crate roots.
- [component-experiments](work/component-experiments.md): worker checkpoint complete and commit-ready; 7/7 service, 1/1 saved Decision, 1/1 individual contributor, and 4/4 CLI tests pass offline. Orchestrator is wiring authenticated persisted HTTP runs with the configured explicit claim lease.
- [projection-repair](work/projection-repair.md): implementation and focused verification in progress in `w4:p5`; includes atomic pending projection state, explicit canonical-event replay, earliest same-kind lease query, and kind-filtered stale recovery.
- [isolated-components-and-embedding](work/isolated-components-and-embedding.md): planned immediately after component/projection serialization; isolated cognition/action experiments plus explicit execution-scoped Gemini embedding observations.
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
- The resumed orchestrator reconciled both workers after their usage-limit interruptions without substituting roles or models. The director's continuation amendment remains part of the authoritative brief and is included in the next serialized commit.
- Durable persistence now provides typed execution, claim/recovery, component-call, explicit event-reference, nullable per-call usage, and projection-state records. Atomic eligible ingress persistence commits the canonical event, pending execution, and source reference together or rolls all three back.
- Final post-change persistence verification used `CARGO_HOME=/tmp/tsuki-event-workbench-cargo-home CARGO_TARGET_DIR=/tmp/tsuki-event-workbench-target cargo test execution_store::tests --no-fail-fast` from `core/`: 11 passed, 0 failed, 93 filtered out. Scoped rustfmt and diff checks also pass. No provider or production service was invoked.
- LLM adapter accounting now retains every provider round, including a failed follow-up, with response identity, timing, nullable usage, recorder outcome, and error. Aggregate fields stay unknown when any round is unknown, while the component budget still counts one adapter invocation. Final offline checks: `llm::tests` 4/4 and `component_observation_preserves_provider_calls_without_spending_extra_budget` 1/1.
- Admin execution inspection now has typed list, event-filtered list, detail, projection-evidence, and explicit completion-unknown disposition HTTP boundaries. The matching OpenAPI contract distinguishes execution/component/reference/call/projection records and preserves nullable usage. Integrated `cargo check --tests` passed using the authorized `/tmp` Cargo roots; OpenAPI YAML parsed successfully with the local Python YAML library.
- Architecture documentation now separates autonomous event modules from typed in-execution components and records the durable claim, completion-unknown, explicit causality, projection-repair, experiment-capability, and actual provider-request budget decisions in a dated ADR and current workbench spec.
- Provider request budgets now use one lock-protected shared `paid_provider_request` allowance per experiment. Reservations are irreversible and happen before each Response API initial/follow-up request or non-empty Gemini embedding transport; exhaustion is recorded before transport with unknown usage preserved. Final offline tests pass in both the main binary (1/1 budget, 5/5 LLM, 2/2 embedding) and the standalone `link_submodule_concepts` binary after explicit root wiring (1/1, 5/5, 2/2).
- Runtime worker handoff is complete: its final offline check passed, focused execution-store/application tests passed 15/15, 9/9, 24/24, 8/8, and 3/3, scoped Rustfmt passed, and the full shared-tree diff check passed. The orchestrator is independently reviewing and rerunning proportional checks before committing only the recorded runtime paths.
- Orchestrator integration verification ran `env CARGO_HOME=/tmp/tsuki-event-workbench-cargo-home CARGO_TARGET_DIR=/tmp/tsuki-event-workbench-target cargo test --bin tsuki-core-rust --offline --no-fail-fast` from `core/`: 130 passed, 0 failed. No provider, graph, server, production service, or repository-local ignored output was used. The only `unused_must_use` is the known scheduler-notice ingress result, which remains an orchestrator-owned lifecycle fix; runtime execution APIs remain dead-code warnings until that wiring lands.
- Interruption audit: an attempt to send `Ctrl+C` to `tsuki-event-store` (`w4:p5`) was denied by automatic review. A later rendered transcript contains a `Ran ...` block with no output, but neither successful key delivery nor any affected foreground operation was independently verified; both remain unknown. Read-only pane evidence establishes that the nested handoff returned, the worker subsequently ran its final Git/Rust/Cargo checks, wrote the complete durable record, and reached Herdr `done`; no implementation/test process interruption or lost artifact is visible. No further interruption investigation or operation will be attempted.
- Scheduler notices now enter the same atomic canonical-event/execution/source-reference path directly from the Scheduler module. The lossy broadcast consumer and its discarded pipeline `Result` were removed; the canonical `scheduler.notice` is itself the runtime input. Offline scheduler-contract/runtime-snapshot tests passed 3/3, the existing runtime execution tests passed 9/9 after the change, and the integrated main-binary unit suite passed 132/132 with no `unused_must_use` warning.
- Runtime lifecycle integration is in progress with a required 60,000 ms claim lease interpreted only as a crash-recovery deadline. The target replaces indefinitely stuck running claims with one-minute post-claim detection; it is not claimed as provider-latency tuning. The worker sleeps until the earliest persisted deadline or a `Notify` wake, never an arbitrary poll interval. A concurrent lease-expiry test is being added to prove an in-flight paid/effect boundary transitions to non-claimable `completion_unknown` and cannot be duplicated.
- The lease-expiry paid-effect test now passes at the shared checkpoint: recovery after the durable `completion_may_be_unknown` checkpoint changes the execution to `completion_unknown`, a replacement same-kind claim finds no work, and the original claim's late terminal write is rejected. Runtime recovery now calls `recover_stale_of_kind(RUNTIME_EXECUTION_KIND, now_ms)`; expired foreign component experiments remain outside runtime recovery.
- Persisted Decision and one-contributor HTTP handlers now assemble the shared experiment service with `AppConfigState.execution.claim_lease_ms`, exact-ID claiming, and separate adapter-invocation/provider-request accounting. The legacy unbudgeted Decision and batch-deliberation component route is being disabled; OpenAPI and UI integration remain before serialization.
- `rustfmt --edition 2021 --check core/src/application/event_service.rs` and formatting of the other changed Rust files succeeded; `git diff --check` succeeded before both implementation commits.
- Initial focused Rust test preparation found the pinned `rmcp` Git dependency absent from the local Cargo cache. The director clarified that pinned dependency downloads are authorized while offline verification still forbids live provider/production-service calls. `env CARGO_HOME=/tmp/tsuki-event-workbench-cargo-home CARGO_TARGET_DIR=/tmp/tsuki-event-workbench-target cargo fetch --locked` then completed successfully with escalation. Focused/full compilation waits for the two active workers to reach coherent checkpoints so their shared-worktree partial edits are not mistaken for integration failures.

## Pending Operations

- Durable persistence was serialized as `fbebd54 feat: add durable execution persistence`, including the director-only continuation amendment and final 11/11 focused-test evidence.
- Provider request budgeting was serialized as `45c0590 feat: enforce provider request budgets` without staging runtime/API work in progress.
- Durable runtime execution was serialized as `41ccce9 feat: process events through durable executions` without the unrelated component-experiment record or static UI drafts.
- Serialize the verified direct scheduler-ingress increment with its same-day event-contract documentation.
- Wire atomic ingress to durable runtime claims, restart recovery, explicit terminal outcomes, component inspection records, source/consumed/produced references, and projection repair state.
- Complete persisted execution/component APIs, Web UI save/import/run/compare flows, experiment capability isolation, embedding accounting, API/design/ADR documentation, and full offline verification. The initial component milestone is not the terminal state.
