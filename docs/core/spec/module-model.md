# Module Model

## Event Stream

The event stream is the central artifact of the runtime. It is an append-only log of domain facts.

- Modules read from the event stream to form context.
- Modules write to the event stream to record what happened.
- The event stream is an observability channel, not a control bus. It does not guarantee causal
  ordering or synchronization between modules (see `adr/event-stream-consistency.md`).

## Modules

A module is an autonomous unit that reads events and emits events. Autonomous modules do not
communicate with each other directly — there is no direct module-to-module contract. Coordination
between autonomous modules happens through the shared event stream.

Components inside one application-owned thought-process execution are not autonomous modules.
They exchange explicit typed inputs and outputs under the orchestration contract described in
`thought-process-model.md`. Durable execution observations record what runtime delivery observed;
they are not a work queue, worker claim, lease, retry permission, or event-stream ordering
guarantee.

This means:
- Adding or removing a module does not require changing other modules.
- A module cannot assume anything about what another module has done or will do.
- Module behavior is defined entirely by which events it reads and which events it emits.

## Module Roles

### Router

Reads incoming input events. Queries the concept graph for activated concepts, skills, and
episodes. Emits an activation snapshot event for the current turn.

Role in event terms: **input → activation state**.

Router does not decide how to respond. It does not know Decision exists.

Repeated or familiar inputs may still activate and surface new facets — strict deduplication is
intentionally avoided to preserve liveliness.

### Submodules

Retained motive analyses run as active typed deliberation contributors inside the thought process;
they produce one source/text contribution directly for orchestration. They do not emit a separate
suggestion event for every internal edge. The three built-in motives are:
- `curiosity` — maximize learning and feedback opportunities.
- `self_preservation` — prioritize stable operation and risk reduction.
- `social_approval` — improve perceived helpfulness and rapport.

Role in thought-process terms: **decision context → source/text contribution**.

Contributors do not communicate with each other. A contributor does not know whether its
contribution will be used. A future router may select contributors, but the current model runs all
active contributors predictably.

### Decision

Consumes cognition's typed decision context and the aggregate source/text contributions, then
selects typed actions and a reason. It does not execute external effects or emit final surface
text; action execution owns effect realization and resulting output events.

Role in thought-process terms: **decision context + contributions → typed actions**.

Decision does not re-derive activation; cognition owns event-history interpretation and memory
access needed to construct its context.

## Extension Guidance

- New modules should be defined by their event read/write contract, not by their position in a
  sequence.
- If a new autonomous module needs output from another module, read it from the event stream. If a
  bounded component exists only inside one orchestration execution, define its typed internal
  contract instead of manufacturing an event for every edge.
- Module count and composition can change without touching other modules or the event stream schema.
