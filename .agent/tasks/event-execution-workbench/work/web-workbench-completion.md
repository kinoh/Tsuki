# Web Workbench Completion

Updated: 2026-09-12T19:24:44+09:00
State: complete; owned paths released to main for integration without staging or commit.
Role/model: independent worker, `gpt-5.6-terra`.
Owner: `tsuki-web-workbench` in Herdr pane `w4:p6`.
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

## Execution log

- 2026-09-12T19:23:00+09:00 — Resumed as the assigned Terra worker in `w4:p6` after confirming
  `HERDR_ENV=1`, the worker/task-state instructions, this record, applicable root/core AGENTS,
  and the released uncommitted shared-tree draft. Main's stated breaking-route decision is now
  actionable: remove the obsolete full-run, legacy component-run, and dry-run-commit UI controls
  and their JavaScript, while retaining event-history preview and the persisted execution/
  contributor experiment contracts. Next action: inspect the surviving static UI code and the
  main-owned HTTP route shapes, then make only the necessary owned UI/test edits.
- 2026-09-12T19:24:00+09:00 — Main confirmed the breaking removal in `server_app.rs`: the old
  full-run, legacy component-run, and dry-run-commit routes/helpers no longer exist. The preview
  request is now strictly `ThoughtProcessEventHistoryRequest` with only `input`, `history_limit`,
  `history_cutoff_ts`, and `exclude_event_ids`, rejecting legacy `mode`/`events`/`actions` fields.
  UI next action updated accordingly: remove legacy controls, `mode`, old run state/functions, and
  every first-full-run assumption; retain only read-only history preview and persisted component
  input loading.
- 2026-09-12T19:24:44+09:00 — Completed the owned static work. `debug_ui.html` now presents a
  read-only Event History Preview whose request contains only `input` and `history_limit`; it has
  no full-run, legacy component-run, or dry-run-commit control, function, route reference,
  `mode`, or `lastRun` state. Isolated Decision/contributor experiments require a fully typed,
  imported, or persisted component input. Persisted-call inspection displays its exact input,
  rendered prompt, output, status/error/timing/memory fields, and raw per-provider usage (including
  nulls); a loaded call remains the original side of a direct rerun comparison. Existing
  `monitor_ui.html` event links and all persisted execution/projection endpoints remain intact.
  Added `core/tests/web-workbench/debug_ui.test.mjs`, using Node built-ins with mocked HTTP,
  storage, DOM, and export APIs. It covers direct typed Decision requests, read-only preview
  payloads, persisted selection with nullable usage and comparison, import/export without a
  provider, budget-stopped visibility, and request failures. No server/provider was started,
  no unowned file was edited, and nothing was staged or committed.
- Verification (2026-09-12T19:24:44+09:00): `node
  core/tests/web-workbench/debug_ui.test.mjs` — 5 passed; extracted inline-script syntax check with
  `sed -n '/<script>/,/<\\/script>/p' core/static/debug_ui.html | sed '1d;$d' | node --check -` —
  passed; `git diff --check` — passed; scoped `rg` for the three removed route references,
  legacy preview `mode`, and full-run state — no matches. Main next action: integrate/review these owned paths
  with its backend changes; no further worker action is pending.

## Main integration review

2026-09-12T19:30:37+09:00 — Accepted the released UI work. Main replaced the abbreviated invalid
Decision context in mocked tests with the checked-in CLI fixture, added a named-contributor
request test, and corrected a concrete display bug: an absent live-provider budget snapshot no
longer implies a free fixture run. A regression test requires an explicit unknown-consumption
message. `node core/tests/web-workbench/debug_ui.test.mjs` passes 7/7. Main also adds the offline
UI test to `.github/workflows/test.yml`; a GitHub runner/live browser was not executed locally.
