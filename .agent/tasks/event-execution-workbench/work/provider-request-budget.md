# Provider Request Budget Work Item

Updated: 2026-09-12T17:35:00+09:00
State: planned; ownership transfers from `tsuki-event-orch` to `tsuki-component-lab` when prompted.
Owner: `tsuki-event-orch` until transfer.
Role/model: related continuation for the existing independent `gpt-5.6-terra` worker in Herdr `w4:p7`; it extends the just-committed per-provider-call accounting boundary.
Reporting destination: orchestrator `tsuki-event-orch` in Herdr `w4:p6`.
Repository: `/home/kino/src/tsuki`, branch `main`, shared working tree.
Parent brief: [../brief.md](../brief.md).

## Assignment

Implement the explicit user-facing paid-provider-request budget clarified in the parent brief. Keep adapter-invocation accounting separately named; it is not the paid-request cap.

- Add one concurrency-safe budget object shared across an experiment. It must reserve one unit immediately before each actual chargeable provider request, fail before transport when no unit remains, and expose declared unit, limit, consumed, and remaining counts.
- Apply it to every Response API request, including each tool-loop follow-up. A single adapter invocation can therefore consume multiple provider-request units.
- Provide the same reservation boundary for paid Gemini embedding requests. Empty inputs that do not issue a request consume nothing. Unknown token/cost data remains unknown, never zero.
- Preserve the per-provider-call observation format committed in `80e50dd`; budget refusal must retain completed observations and clearly identify that no refused request was sent.
- Keep ordinary runtime callers explicitly unbudgeted rather than inventing a limit. Give experiment callers a separate constructor/configuration path that requires the finite shared budget.
- Add offline concurrency/test-double tests proving exact exhaustion, no transport call after exhaustion, tool-loop consumption, shared LLM/embedding consumption, and empty embedding input consuming zero. Never call live providers.

## File Ownership and Integration Boundary

Worker-owned:

- A new focused budget module under `core/src/`.
- `core/src/llm.rs`.
- `core/src/multimodal_embedding.rs` and its focused offline tests.
- This work record.

Orchestrator-owned/shared; report exact integration needs instead of editing:

- `core/src/main.rs` and other shared module roots.
- `core/src/application/thought_process_service.rs`, currently available to the runtime-execution worker.
- `core/src/server_app.rs`, `core/src/debug_api.rs`, CLI, UI, API specs, docs, and overall status.

Design the API so the orchestrator can wire the new module root and pass one shared finite budget through saved/live experiment construction. Do not add a budget field that forces unrelated runtime `ResponseApiConfig` call sites to manufacture defaults.

## Constraints and Evidence

- Re-read the current brief, `80e50dd`, worker/task-state instructions, and this record before editing.
- Use `apply_patch`; preserve runtime and API work in the shared tree. Do not stage or commit.
- Use task-specific `/tmp` Cargo roots only. No provider, server, graph, production, ignored-path, or deployment operation.
- Record changed paths, the exact reservation contract, exact offline test commands/results, and shared-root/integration needs. Report to `tsuki-event-orch` only.
