# Event Execution Workbench

## Authorized revision — 2026-09-12T20:20+09:00

This section supersedes incompatible historical scope below. After reviewing the architecture,
the user explicitly authorized implementation ("実装") of the correction proposed by main Astra:

- Complete the existing thought-process model, not a new distributed job scheduler. Keep typed
  cognition -> active deliberation contributors -> decision -> selected action execution. The
  existing May 6 model deliberately runs active contributors; a low-cost LLM selector is a
  documented future option, not a new requirement in this revision.
- Remove the newly added database queue, claims, leases, worker ownership, recovery/requeue, and
  operator disposition control API. Keep event history and execution/component/provider
  observations. Runtime owns event delivery and invokes processing; observation rows never
  authorize invocation. A recorded start without a finish means unfinished observation, not
  permission to retry. No automatic replay of paid calls or effects is introduced.
- Make cognition, one contributor, Decision and action execution independently runnable from
  CLI and Web using the actual component contracts and shared runtime code. Capture state inputs
  for replay; fixtures replace external dependencies, not the whole component result. Experiments
  do not mutate production memory/events or invoke real external tools/messages. Paid LLM use is
  explicit and finite-budgeted. Prefer embedded response fixtures over server-local fixture paths.
- Collect actual component-owned memory reads/changes, including intended versus applied versus
  failed/unknown changes, without manufacturing successful writes. Preserve unknown usage as null.
- Reconcile pre-existing thought-process output-contract drift against the documented model:
  contributor source/text, Decision selected typed action plus reason, execution realizes effects.
  Do not treat old intent scoring/parsed contributor notation as a required compatibility layer.
- Complete HTTP/CLI/UI/API/docs/fixtures/offline tests and incremental commits. No live paid calls,
  production/server startup, push/deploy, system Python installs, ignored-path operations, or
  existing process stops are authorized. Use the established /tmp Cargo roots.

Main Astra leads directly; only independent Terra/Luna workers via Herdr. All previous workers
have exited and their write ownership is released. The uncommitted lifecycle handoff at 6824035
will be checkpointed before replacement, preserving its history without treating it as the target.
Main owns Git operations and integration. Worker records revision-* define disjoint ownership.

### Integration contracts for this revision

- Execution storage becomes observation-only. `create_execution(NewExecution)` records a start;
  remove eligible_at_ms and all claim/attempt/recovery/disposition fields. Status `started` means
  start observed without terminal observation, not a liveness claim. Terminal observations:
  completed, completed_no_action, failed, budget_stopped; error is explicit. Component records use
  started/completed/failed/budget_stopped. Start/finish methods no longer accept claim tokens.
- Runtime observes eligible primary input events through the existing in-process event delivery;
  it serially invokes the thought process. No polling the executions table, deadline timer, DB
  worklist or restart replay. Delivery lag/errors must be explicitly logged. Event publication
  remains gated on canonical persistence; diagnostic/output events do not recursively trigger it.
- Existing execution GET/list and projection inspection/repair remain. Remove only
  `/admin/executions/{execution_id}/completion-unknown` from the execution-management API.
- Add `/admin/thought-process/experiments/cognition` and `/action-execution` alongside existing
  Decision/contributor routes. Component worker records concrete request/envelope names and JSON
  shapes before UI/API depend on them. Main integrates HTTP handlers/DTOs/main CLI dispatch.
- Raw observation payloads include full reusable component input plus memory_observations and
  memory_changes. Main runtime collector copies these fields; component worker owns their meaning
  and collection. Start snapshots must be available before a paid cognition embedding request.


Updated: 2026-09-12T15:30:00+09:00
Director: user-facing Astra session in Herdr pane `w4:p2`.
Repository: `/home/kino/src/tsuki`, branch `main`.
Initial HEAD: `dbae0ea`; initial worktree was clean.
Assigned execution role: user-facing Astra directly leads implementation and integration; only explicitly bounded Terra/Luna workers are delegated (user revision below).

## User Requirements and Authorization

The user wants to rework Tsuki around an event stream. During event processing the LLM autonomously chooses whether to reply or act; the product must not collapse into a mandatory message/response loop. Thorough Web UI visibility and extremely easy standalone LLM module execution are essential: fear of LLM cost and memory inconsistencies currently makes experimentation uncomfortable.

After discussing concrete implementation, the user explicitly authorized it: "それで実装して！". Implement the complete agreed scope below, with a first usable Decision experiment milestone; that milestone alone is not the end of the assignment. User also explicitly withdrew an intervening hook wording restriction ("hookは無視していい").

Code changes, focused tests, repository documentation, and incremental commits are authorized. Use normal local Git commits; do not push, publish, deploy, change production state, send external messages, or run paid/live-provider experiments against user data. Offline tests and explicit test doubles should establish behavior. Any verification requiring new live spending or production access must be reported separately, not silently performed.

Clarification after the first test preparation check: fetching the repository's pinned Rust/npm build dependencies is normal authorized test preparation. Request the tool's network/filesystem escalation when required and use task-specific `/tmp` caches/output to avoid ignored repository files. "Offline verification" means tests must use test doubles rather than live providers or production services; it does not prohibit downloading pinned build dependencies before those tests. Do not treat a missing local dependency cache as a terminal test blocker before attempting this preparation.

## Agreed Implementation Scope

### Event-driven execution

- Separate ingress persistence from reasoning execution. The current `pipeline_service::handle_input` combines them.
- Add explicit execution management over persisted eligible events, with durable processing/claim state so lossy WebSocket/broadcast notification is not a source of truth or required delivery guarantee.
- Preserve reply/action choice in the LLM and model no-action completion as a successful visible outcome.
- Record triggering and consumed event IDs and relate component executions and produced events explicitly. Do not infer causality from timestamps or adjacency.
- Prevent diagnostic events from entering model history or causing recursive execution. Preserve repeated genuine sensory inputs; delivery idempotency is not semantic deduplication.
- Define restart/failure behavior explicitly. Do not automatically reissue possibly completed external side effects or paid calls when their completion is unknown.

### Shared component execution and standalone operation

- Refactor cognition, individual deliberation contributors, Decision, and action execution into clear typed input/output boundaries reused by full runtime, component APIs, and CLI.
- Reduce dependencies from unrestricted `AppState` to the actual capabilities each component needs. Keep component-owned state responsibilities; do not invent a cross-component effects bus.
- A saved or hand-authored Decision input must run from Web UI or CLI without first executing other LLM components. Standalone Decision must not require full server, Memgraph, or production state startup.
- An individual contributor must be individually runnable, not force a full contributor batch.
- Persist/export/import sufficient input and execution configuration to compare experiments. Label edited/synthetic input explicitly.

### Execution records and observability

- Persist execution status and component inspection data: actual typed inputs, rendered prompts, model/settings, outputs, timing, per-call usage/errors, source event references, component-owned memory observations/changes.
- Make pending/running/completed-with-no-action/failed/budget-stopped outcomes distinguishable. Reuse coherent existing trace/event infrastructure rather than adding overlapping records without clear responsibility.
- Keep observability out of runtime model input. Logs must identify concrete failures and correlated execution/component/call identities.
- Accurate call accounting must include tool-loop LLM calls and paid embeddings where used; unknown usage or monetary cost must not appear as zero.

### Isolated experiments and cost boundaries

- Replace reliance on scattered dry-run booleans with capability/dependency separation: experiments cannot write production conversation, memory, or external tools/messages.
- For stateful inspection use explicit captured/snapshot data and an isolated mutable representation where behavior requires writes. Capture/fix clock and relevant memory inputs for repeatable comparisons; do not imply deterministic LLM output.
- External actions in experiments are recorded; explicit fixture results serve dependent computation. Missing required fixture results fail clearly, with no fallback to real tools.
- Saved execution inspection must not invoke a provider. Explicit live LLM experiments must expose and enforce a user-specified finite budget before calls; show consumption and remaining allowance. Include embedding paths in the chosen accounting boundary. Do not invent measured monetary prices or claim exact dollar costs from token counts.
- Budget-unit clarification for integration: a user-facing paid-request limit must bound actual chargeable provider requests, including tool-loop follow-ups and paid embedding requests. A higher-level adapter invocation may contain several provider requests; its invocation count alone must not be presented as the paid-request cap. Keep any internal adapter-invocation accounting explicitly separate and enforce the declared provider-request allowance before each charged request, including concurrent requests. This follows the user's requirement to understand and bound the cost of an experiment.
- Do not add arbitrary numeric tuning defaults. Use explicit execution limits/configuration, explain bounds as contracts, and update all delivery paths for changed required config/env.

### Web UI

- Extend existing admin Events/Thought Process surfaces to browse persisted executions from their source events, inspect component inputs/outputs/prompts/usage/state changes, and launch an experiment from a selected component input.
- Remove the current prerequisite of a full run for component execution. Saved and synthetic inputs must be directly loadable.
- Expose mode, model, paid-call scope/budget, execution state, and side-effect behavior before starting experiments. Compare original and rerun output/usage without silently rerunning upstream components.
- Use the same component contract as runtime and CLI. Keep each component's view faithful to its responsibility; cross-component execution overview is separately owned by orchestration.

### Persistence and memory correctness

- Canonical event persistence failure must fail the operation before publication or recall-projection update. Async emission must not silently report success or continue dependent behavior on failure.
- Canonical conversation event history and its Memgraph search projection remain distinct. Make projection failures/lag visible and repairable without rewriting canonical history.
- Component-owned concept activation or memory state changes must be attributable to their execution. Avoid duplicate data ownership.
- Document explicit consistency guarantees; generic broadcast event-stream ordering remains best-effort, while durable execution management has its own stronger claim/checkpoint contract.

## Observed Starting Points (Read-only Inspection)

- `core/src/application/thought_process_service.rs`: `run_basic_thought_process_with_mode` constructs `AppCognition::new(state.clone(), false)` even for dry-run; this reaches arousal updates through `activate_concepts`/`recall_query`. Component cognition endpoint separately passes the mode correctly.
- `core/src/application/event_service.rs`: both callback and awaited record paths log append errors but continue broadcast and recall projection update.
- `core/static/debug_ui.html`: `componentPayload` rejects missing `state.lastRun` before examining synthetic input. Individual contributor selections currently map to batch deliberation execution.
- Existing typed contexts, `LlmAdapter`, `ThoughtProcessService`, component debug observations with run IDs, usage recorder, component endpoints, static DAG/usage display, and dry-run materialization are reusable foundations.
- `core/src/main.rs`/`cli.rs`: currently serve and maintenance commands; no isolated Decision command.
- `docs/core/spec/module-model.md` forbids direct inter-module calls while `thought-process-model.md` permits typed internal calls; reconcile current intended boundaries in same-day docs. Existing thought-process spec is marked proposal despite implemented portions.
- `core/.gitignore` ignores target, backup, data, integration results; root ignores `.env`, local, logs. `.agent/` is not ignored.

## Constraints

- Read repository `AGENTS.md`, `core/AGENTS.md`, and `docs/README.md` before affected edits. English docs/comments unless existing Japanese guidance applies.
- Commit every coherent implementation/documentation increment; never amend/rebase/rewrite existing commits. Preserve any concurrent user changes. Coordinate shared files and Git staging/commits across workers.
- Operations on ignored files require user permission. Avoid this by using fresh task-specific `/tmp` build/test output and fixtures. Do not read `.env`, production data, ignored caches/results, or secrets. Do not use force-add or alter ignore rules to bypass this.
- Do not install into system Python. Do not stop existing processes or interfere with occupied ports. Do not restore any existing database or launch repository integration tasks that restore snapshots.
- Production rollout is CI/CD only. Local implementation completion does not authorize a push/deploy. Verify relevant workflow/build/config propagation and docs as part of delivery.
- Use `apply_patch` for edits. No destructive Git commands. No built-in subagents.
- Delegation: follow `/home/kino/.codex/skills/agent-coordination/SKILL.md` with the user-directed hierarchy override below: main Astra leads directly, independent Terra/Luna workers receive bounded assignments. Use Herdr, explicit models, same repository/cwd, and sibling panes. No inherited/resumed conversations or further worker delegation. Read task-state and Herdr skill before controlling panes.
- Main Astra handles scope, technical decisions, integration, tests, commits and user dialogue. Workers own only their assigned files. Do not ask routine progress approval. Report scope blockers explicitly.

## Completion Criteria

- All scope areas above have a working, coherent implementation and documented contracts, not just a UI facade or the initial Decision slice.
- Regression tests cover failed canonical persistence, experiment isolation, durable processing/restart semantics, explicit no-action completion, budget enforcement, and saved-input component execution with test doubles. Test behavior and failure boundaries rather than mechanically mirroring implementation.
- Offline standalone Decision path is exercised without server/graph startup; full Rust tests and relevant static UI/API checks pass, or external/environment blockers are explicitly evidenced and in-scope alternatives exhausted.
- UI input import/selection, rerun, comparison, and state/usage presentation are verified proportionately; record exactly what was exercised and what remains unverified without a live provider.
- API contracts, design docs, operator/developer usage docs, and CI/build/config paths reflect the delivered feature. Reconcile contradictory architectural docs through a dated ADR, preserving append-only existing ADRs.
- Durable status has commits, tests, artifacts/commands, completed behavior, limitations, and any outstanding blockers. Working tree contains no unexplained changes.

## Implementation Order

Fix persistence and isolation correctness first; deliver a complete Decision save/run/compare slice; extend the shared execution model across components, event management, cost accounting, memory observability, and UI; complete integration and regression verification. Main Astra determines bounded work items and concurrency and keeps file ownership disjoint.

## Open Requirement Questions

None blocking implementation. Monetary pricing is deliberately not presumed: report observed tokens/calls and explicit budget units truthfully. Live paid/provider verification and production rollout are outside this authorization.

## Continuation

### User-directed team replacement (2026-09-12)

The user explicitly directed: "OrchestratorやSol agentを破棄。君が主導し、明確な切り分けられたタスクはterra/luna agentへ適切に委託せよ".
This supersedes the earlier Sol orchestration hierarchy and continuation instruction. The main
Astra session owns task decomposition, technical decisions, integration, verification, commits,
and user dialogue directly. Delegate only bounded independent work to explicit
`gpt-5.6-terra` or `gpt-5.6-luna` independent Herdr sessions; do not create another orchestrator.
The existing Terra component worker may continue after its reporting destination is transferred.

Retire only the task's two identified Sol agents, `tsuki-event-orch` (`w4:p6`) and
`tsuki-event-store` (`w4:p5`), preserving all committed and uncommitted work. First request a
cooperative handoff and no further code edits, Git operations, or delegation. Inspect pending
commands and require ownership release before replacement. The user's explicit retirement
instruction authorizes ending those agent sessions, not unrelated processes, panes, or services.
Do not delete transcripts or repository artifacts. No additional feature scope is authorized by
the team change. Avoid routine progress supervision and repeated verification; use concrete
handoffs and perform useful local integration work while workers own independent files.

The historical continuation notes below describe the superseded arrangement.

The user explicitly said "continue" after the initial persistence/component implementation. The full assignment and authorization remain in force. Director inspection found the Sol orchestrator idle with a prior Codex usage-limit error; retry the same role/model and reconcile existing worker sessions and pending test results from durable records. Do not silently substitute a different orchestrator model or assume unfinished work is complete.

The orchestrator resumed successfully on the same Sol model. Its read-only Herdr discovery then encountered automatic-review timeouts. Director-side approved read-only discovery succeeded: persistence worker `tsuki-event-store` (`w4:p5`, Sol) and accounting worker `tsuki-component-lab` (`w4:p7`, Terra) were both idle after the same prior usage-limit interruption. The director is relaying the user's continuation to those existing workers on their unchanged assignments and reporting the recovered lifecycle information to the orchestrator; ownership and work scope do not change.
