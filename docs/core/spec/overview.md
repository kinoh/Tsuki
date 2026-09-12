# Core — Overview

The core is the backend runtime. It receives input, activates memory, runs a typed thought process,
and emits events. Autonomous modules coordinate through the event stream; components within one
application-owned thought process exchange typed values directly.

## Functional Areas

**Event stream** — append-only log of domain facts. Every module reads from and writes to the
stream. The stream is an observability channel, not a control bus. See `module-model.md`.

**Thought process** — one application-owned typed execution:
- Cognition: builds decision context and available actions from event history.
- Active deliberation contributors: produce source/text contributions.
- Decision: selects typed actions and explains its choice.
- Action execution: realizes selected effects and records results.

Autonomous event modules remain independent of this internal component sequence. See
`module-model.md` and `thought-process-model.md`.

**Concept graph** — Memgraph-backed semantic memory. Stores concepts, episodes, skills, and
relations with arousal state. Router queries it for activation; conversation recall uses a derived
vector projection in it. See `skill-model.md`, `conversation-recall-model.md`.

**Scheduler** — in-process scheduler that emits events on structured recurrence. No cron; no
separate fired-history store. See `scheduler-model.md`.

**Self-improvement** — auditable proposal/review/apply flow for prompt updates. All steps are
events. Apply is deterministic and non-LLM. See `self-improvement-model.md`.

## Key Constraints

- Event stream is the source of truth for history and domain facts; runtime delivery invokes eligible
  thought processes without treating observation records as a queue.
- Modules are autonomous; adding or removing one must not require changing others.
- Configuration boundary: secrets in env vars, non-secrets in `config.toml`, no fallbacks.
- All prompt text comes from `prompts.md`; startup fails fast if any required section is missing.
- Breaking-by-default: no compatibility layers unless explicitly justified in an ADR.
