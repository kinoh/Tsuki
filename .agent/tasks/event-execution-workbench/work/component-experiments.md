# Persisted Component Experiments Work Item

Updated: 2026-09-12T18:15:00+09:00
State: planned; ownership transfers from `tsuki-event-orch` to `tsuki-component-lab` when prompted.
Owner: `tsuki-event-orch` until transfer.
Role/model: related continuation for the existing independent `gpt-5.6-terra` worker in Herdr `w4:p7`; its component-envelope and provider-budget context is directly relevant.
Reporting destination: orchestrator `tsuki-event-orch` in Herdr `w4:p6`.
Repository: `/home/kino/src/tsuki`, branch `main`, shared working tree.
Parent brief: [../brief.md](../brief.md).

## Assignment

Implement a reusable, persisted experiment boundary for saved or hand-authored Decision input and one named deliberation contributor. These are independently runnable components: neither path may execute cognition, another contributor, or any upstream component.

- Accept the existing explicit `saved`, `edited`, and `synthetic` input origins without silently relabeling them. Inspection/import must render and validate input without invoking a provider.
- Replace misleading user-facing `paid_call_budget`/`llm_adapter_call` experiment naming with two truthful concepts: internal adapter-invocation accounting and an explicit finite `paid_provider_request` budget. The latter must use the shared `ProviderRequestBudget` committed in `45c0590` and gate the Response API transport. Fixture execution consumes no provider-request units and never falls back to a provider.
- Provide shared service functions usable by CLI and HTTP assembly. A live experiment configuration must explicitly contain model, instructions, nullable temperature/max-output settings, and a finite provider-request limit. No defaults or production usage recorder, tools, messages, memory writes, canonical runtime events, graph startup, or unrestricted `AppState` dependency.
- Persist HTTP-capable experiment runs through `ExecutionStore` as `ExecutionMode::Experiment`: execution input/config/status, one component call with rendered prompt/model/settings/output/error, every nested provider call and nullable usage, and explicit terminal completed/failed/budget-stopped status. Preserve no-action Decision output as successful. Do not invent canonical produced events for component inspection output.
- Add offline tests with fixtures/test doubles for saved-input Decision, individual named contributor, provider-budget stop before transport, strict missing fixture failure, origin preservation, inspection without provider, and persisted execution/component/call usage. Unknown usage remains null.
- Update CLI parsing/types to expose `--provider-request-budget N` for Response API runs and keep any adapter-invocation limit separately and explicitly named. The standalone fixture path must remain runnable without server, Memgraph, database, or provider startup. Include individual contributor inspect/run support using the same typed contract.

## File Ownership and Integration Boundary

Worker-owned:

- New focused application/service modules needed for component experiments under `core/src/application/`.
- `core/src/cli.rs`.
- `core/src/debug_api.rs` for typed request/response DTOs only.
- `core/src/provider_request_budget.rs` only if serde visibility is needed by the shared serialized contract.
- `core/src/application/thought_process_service.rs` only after the runtime-execution worker has handed it off and the orchestrator explicitly announces that ownership is clear.
- This work record.

Orchestrator-owned/shared; report exact integration needs instead of editing:

- `core/src/application/mod.rs`, `core/src/main.rs`, `core/src/server_app.rs`, `core/src/app_state.rs`.
- Static Web UI, API specs, docs, and overall status.
- Runtime execution and event-service paths owned by `tsuki-event-store` until its handoff.

The runtime worker is currently editing `thought_process_service.rs`; begin with read-only reconciliation and non-overlapping new/owned paths. Do not edit that shared file until the orchestrator sends a clear checkpoint.

## Constraints and Evidence

- Re-read the current brief, committed component workbench/call accounting/provider budget, worker/task-state instructions, and this record before editing.
- Use `apply_patch`; preserve all concurrent runtime and orchestrator UI changes. Do not stage or commit.
- Use task-specific `/tmp` Cargo roots only. Never run a live LLM/embedding provider, server, graph, production service/data, or ignored-path operation.
- Record decisions before consequential edits and record exact commands/results immediately after. Report compile/test blockers as shared-tree facts rather than editing unowned files.
- Finish with exact changed paths, contract and persistence guarantees, offline evidence, and shared-root/server/CLI integration needs.

