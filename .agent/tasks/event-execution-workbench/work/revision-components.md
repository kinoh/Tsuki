# Queue-free revision: components and isolated state

Updated: 2026-09-12T20:20+09:00
Role: worker; model gpt-5.6-terra; reports directly to main Astra w4:p2.
Repository: /home/kino/src/tsuki, shared main. Read the top authorized revision in ../brief.md.
State: assigned, new independent session startup pending. Prior ownership released.

## Exclusive write ownership

- core/src/application/thought_process_service.rs
- core/src/application/component_experiment_service.rs
- core/src/application/{concept_retrieval_service,concept_activation_service}.rs
- core/src/activation_concept_graph.rs
- core/src/cli.rs (component command parsing/dispatch helper, not main.rs)
- New narrowly scoped component/observation modules if the existing file should be split; report
  main's required mod declarations before callers rely on them.
- This record. No store/db/runtime service/HTTP DTO/server/static/API/docs fixture edits.

## Deliverable

Implement the authorized revision for components: align contributor/Decision/action contracts with
docs/core/spec/thought-process-model.md (read all; distinguish older core/AGENTS.md policies using
newer May 6 decision). Complete cognition and action isolated execution through shared runtime
behavior with saved state/effect fixtures, not whole-result replay. Capture complete reusable
cognition inputs and actual memory reads/changes; label intended/applied/failure/unknown honestly.
Expose persisted and nonpersisted typed experiment entrypoints for main's HTTP and CLI assembly.
Decision/contributor keep finite actual provider-request budgets. Replace server-local fixture
paths in HTTP configuration with embedded response fixture data; CLI may load a file into that
same payload. No paid tests/live services.

Main rewrites observation storage: NewExecution loses eligible_at_ms; ExecutionRecord loses all
claim/attempt/recovery/disposition fields; status becomes started/completed/completed_no_action/
failed/budget_stopped. create_execution records Started; no separate claim. start_component_call,
finish_component_call, finish_execution keep other parameters but lose claim-token arguments.
Component persistence must be observation only, no claim/lease/worker fields. Preserve usage,
input, prompt, configuration, output, error and event references. Main owns runtime collector:
send exact cognition input and memory event payload contract needed by embedding scope.

Publish concrete request/envelope/functions and CLI command names in this record EARLY and notify
main. UI/API workers can then read it; do not edit their files. Prefer existing names where their
meaning still fits; no compatibility wrappers. Keep action and cognition state fixtures distinct
from LLM response fixtures; no arbitrary model/config defaults for components that do not call LLM.

## Rules and checks

Use agent-coordination worker/task-state and Herdr skills; no subdelegation/Sol/builtin subagents.
Use apply_patch, scoped rustfmt, offline fixtures, no ignored paths/process stops/Git mutations.
Main serializes commits for everyone. Cargo uses CARGO_HOME=/tmp/tsuki-event-workbench-cargo-home
CARGO_TARGET_DIR=/tmp/tsuki-event-workbench-target. Main is changing storage/runtime concurrently;
record compiler boundary failures precisely rather than editing those files. Release ownership at
a coherent tested handoff. Keep current operations and exact results here.

