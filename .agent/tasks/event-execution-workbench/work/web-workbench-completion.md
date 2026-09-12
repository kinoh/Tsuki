# Web Workbench Completion

Updated: 2026-09-12T19:12:00+09:00
State: assigned; start after former Sol orchestrator releases static UI files.
Role/model: independent worker, `gpt-5.6-terra`.
Owner: new `tsuki-web-workbench` session; pane/start confirmation pending.
Reports to: main Astra in Herdr `w4:p2` directly. No orchestrator or further delegation.
Repository: `/home/kino/src/tsuki`, shared `main`, starting HEAD `21e7b75`.
Requirements/authorization: [../brief.md](../brief.md), especially the team-replacement revision.

## Bounded assignment

Finish and behaviorally verify the existing Decision/individual-contributor Web workbench slice.
Adopt the existing uncommitted static UI draft; do not rewrite the UI wholesale.

- Persisted execution list/detail, source-event navigation, selected component input/prompt/output,
  per-provider usage/error/timing, null-versus-zero, and original/rerun comparison must work.
- Saved or fully typed synthetic input runs directly without a prior full run. Export/import must
  preserve the actual component input, provenance, and explicit adapter configuration without
  invoking any provider. Loading a component must not substitute orchestration-wide data.
- Fixture/live mode, actual paid-provider-request budget, separate adapter-invocation limit, and
  effect isolation must be explicit before running. No hidden default paid budget or automatic run.
- Projection lag/failure and explicit repair must use the implemented endpoints and expose failures.
- Remove obsolete full-run/commit controls and dead code once main confirms those routes removed.
  Do not enable the unsafe legacy cognition/action route. Snapshot cognition/action endpoint
  integration is a later bounded follow-up after main supplies exact stable contracts.
- Add repeatable offline UI behavioral checks with mocked HTTP/storage; no live server/provider.
  Cover direct synthetic input, saved-input selection, import/export, request route/payload,
  request failure, budget-stopped/no-action success, nullable usage, and comparison. Use existing
  tools or Node's built-in test facilities; avoid adding a frontend framework for this.

## Exclusive write ownership

- `core/static/debug_ui.html`
- `core/static/monitor_ui.html`
- New `core/tests/web-workbench/` files only for these offline checks.
- This work record.

Rust/server/CLI, API YAML, docs, fixtures under component-experiments, overall status, index,
staging, and commits belong to other owners. Ask main for any necessary contract change and
continue independent checks; do not patch another owner's file. Main serializes commits.

## Verification and handoff

Read applicable AGENTS and coordination worker/task-state instructions. Use apply_patch. No
ignored files, production data, .env, network provider calls, process stops, or system installs.
Run owned checks once at each coherent checkpoint; record exact commands and outcomes. Report
actual bugs and contract dependencies to main `w4:p2`, then release owned paths when done.
