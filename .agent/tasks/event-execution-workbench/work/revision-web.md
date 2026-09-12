# Queue-free revision: Web workbench

Updated: 2026-09-12T20:20+09:00
Role: worker; model gpt-5.6-terra; direct main Astra w4:p2. Shared /home/kino/src/tsuki main.
State: assigned, startup pending. Read top authorized revision in ../brief.md.

## Exclusive write ownership

core/static/debug_ui.html, core/static/monitor_ui.html, core/tests/web-workbench/debug_ui.test.mjs,
this record. No Rust, API schemas, fixtures, docs, Git mutations or subdelegation.

## Deliverable

Remove job scheduling/claims/leases/recovery/operator-disposition UI; execution records are
observations, not work items. Status started means start recorded and no finish yet; it is not
proof a process remains alive. Remove completion-unknown POST UI. Preserve execution list/detail,
source/component/provider inspection, nullable usage, original-vs-rerun, projection repair.
Add cognition and action-execution standalone controls without a full-run prerequisite. All four
component categories accept saved/imported/edited typed input; synthetic edits must be labeled.
Use embedded LLM response fixtures rather than server-local paths; fixtures must survive export/
import. Cognition/action use state/effect fixtures and do not silently invoke paid providers or
production tools/state. Do not require LLM model/budget fields for a non-LLM state replay.

Routes: /admin/thought-process/experiments/{decision,contributor,cognition,action-execution}.
Stateful request/envelope and revised Decision/contributor shape will be published EARLY in
revision-components.md by its Terra owner. Read it before implementing dependent requests. Main
owns HTTP. Start with queue-UI removal and tests, then integrate the recorded component contract;
ask main for exact missing shapes rather than inventing them. Fixture examples are owned by Luna
revision-contracts; coordinate via main/records and do not overwrite fixtures.

Show actual memory read/change data, including intended vs applied and failures/unknowns. Do not
render absent observations as no changes or zero cost. Preserve per-component responsibility.
Use built-in Node/mock HTTP/DOM/storage tests; cover all direct runs, no requests on inspection/
import/export, budget stop and failure, memory fields, nullable usage and no old control routes.
No browser/server/provider/production launch, ignored paths or existing process stops. Read skill
worker/task-state/Herdr and repo rules. Main owns commits. Record exact results and release paths.

