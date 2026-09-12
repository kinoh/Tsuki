---
date: 2026-09-12
---

# Observation-only execution records

## Context

The execution workbench needs durable visibility into event-driven thought-process execution,
component calls, provider usage, memory inspection, and explicit source/consumed/produced event
identities. A database queue with claims, leases, recovery states, and operator dispositions
would make an observation record responsible for delivery and replay. That boundary is unsafe for
paid provider calls and external effects: a recorded start without a finish cannot establish that
the effect did not happen.

## Decision

Execution storage is observation-only. Runtime event delivery invokes the thought process and
serially records a start observation. The record may later receive one terminal observation:
`completed`, `completed_no_action`, `failed`, or `budget_stopped`; `started` means that no terminal
observation has been recorded yet. Component observations use `started`, `completed`, `failed`, or
`budget_stopped`.

Execution records do not expose or persist eligible timestamps, queue state, worker identity,
claim tokens, leases, attempt counters, recovery safety, completion-unknown dispositions, or
operator retry controls. A missing terminal observation remains unfinished observation. Runtime
does not poll the execution table, replay unfinished executions after restart, or automatically
reissue a paid call or external effect. Any delivery lag, invocation failure, or observation
persistence failure is reported explicitly with its concrete execution/component identity.

Read-only execution inspection and conversation-recall projection inspection/repair remain
available. Projection repair is a separate persistence concern and does not authorize thought-
process invocation.

## Rationale

Runtime event delivery owns the decision to invoke. Observation storage owns durable evidence for
operator inspection. Keeping those responsibilities separate prevents a stale row from becoming
an implicit control signal and preserves the distinction between an absent observation and a
confirmed absence of an external effect. Explicit event references, exact component input/output,
memory observations/changes, provider usage, and nullable unknown usage retain the evidence needed
for replay-oriented analysis without silently replaying behavior.

## Rejected alternatives

- A persisted pending worklist with claims and leases was rejected because it turns storage into a
  scheduler and makes lease expiry look like permission to retry.
- Automatic restart recovery or requeue was rejected because a paid request or external effect may
  have completed before the process failed.
- An operator completion-unknown disposition endpoint was rejected because this revision records
  observations and inspection evidence; it does not add a second state-changing control plane.

## Compatibility Impact

breaking-by-default (no compatibility layer). Queue-control fields, statuses, routes, and
disposition schemas are removed rather than retained as compatibility aliases.
