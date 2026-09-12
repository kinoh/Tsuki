# LLM Call Accounting Work Item

Updated: 2026-09-12T15:57:22+09:00
State: ready for related worker continuation.
Owner: transfers from `tsuki-event-orch` to `tsuki-component-lab` when prompted.
Role/model: independent worker, `gpt-5.6-terra`; this is a bounded continuation of the component worker's call-observation contract.
Reporting destination: orchestrator `tsuki-event-orch` in Herdr `w4:p6`.
Repository: `/home/kino/src/tsuki`, branch `main`, shared working tree.
Skill: `/home/kino/.codex/skills/agent-coordination/SKILL.md` using the worker role.
Parent brief: [../brief.md](../brief.md).

## Assignment

Make Response API accounting complete across tool loops and preserve per-provider-call inspection data for later execution persistence.

- Count and record every provider LLM call made by `ResponseApiAdapter::respond`, including the initial call and each tool-loop follow-up, rather than only the final response.
- Expose a typed per-call trace with ordinal, provider response ID when available, elapsed time, usage with nullable fields, and explicit error. Overall adapter errors must retain completed/failed call observations rather than discarding them.
- Keep existing aggregate response usage coherent: sum only known quantities and represent an unknown/partially unknown quantity explicitly rather than manufacturing zero.
- Call the injected usage recorder once for every successful provider response that reports usage, with the actual response ID. A recorder failure must be logged with the response identity and must not erase the call observation.
- Update the component workbench's adapter-result mapping so it can expose provider-call observations when available while preserving strict fixture behavior and one adapter-call budget semantics.
- Add offline pure/test-double regression coverage for multiple LLM rounds, unknown/partial usage, per-round recorder calls, and a failed follow-up retaining earlier call evidence. Do not make network/provider calls.

## File Ownership and Integration Boundary

Worker-owned:

- `core/src/llm.rs`.
- Minimal directly required edits and tests in `core/src/application/thought_process_service.rs` for the call-observation mapping.
- This work record.

Orchestrator/shared; do not edit:

- `core/src/db.rs`, `core/src/execution_store.rs`, `core/src/main.rs`, `core/src/cli.rs`.
- `core/src/app_state.rs`, `core/src/server_app.rs`, other application services, UI/API specs, docs, and overall status.

## Constraints

- Re-read the parent brief and this record; prior component context may be reused because this work directly continues its call contract.
- Use `apply_patch`; preserve concurrent persistence changes and inspect overlap before every edit.
- Do not run live providers or production services. Dependency downloads are authorized only as test preparation.
- Do not stage or commit; the orchestrator serializes Git operations.
- Until the persistence worker reaches a coherent checkpoint, run only child-module-disabled Rustfmt/diff checks on owned files. The orchestrator will explicitly announce when focused Cargo tests are safe.

## Completion Evidence

Update this record with exact changes, tests/checks, uncommitted paths, and integration requirements, then report to `tsuki-event-orch`.
