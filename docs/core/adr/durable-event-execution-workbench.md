---
date: 2026-09-12
---

# ADR: Durable Event Execution and Isolated Component Workbench

## Context

The generic event broadcast is intentionally best-effort, while reasoning work triggered by an
accepted sensory event must survive disconnects and process restarts. The previous pipeline
persisted an input and immediately ran the whole thought process in the caller. It could not show
pending work, distinguish successful no-action from failure, or safely decide whether to retry an
interrupted paid call or external effect.

The prompt UI also required a preceding full run before most component experiments. That made it
difficult to reproduce one Decision or contributor input, inspect the exact prompt and settings,
or bound provider cost independently of production memory and action capabilities.

## Decision

- Canonical eligible ingress persists its event, pending runtime execution, and explicit source
  reference atomically. Publication happens only after that commit. Broadcast remains an
  observability channel and is not the work queue.
- Runtime workers claim pending executions through persisted compare-and-transition operations.
  A lease is a recovery checkpoint, not permission to repeat unknown external completion.
- Before a paid provider request or external effect, execution recovery safety becomes
  `completion_may_be_unknown`. A stale claim in that state becomes `completion_unknown` and needs
  an explicit operator disposition. Only work still marked `retryable` is automatically requeued.
- Execution, component call, provider call, event reference, and projection records have distinct
  owners. Causality uses source/consumed/produced event IDs; it is never inferred from timestamps
  or adjacent rows.
- Canonical SQLite event history and the conversation-recall graph are separate. Projection state
  records make lag and failure inspectable and repairable without rewriting canonical history.
- Thought-process components exchange typed data inside one orchestration execution. They do not
  become autonomous modules merely because their inputs and outputs are inspectable.
- Saved component inspection performs no provider request. A live experiment receives only
  isolated capabilities and an explicit finite provider-request budget. The budget is reserved
  immediately before every chargeable LLM or embedding request, including tool-loop follow-ups;
  an adapter invocation count is separate internal accounting.
- Usage stays nullable when the provider does not report it. Token observations do not imply an
  exact monetary price.

## Rationale

This separates three contracts that need different guarantees:

1. canonical domain facts in the event store;
2. durable orchestration state with claim and recovery semantics;
3. best-effort event publication for live observers.

Typed saved inputs and capability-limited experiments reuse production component logic without
granting production state, memory, tools, messages, or unbounded provider access. Explicit
references and per-call evidence make failures diagnosable without feeding observability back into
the model context.

## Rejected Alternatives

- Treating WebSocket or broadcast delivery as the execution queue: a disconnected or restarted
  process loses work.
- Retrying every stale running execution: a paid call, message, or tool may already have completed.
- Using timestamp adjacency for causality: concurrent and delayed work makes the inference false.
- Counting one component or adapter invocation as one paid request: tool loops and embeddings can
  issue several independently charged requests.
- Reusing production `AppState` with scattered dry-run booleans: one missed branch can mutate
  memory or execute an external action.

## Compatibility Impact

breaking-by-default (no compatibility layer)
