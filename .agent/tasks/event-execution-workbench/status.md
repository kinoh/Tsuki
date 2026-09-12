# Event Execution Workbench Status

## Complete — queue-free authorized revision

Implementation committed as 83115b1; earlier API/Web contract increment is b8ad02d. Final combined
verification is recorded immediately below (Rust main 165, auxiliary 19; Web 12; API eight
fixtures; all four CLI inspect/run pairs). No implementation or verification operation remains
pending. All Terra/Luna work is released; main led implementation and integration directly under
the user's override of the coordination skill's Sol hierarchy. No Sol or built-in subagents were
used in this revision. Worktree was clean after the implementation commit, before this closeout.
This completion supersedes historical active/blocked/recovery instructions in this record.

## Final integration verification — 2026-09-12

All revision worker ownership has been released to main. Main has finished the queue-free
runtime/store/HTTP/CLI assembly and migrated both inline test suites; thought tests now live in
thought_process_service_tests.rs. The final implementation is verified, with only serialization
of the following commit and completion record pending. Historical blocked worker checks below
are superseded by these combined-tree results.

Verified from /home/kino/src/tsuki, using CARGO_HOME=/tmp/tsuki-event-workbench-cargo-home and
CARGO_TARGET_DIR=/tmp/tsuki-event-workbench-target:

- `cargo test --offline --manifest-path core/Cargo.toml --no-fail-fast --message-format=short --quiet`:
  main 165/165, link_submodule_concepts 17/17, merge_toml 2/2, verify_sse_embedding 0 tests; all passed.
  This includes strict missing-actions rejection, shipped prompt/action-shape alignment, actual
  persisted cognition/action DTO+fixture-output comparison, all thought emission failure gates,
  failed paid-call evidence, full failed cognition memory evidence, queue-free delivery/store
  behavior, embedding accounting, and conversation-recall error propagation.
- `cargo build --offline --manifest-path core/Cargo.toml --bin tsuki-core-rust --message-format=short`:
  passed. Dead-code warnings remain; no compiler errors.
- Actual built binary `component inspect-{decision,contributor,cognition,action-execution}` with
  the matching checked-in input fixtures: all four returned valid standalone JSON.
- Actual built binary `component run-{decision,contributor}` with matching input/response fixtures,
  `--adapter fixture --fixture PATH --adapter-invocation-limit 1`, plus `run-cognition` and
  `run-action-execution` with their input fixtures: all four completed, stdout parsed as exactly
  JSON, no paid provider budget/calls. Cognition/action outputs matched the shared output fixtures.
  Action diagnostic lines remained on stderr.
- `node core/tests/web-workbench/debug_ui.test.mjs`: 12 passed, 0 failed.
- `/tmp/tsuki-contract-validation-fkxlsM/venv/bin/python api-specs/tests/validate_contracts.py`:
  contract_ok paths=20 schemas=86 operations=22 fixtures=8 refs=resolved. Existing RefResolver
  deprecation warning only.
- Scoped rustfmt checks of every changed/new Rust file and `git diff --check`: passed.
- Delivery search: removed queue config has no production override/env/workflow dependency;
  default image merge still carries core/config.toml. Existing CI runs cargo test and the Web/API
  validators. No new secret or environment variable was introduced. Shipped decision instructions
  now request full operation/motive/target/aim payloads, not the removed source-only shape.

The runtime consumes the existing best-effort event broadcast sequentially; delivery lag is logged,
not replayed from observation rows. Projection repair is separate and retained. No live provider,
browser/server, production service, push/deploy, ignored file, or existing process stop was used.
No main command remains running. Intent: commit all reconciled released implementation paths,
then record the resulting hash and close the task. No staging of unrelated files.

## Backend integration progress — 2026-09-12T21:35+09:00

Released API/Web/docs increment committed as b8ad02d. Main subsequently corrected the stale
deliberation_contributors field in CognitionSnapshot schema/fixtures and added actual persisted
DTO/fixture-output regression tests. Main now owns component_experiment_service.rs (explicit p7
release at21:31); its old queue tests are migrated to embedded fixtures and observation identities.
Latest test compile has no main-owned file errors but remains incomplete while p7 migrates thought
tests and caller/error types. No cargo command remains running in main after that compile.
Main also owns llm.rs diagnostic stdout->stderr routing for machine-readable standalone JSON.
Other active ownership remains: p7 thought/emitter/paid error tests, p5 standalone runtime tests,
p8 fallible recall service/tests. No other work is dispatched; finish these bounded slices.

## Integration checkpoint — 2026-09-12T21:14+09:00

Main verified the corrected Web wrapper (Node behavior 12/12), API validator (20 paths, 86
schemas, 22 operations, 8 fixtures, refs resolved), and scoped diff checks. Intent: commit the
released API/docs/fixtures/Web contract increment and task coordination records, excluding all
active Rust/component/runtime-test/recall worker paths. This is not full Rust integration completion.
Web Terra p8 is now assigned only [fallible conversation recall](work/revision-recall-errors.md);
component Terra p7 owns the fallible thought emitter/caller migration; main owns runtime emitter.

HEAD 5a14349 preserves prior released work and authorizes the queue-free correction. Main has
removed runtime claims/leases/recovery/config/operator routes, replaced the drainer with an
in-process event consumer, and wired all four typed experiment HTTP routes plus CLI fixture
embedding and cognition/action commands. Observation-store and collector assembly are uncommitted.
Current combined production `cargo check --offline --manifest-path core/Cargo.toml --bin
tsuki-core-rust` passes using the established /tmp Cargo roots (dead-code warnings only).
No live provider, server, deployment, ignored file, existing process stop or push occurred.

- tsuki-components-v2 / Terra / w4:p7 owns component/CLI/memory files and is migrating obsolete
  inline tests; not released. Main collector errors reported earlier are now corrected.
- tsuki-contracts-v2 / Luna / w4:p5 released API/docs/eight fixtures and validator. Worker evidence:
  contract_ok paths=20 schemas=86 operations=22 fixtures=8 refs=resolved. Reassigned to bounded
  [runtime regression tests](work/revision-runtime-tests.md), separate test file only.
- tsuki-web-v2 / Terra / w4:p8 released initial static changes (12 Node cases passed); integration
  found response-wrapper mismatch and returned only that correction/test update to the worker.
  monitor_ui.html remains unchanged. Do not commit the initial Web handoff as fully integrated.

Main next: settle actual full cognition snapshot/memory facts without rewriting the typed envelope,
verify storage/lifecycle/HTTP/CLI tests, integrate worker test migrations, and commit coherent changes.
Historical results below are not evidence for this revised tree.

## Current authorized revision — 2026-09-12T20:20+09:00

The user authorized implementation of the queue-free architecture correction. The top revision
section in brief.md is authoritative over historical queue/lease requirements below. Main Astra
owns runtime/store/HTTP integration and commits. Git at start: HEAD 6824035; only the released
runtime-driver-lifecycle record and execution_lifecycle_service.rs/execution_service.rs are dirty.
The former Terra/Luna processes are no longer running (Herdr list; p5/p7 foreground Bash).
Main will checkpoint the released prior work then replace its design, never rewrite commits.

Assignments (new independent sessions, no inherited conversations):
- [revision-components](work/revision-components.md): Terra, thought-process contracts, stateful
  experiments, component memory observations, component experiment service and CLI.
- [revision-web](work/revision-web.md): Terra, Web UI and Node behavior tests.
- [revision-contracts](work/revision-contracts.md): Luna, API schemas/docs/fixtures/validation.
- Main: db.rs/execution_store.rs, runtime/ingress/lifecycle/config/AppState, HTTP DTO/handlers,
  main.rs/mod wiring, integration. No tests currently running. Session startup pending.


Updated: 2026-09-12T19:24:00+09:00
State: main Astra leads directly after Sol retirement. Component work continues under Terra; disjoint Web UI and contract/example work is reassigned to Terra and Luna. Main owns backend integration and serialized verification/commits. Prior uncommitted work is preserved.
Owner: main user-facing Astra session in Herdr `w4:p2`.
Brief: [brief.md](brief.md).
Repository: `/home/kino/src/tsuki`, branch `main`, initial HEAD `dbae0ea`.
Initial uncommitted changes: none.

## Sol Retirement Handoff (2026-09-12)

This section supersedes the historical ownership statements below. Current `HEAD` is `21e7b75`.
No path is staged. No implementation, formatting, test, staging, or commit command is running from
`tsuki-event-orch`; its final read-only status/record/Herdr inspections completed successfully.
Do not stop or interrupt any existing process or agent while reconciling this handoff.

Ownership released directly to main Astra `w4:p2`:

- Director-owned requirement change: `.agent/tasks/event-execution-workbench/brief.md`.
- Overall handoff record: `.agent/tasks/event-execution-workbench/status.md`.
- Main Astra concurrently created two untracked replacement assignments, not owned by either Sol
  agent: `.agent/tasks/event-execution-workbench/work/contracts-and-examples-completion.md` assigns
  the API/docs/fixture paths below to a pending Luna session, and
  `.agent/tasks/event-execution-workbench/work/web-workbench-completion.md` assigns the static UI
  paths below to a pending Terra session. Their records said pane/start confirmation was pending
  when read. This Sol handoff releases the predecessor files for those assignments without
  starting or directing either worker.
- Completed Sol API work, uncommitted: `api-specs/openapi.yaml` and
  `.agent/tasks/event-execution-workbench/work/api-contracts.md`. Its final offline evidence is
  `yaml_ok 3.0.3 22 73`, `yaml_unique_keys_ok paths=22 schemas=73`,
  `contract_ok paths=22 schemas=73 refs=resolved operation_ids=24`, passing JSON-schema examples,
  and `execution_call_usage_contract_ok refs=resolved elapsed_nullable_nonnegative_int64
  error_nullable_nonempty paths=22 schemas=73`; scoped diff/whitespace checks passed. The Sol worker
  `tsuki-event-store` (`w4:p5`) was still writing its cooperative retirement handoff when last read;
  no new source edit, test, staging, or commit was visible after those completed results.
- Former orchestrator integration changes, all uncommitted:
  `core/config.toml`, `core/src/app_state.rs`,
  `core/src/application/component_experiment_service.rs`, `core/src/application/mod.rs`,
  `core/src/config.rs`, `core/src/db.rs`, `core/src/debug_api.rs`,
  `core/src/execution_store.rs`, `core/src/server_app.rs`, `core/static/debug_ui.html`,
  `core/static/monitor_ui.html`, `docs/core/spec/execution-workbench.md`, new
  `core/src/application/execution_lifecycle_service.rs`, and new
  `core/tests/fixtures/component-experiments/{decision-input.json,decision-response.json}`.
  These cover the in-progress lease-safe runtime drainer, persisted Decision/contributor and
  projection-repair HTTP/UI assembly, provider-call timing/error persistence and migration,
  Decision fixtures/docs, and UI save/import/run/compare work. None is represented as integrated or
  fully verified.

The existing bounded Terra worker `tsuki-component-lab` (`w4:p7`) retains only these uncommitted
paths and now reports directly to main Astra `w4:p2`:
`.agent/tasks/event-execution-workbench/work/isolated-components-and-embedding.md`,
`core/src/application/thought_process_service.rs`,
`core/src/application/concept_retrieval_service.rs`, `core/src/activation_concept_graph.rs`,
`core/src/multimodal_embedding.rs`, and `core/src/application/execution_service.rs`. Its latest
recorded offline results are isolated cognition/action 5/5, scoped Gemini 6/6, and scoped
concept-retrieval 7/7. Herdr still reported that agent as working and displayed one background
terminal; the last visible focused Cargo commands had completed successfully and the agent was
inspecting `execution_service.rs`. The background process identity and completion state were not
verified and must not be interrupted or assumed complete.

Known defects and next integration actions for main Astra:

- The Terra work is not a final handoff yet. Confirm cognition uses the same extracted runtime
  snapshot-to-`DecisionContext` composer and action experiments use
  `ActionExecutionService`'s real ordering/input/prior-result dispatch with fixtures only at the
  external-effect boundary; do not accept whole-result replay as component execution.
- Reconcile every `CallUsageRecord` constructor with nullable `elapsed_ms` and `error`, then run the
  existing-table migration test. Verify an embedding refusal/success/failure is durably scoped to
  the execution/component before treating accounting as complete; post-transport persistence
  failure must remain non-retryable/`completion_unknown`.
- Finish cognition/action persisted service, CLI, HTTP, UI, OpenAPI, and documentation integration.
  The current OpenAPI deliberately exposes only Decision/contributor experiments and leaves legacy
  cognition/action dispatch until the corrected shared boundary lands.
- Reinspect `core/static/debug_ui.html` import/export edits and rerun its JavaScript syntax check;
  that post-edit check was pending. Run the checked-in exact no-server/no-provider Decision inspect
  and fixture-run commands from `docs/core/spec/execution-workbench.md`; they have not yet been
  exercised against this combined tree.
- Reconcile the lifecycle/server/config and projection-repair assembly, address the currently
  observed concurrent `server_app.rs` unused `ThoughtProcessInspection` import warning, and verify
  every fallible canonical persistence/emission result is handled without discarded failures.
- After worker ownership is released, run scoped Rustfmt/diff checks, focused lifecycle/store/
  component/server tests, OpenAPI validation, static UI checks, and the full Cargo offline suite
  with `CARGO_HOME=/tmp/tsuki-event-workbench-cargo-home` and
  `CARGO_TARGET_DIR=/tmp/tsuki-event-workbench-target`. No combined-tree Cargo test or check has run
  after the latest concurrent changes. Serialize only coherent increments with normal commits; do
  not amend existing commits.

## Sessions

- Main lead: user-facing Astra, Herdr `w4:p2`; no intermediate orchestrator.
- Retired Sol worker: `tsuki-event-store`, handoff complete; exited to its shell, confirmed by foreground process inspection. Pane `w4:p5` now hosts independent `tsuki-contract-examples`, explicitly started with `gpt-5.6-luna`.
- Retired Sol orchestrator: `tsuki-event-orch`, handoff and ownership release complete; exited to shell confirmed by foreground process inspection. Pane `w4:p6` now hosts independent `tsuki-web-workbench`, explicitly started with `gpt-5.6-terra`.
- Component worker: `tsuki-component-lab`, `gpt-5.6-terra`, `w4:p7`; only [isolated-components-and-embedding](work/isolated-components-and-embedding.md), reports directly to main.
- Contract/example worker: `tsuki-contract-examples`, `gpt-5.6-luna`, `w4:p5`; only [contracts-and-examples-completion](work/contracts-and-examples-completion.md), startup and assignment delivered.
- Web worker: `tsuki-web-workbench`, `gpt-5.6-terra`, `w4:p6`; only [web-workbench-completion](work/web-workbench-completion.md), started and working.

### Direct ownership and immediate work

- Main: `server_app.rs`, `debug_api.rs`, `main.rs`, `cli.rs`, runtime lifecycle/config/AppState/module wiring, `db.rs`, `execution_store.rs`, `component_experiment_service.rs`, overall state and commits. Review and close legacy side-effecting admin experiment routes, then integrate and verify the existing runtime lifecycle/persisted experiment slice.
- Terra component worker: original six-path handoff released to main; the bounded [embedding-scope-contract](work/embedding-scope-contract.md) correction reacquires only graph/retrieval and the affected activation test file. No HTTP/CLI/UI/schema changes.
- Terra Web worker: two static HTML files and new Web behavioral tests only.
- Luna contract worker: OpenAPI, workbench spec, component example fixtures and new contract validation tests only.
- Existing uncommitted changes at `21e7b75` were reconciled against the two retirement handoffs. The index is empty; no predecessor test/format/commit command remains running. Component-worker commands remain worker-owned.
- Main will commit task-state reorganization first, then coherent implementation increments; no broad staging or history rewrite. Do not report the historical 172-test checkpoint as verification of current concurrent edits.
- Reorganization committed as `f2b6e4c`. Main integration checkpoint with released component changes: `cargo test --offline --bin tsuki-core-rust --no-fail-fast` passed 169/169 using established `/tmp` Cargo roots. Subsequently main removed all three legacy full/component/dry-run-commit routes and their implementation/DTOs, made event-history preview structurally read-only, and added two passing DTO regression tests (`cargo test --offline --bin tsuki-core-rust debug_api::tests`). UI and API owners were notified of exact contracts. No main test command remains pending.
- Main backend handoff for serialization: required claim-lease config/AppState wiring, startup recovery and durable drainer, persisted Decision/contributor HTTP endpoints, projection inspect/retry endpoints, unknown-disposition wake, and complete removal of legacy side-effecting experiment paths. Post-removal `cargo test --offline --bin tsuki-core-rust server_app::tests` passed 12/12; both changed server/DTO files pass scoped rustfmt and diff checks. The removed legacy commit tests were replaced by read-only-preview boundary tests, not counted as additional total coverage.
- Delivery inspection: `docker/core/Dockerfile` merges `core/config.toml` and `core/config.prod.toml` into `/tmp/config.toml` and copies that into the runtime image, so the required non-secret execution configuration follows the existing image build path; no new environment variable/secret is introduced. Luna owns the remaining doc/API reconciliation and repeatable contract/CLI evidence.
- Backend integration serialized as `adf882d`. Graph-scope correction is accepted: one required explicit-scope trait method, no default compatibility wrapper; worker checks retrieval 7/7 and activation 7/7 passed. All related component/embedding files are released to main.
- Main removed the predecessor's additive migration for the execution usage table introduced by this same unreleased task: no compatibility exception was authorized. Current-schema tests instead verify nullable timing/error roundtrip and rejection of negative elapsed time/blank errors. Combined `env CARGO_HOME=/tmp/tsuki-event-workbench-cargo-home CARGO_TARGET_DIR=/tmp/tsuki-event-workbench-target cargo test --offline --manifest-path core/Cargo.toml --no-fail-fast` passed, including all binaries/examples compiled and 168/168 main tests. A subsequent small lock-poison handling correction explicitly preserves completion uncertainty; focused execution-service verification precedes serialization.
- Next Terra assignment is [runtime-driver-lifecycle](work/runtime-driver-lifecycle.md), limited to the lifecycle service and minimal execution-service integration. Dispatch only after main commits the released component/accounting paths. Main retains standalone component API/CLI assembly; Web/API workers retain their disjoint files.
- Component/scoped embedding integration committed as `96129cf`; post-correction execution-service tests passed 12/12. Runtime-driver-lifecycle was dispatched to the existing Terra worker after that commit; main no longer edits those two files while the assignment is active.
- Web and API/docs workers released their files. Main accepted and extended Web checks to real shared CLI input fixtures, a named contributor, and correct unknown live-provider accounting; 7/7 Node tests pass. Contract validator passes with 19 paths, 66 schemas, 21 operations and four fixtures, both in the existing local environment and a fresh `/tmp` venv with the new pinned requirements. Workflow delivery now runs these checks in a separate job and triggers on API changes; no live provider/server or GitHub job was run locally.

## Work Items

- [execution-persistence](work/execution-persistence.md): complete in `fbebd54`; durable records, claim/recovery transitions, causality references, usage persistence, and focused DB tests.
- [component-workbench](work/component-workbench.md): complete in `06becd7`; reusable typed Decision/contributor execution, standalone CLI, strict fixtures, internal adapter-invocation budgets, and focused offline tests.
- [llm-call-accounting](work/llm-call-accounting.md): complete in `80e50dd`; every tool-loop provider call, unknown-aware aggregation, per-call errors/usage, and component-envelope mapping.
- [runtime-execution](work/runtime-execution.md): complete in `41ccce9`; atomic ingress enqueue, durable claim processing, restart recovery, execution/component/event-reference persistence, and experiment isolation.
- [provider-request-budget](work/provider-request-budget.md): complete in `45c0590`; concurrency-safe finite allowance is enforced before every actual LLM or paid embedding provider request and is wired into both main and standalone crate roots.
- [component-experiments](work/component-experiments.md): complete in `fd1b47c`; 7/7 service, 1/1 saved Decision, 1/1 individual contributor, and 4/4 CLI tests pass offline. Authenticated persisted HTTP assembly uses the configured explicit claim lease.
- [projection-repair](work/projection-repair.md): complete in `21e7b75`; atomic pending state, exact saved-event replay, kind-filtered recovery/deadline reads, 8/8 projection tests, 4/4 event-service tests, 19/19 execution-store tests, and 172/172 offline binary tests.
- [api-contracts](work/api-contracts.md): completed Sol handoff, uncommitted API draft transferred to Luna's bounded continuation.
- [isolated-components-and-embedding](work/isolated-components-and-embedding.md): active in `w4:p7`; cognition must reuse runtime context composition, action must reuse runtime dispatch/sequencing with fixtures only at effect boundaries, and Gemini observations must be explicitly execution/component scoped.
- [web-workbench-completion](work/web-workbench-completion.md): Terra-owned static UI and offline behavior verification.
- [contracts-and-examples-completion](work/contracts-and-examples-completion.md): Luna-owned API/docs/fixture completion.
- Main-owned integration: backend transport/lifecycle/CLI assembly, cross-component review, final verification and serialized commits.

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
- `fd1b47c feat: persist isolated component experiments` serializes the shared saved-input service, strict fixture/live configuration, nested provider observations, exact-ID persistence, truthful CLI flags, and Decision/contributor DTOs.
- `21e7b75 fix: make conversation projection repairable` serializes atomic projection lag state, exact replay, kind-isolated lifecycle reads/recovery, long-running paid-effect non-duplication evidence, and the example-root fix needed for the unqualified offline suite.
- The admin full thought-process experiment now fails with HTTP 410 before any provider call because it had no finite paid-provider-request budget. Decision and individual contributor runs use persisted isolated endpoints; cognition/action are disabled in the UI until their corrected shared-runtime-logic experiment paths are integrated.
- Checked-in Decision input/response fixtures and exact offline inspect/run documentation are in progress; JSON and static debug UI script syntax checks pass, and the final command execution remains pending a coherent component-worker compile checkpoint.
- `rustfmt --edition 2021 --check core/src/application/event_service.rs` and formatting of the other changed Rust files succeeded; `git diff --check` succeeded before both implementation commits.
- Initial focused Rust test preparation found the pinned `rmcp` Git dependency absent from the local Cargo cache. The director clarified that pinned dependency downloads are authorized while offline verification still forbids live provider/production-service calls. `env CARGO_HOME=/tmp/tsuki-event-workbench-cargo-home CARGO_TARGET_DIR=/tmp/tsuki-event-workbench-target cargo fetch --locked` then completed successfully with escalation. Focused/full compilation waits for the two active workers to reach coherent checkpoints so their shared-worktree partial edits are not mistaken for integration failures.

## Pending Operations

- Main serializes the tested backend integration increment without worker-owned Rust/UI/API edits.
- Await the three bounded worker handoffs: explicit graph scope contract; Web UI behavior checks; API/docs/CLI fixtures. Do not repeat routine progress polling or tests while files are still owned.
- Main reviews/commits the prior component/embedding changes together with the nullable timing/error persistence mapping after the graph-scope correction. Reassess the predecessor's additive migration for a table introduced by this same change against the breaking-by-default policy; it is not an approved compatibility exception.
- Snapshot cognition/action functions are implemented but their saved experiment service/CLI/HTTP/UI assembly remains unfinished. Their actual capability boundary is snapshot composition/action dispatch, not a claim that the entire live cognition pipeline was exercised.
- Runtime lifecycle currently drains one execution at a time; lease-expiry handling while that local execution remains in flight needs explicit behavioral verification. The store-level no-duplicate test alone is not evidence of live-driver responsiveness. Do not treat lease duration as a provider cancellation timeout.
- Final combined-tree Rust, API and UI verification, contract/doc/delivery reconciliation and clean explained Git state remain required. No production deployment or live paid provider check is authorized. No parent completion is declared.
