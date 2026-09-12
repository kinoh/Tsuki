# Thought Process Model

Status: active model; durable runtime wiring and the administrative workbench follow the execution
contract in `execution-workbench.md`.

## Motivation

The current module model makes the admin prompt surface hard to reason about because a single
debug run can mix several concerns:

- event selection and history formatting
- concept activation and recall
- prompt execution
- response choice
- action execution
- state and concept graph side effects

Submodules are also not an established compatibility surface. The model can therefore be changed
without preserving the current direct submodule invocation contract.

The goal is to make each turn understandable as one bounded thought process with explicit events,
decision context, deliberation output, selected actions, action results, and trace.

## High-Level Shape

```
events
  -> cognition
  -> deliberation contributors
  -> decision
  -> action execution
  -> output events
```

Events are the durable record of what happened. Ordered event history is the only primary input to
a thought process. There is no separate "current external input" concept; an external input is
simply an event in the history being considered.

Runtime event delivery invokes the thought process for an eligible input. A durable orchestration
execution records the observed start, component observations, event references, and terminal
outcome; it does not control delivery, claim work, grant retry permission, or trigger restart
replay.

Within a thought process, components may exchange typed data directly. Events are not required for
every internal edge.

## Event History as Input

A thought process starts from explicit ordered event history.

The caller may decide how far back to retrieve events, but it should not pre-resolve
concept graph context, recalled history, or available action choices as separate run inputs. Those
belong to cognition.

History limits apply to events that are eligible for model context, not to raw event-store rows.
Operational records such as scheduler and self-improvement maintenance events may be scanned, but
they must not consume history budget when they are omitted from the model-facing context.

The input contract should stay narrow:

```
ThoughtProcessInput
  event_history
```

This keeps the run reproducible without inventing a second input channel beside the event stream.
Cognition derives the latest external input from the ordered event history when it needs one.

## Cognition

Cognition constructs the decision context.

It owns interpretation of the provided event history, including any access to concept graph,
recall, or state required to build the context. It also decides which actions are available to
decision for this thought process.

Cognition may perform internal state updates that belong to its own responsibility, such as
concept graph activation. Those updates are not modeled as transferable effects. In dry-run or
inspection mode, the component should expose what it would have changed as trace for humans.

Example output shape:

```
DecisionContext
  context
  available_actions
  action_context
```

`context` is the cognitive context used by decision. It may include interpretation,
focus, relevant history, recalled facts, active concepts, and other compact context chosen by
cognition.

`available_actions` is the set of actions decision may choose from in this thought process.
Each available action should describe its name, when it is appropriate, and how to write its typed
payload.

`action_context` is the bounded conversational context that action execution needs to realize
selected actions. It includes recent event history and the latest input because user-facing
execution must preserve conversational flow without requiring the executor to parse the full
decision context.

Cognition does not produce the final user-facing response and does not decide which external
action to execute.

## Deliberation Contributors

Deliberation contributors produce text contributions for decision.

They are the place for former submodule-like behavior: motive lenses, risk checks, task
decomposition, focus modeling, or other bounded analyses that are useful before action choice but
should not execute external actions.

There is no separate `Deliberation` actor. Contributor execution is part of thought process
orchestration: after cognition constructs the decision context, the orchestrator runs all active
contributors against that context and passes their combined output to decision.

Contributor execution is intentionally separated from concept graph activation for now. Activation
has proven difficult to tune as an execution gate. A future router may use an LLM to decide which
contributors should run, but the current model favors predictable always-on contributors over
activation-driven firing.

Contributor output shape:

```
DeliberationContribution
  source
  text
```

`source` identifies the deliberation contributor that produced the output.

`text` is the contributor's single unstructured LLM output. It may be prose or compact notation
such as `operation=add; motive=epistemic; target=submodule; aim=clarify boundary`. The thought
process does not assign schema-level meaning to that notation.

The orchestrator aggregates contributor outputs into:

```
DeliberationOutput
  contributions
```

`DeliberationOutput` is the aggregate output of running deliberation contributors.

Existing submodules fit here when they are retained. A former submodule should no longer be treated
as an arbitrary standalone prompt or a decision-callable tool. It should instead become a
deliberation contributor that emits one text contribution according to its own explicit contract.

## Focus-Pragmatic Notation

Focus-pragmatic notation is one useful way to write `DeliberationContribution.text`. It is not a required
stage, a required top-level output shape, or a schema interpreted by the thought process.

It describes a possible intent as:

```
intent = focus operation x pragmatic motive
```

The focus operation describes how the process handles the current conceptual focus. The pragmatic
motive describes why that operation is useful in the current context. The resulting intent may be
realized by a user reply, a task action, a notification, a no-op, or another available action.

The current focus does not need to be persisted as a separate durable state. It should normally be
reconstructed from recent events, active concepts, and recalled context by cognition or by the
contributor producing the intent candidate.

Focus operations:

- `paraphrase` - express the same concept differently.
- `switch` - move attention to a related concept.
- `add` - add or update an attribute, evaluation, example, quantity, or similar information.
- `topic_shift` - move the conversation to a different topic.

Pragmatic motives:

- `affiliation` - adjust rapport, distance, face, or empathy.
- `self_interest` - manage impression, risk, or the agent's own operating conditions.
- `play` - create amusement, exaggeration, teasing, or other playful movement.
- `epistemic` - align understanding, correct recognition, or improve accuracy.
- `meta` - manage conversational progress, sequencing, or transition.

Example contribution:

```
DeliberationContribution
  source: curiosity
  text: operation=add; motive=epistemic; target=submodule; aim=clarify responsibility boundary
```

When this notation is used, the text should identify the focus operation, pragmatic motive, focus
target, and compact intent. It should not be a finished reply and should not imply that all actions
are conversational.

## Decision

Decision chooses actions from the decision context and deliberation output.

It consumes the decision context, available actions, and deliberation contribution text. It should
not directly execute external actions or mutate durable internal state.

Example output shape:

```
DecisionOutput
  actions
  reason
```

`actions` are selected from `available_actions`. An empty list means no external action should be
executed.

`reason` explains the selection for trace and operator inspection.

The decision output should stay small. It should not contain generic state effects, concept graph
effects, or execution results.

## Actions

An action is an external effect: something that affects the user, another system, or the outside
world.

Examples:

- user reply
- notification
- MCP tool call
- schedule operation
- file, network, or API interaction

An action selected by decision has a uniform shape:

```
Action
  name: string
  payload: action-specific payload
```

`user_reply` is an action, but actions are not limited to conversation replies. The same decision
may select a reply, a task execution, a notification, a schedule operation, a concept-graph-facing
operation, or no external action.

The action `payload` is action-specific and typed. Conversation-facing `user_reply` actions must
carry a single focus-pragmatic intent:

```
FocusPragmaticIntent
  operation: paraphrase | switch | add | topic_shift
  motive: affiliation | self_interest | play | epistemic | meta
  target: string
  aim: string
```

Decision must select one conversational intent rather than blending multiple deliberation
candidates. It may minimally repair the selected intent so it fits the current context, but it
must not use the payload as a free-form response-policy field. Operational `perform_task` actions
carry:

```
PerformTaskPayload
  task: string
```

Direct actions are allowed only when the decision output fully determines the external effect
without additional interpretation, realization, or tool-input construction. Conversation replies
are not direct actions: decision selects the conversational intent or response policy, and action
execution realizes the surface text. Operational actions that require query, command, request, or
payload construction must be handled by an executor rather than encoded directly by decision.

Actions are made available by cognition and selected by decision. Action execution
performs only the selected external actions.

Internal state changes are not actions. Concept graph activation, recall bookkeeping, local state
maintenance, and trace/debug records are component-owned behavior. They may be previewed for
humans during dry runs, but no later component should depend on receiving them as a contract.

## Action Execution

Action execution applies selected external actions.

It owns:

- validating selected actions against available executors
- executing selected external actions
- realizing conversation-facing actions from selected intent when that responsibility belongs to
  the executor
- emitting resulting output events
- recording action results and failures

Action execution does not discover actions and does not decide which action should happen.

Execution may be simple for true direct actions, but it is not limited to a dispatcher. Complex
actions may be handled by dedicated execution components that use LLMs and tools to carry out the
selected action. Decision still only selects actions; it does not execute tools directly and does
not produce final conversation surface text.

Conversation surface instructions belong to the action executor prompt, not to Decision. Decision
passes the selected focus-pragmatic intent in the `user_reply` payload; orchestration also passes
the action context produced by cognition. Examples, style rules, and final wording policy for
user-facing text live in the `Action Execution` prompt section.

Action execution must support dry-run as an inspection mode, not as a partial external execution.
In dry-run mode it must not emit events, mutate application state, call external tools, or send
messages to users. Stateless LLM realization is not an application side effect for this purpose:
LLM-mediated conversation actions should still run so operators can inspect the realized surface
candidate for the same selected action payload. For tool-mediated actions, dry-run shows the tool
name, tool payload, and LLM/tool plan without performing the external tool call. Commit mode performs
the selected action and records action results.

## Trace

Trace is for operators and development UI. It is not a data contract between components.

Useful trace fields include:

- component input preview
- rendered prompts and contexts
- component output
- component wall-clock timings for response-path analysis
- component-owned sub-step timings when a component performs multiple runtime operations
- LLM usage observations returned by component-owned LLM calls
- available actions
- selected actions
- intended state changes in dry-run mode
- applied state changes in commit mode
- action results
- logs and timing

Because trace is observability data, downstream components must not rely on it for behavior.
LLM usage persistence remains owned by the LLM usage recorder. Thought process trace may copy
usage values and usage record identifiers returned from LLM calls so an inspection run can show
token consumption without making the usage table aware of thought process runs.

## Runtime Observability Events

In commit-mode runtime execution, the thought process orchestrator emits debug-only component
observation events as part of the normal event stream. The owner is application orchestration. The
target boundary is runtime observability: admin/debug consumers use these events to inspect and
tune actual response-path behavior. They are not primary conversation events and must not be
included in model input history.

The event contract is:

```
source: thought_process
modality: state
tags:
  - debug
  - thought_process
  - component:{component_key}
  - run:{run_id}
  - error              # only when the component failed
payload:
  run_id
  component
  input                # component-specific input snapshot
  output               # component-specific output, absent on failure
  elapsed_ms
  metrics              # optional component-owned sub-metrics such as sub-step timings
  usage                # optional LLM usage copied from the component response
  memory_observations  # optional component-owned memory reads and their results/errors
  memory_changes       # optional intended/applied/failure/unknown changes
  error                # present only on failure
```

`run_id` correlates component observations that belong to the same thought process. It is a
correlation key, not an ordering or transaction guarantee. The event does not carry a `stage`
field because event stream timing is not a control-plane contract. It also does not carry `ok`;
failure is represented by the presence of `error` and the `error` tag.

Expected producers are cognition, deliberation contributors, decision, and action execution.
Expected consumers are the admin prompt/debug UI, event-log inspection, and response-path analysis.
Compatibility Impact: breaking-by-default (no compatibility layer).

## Analysis Components

The future model may contain multiple cognitive analysis components, but they do not all need to
be independent event-driven modules.

Split a component only when the split creates a useful contract:

- its input and output can be typed clearly
- it should be evaluated or tuned independently
- it may be rerun when additional analysis is useful
- downstream consumers are meaningful and stable
- its trace is useful to operators

Keep tightly coupled reasoning together when splitting would only expose unstable intermediate
representations or increase prompt tuning surface area.

Possible components include:

- input interpretation
- focus or intent analysis
- speech motivation analysis
- deliberation contribution
- concept activation
- recall selection
- candidate response analysis
- action availability selection
- action text composition

These are examples, not required nodes.

## Event Boundary

Events should record durable facts and important observations:

- external inputs
- selected user-facing responses
- executed external actions and their results
- durable state or concept changes when they are domain facts worth recording
- run trace summaries needed for later inspection

Events should not be required for every internal edge between cognitive components. Internal data
flow belongs to the thought process.

## Development UI Implications

The admin prompt UI should replace legacy module-specific debug runs with thought process
inspection. There is no compatibility requirement for router, decision, or submodule debug
endpoints that reconstruct or override their own run contexts outside the thought process
contract.

Useful inspection surfaces:

- ordered event history preview
- cognition output
- available actions
- rendered prompts and contexts per component
- deliberation output
- deliberation contributions
- decision output
- selected actions
- action execution results
- dry-run intended changes and commit applied changes
- run trace and comparison between reruns

The UI should make clear whether a component run is preview-only, executed in dry-run mode, or
executed in commit mode. Dry-run/commit is a component execution mode for observing or applying
that component's own side effects, not a separate effect aggregation system.
When a full dry-run produces user-facing events that can be materialized without rerunning the
thought process, the admin UI may expose those events as a committable event list. Committing that
list appends the same event contracts as a direct commit run for the supported actions. Tool-backed
actions that dry-run did not execute must fail instead of pretending to have the same commit
result.
History preview uses a numeric history limit only; setting the limit to `0` is the way to inspect a
run without prior event history.

Component-level runs are allowed only when their inputs are the same contracts the component would
receive inside a thought process:

- cognition run: ordered event history
- deliberation contributor run: decision context
- decision run: decision context plus deliberation output
- action execution run: available actions plus selected actions plus action context

These runs execute one thought-process component in isolation, but they are not legacy
module-specific debug runs. Each run must use the same typed input that the component would receive
inside a thought process. Editing an intermediate input for inspection is a synthetic run and must
be labeled as such in the UI.

## Migration Notes

The current submodule contract does not need compatibility preservation.

A minimal migration path is:

1. Introduce a thought process input that accepts explicit ordered event history.
2. Rename or wrap router behavior as cognition context construction.
3. Move concept graph and recall selection under cognition responsibility.
4. Add deliberation contributors between cognition and decision.
5. Recast retained submodules as always-on deliberation contributors that produce one text
   contribution each.
6. Treat focus-pragmatic output as one possible contribution notation, not as a required
   thought-process stage or schema.
7. Change decision behavior to choose actions from decision context and deliberation output.
8. Represent user replies as actions without requiring the decision output to contain final reply
   text.
9. Move direct external action execution out of decision.
10. Replace submodule debug execution with thought process inspection and component-level runs.

The existing event stream remains useful as the durable history layer, but the proposed model does
not require every reasoning step to be an event-driven autonomous module.

## Compatibility Impact

breaking-by-default (no compatibility layer). The current submodule invocation contract, direct
reply-text decision contract, and arbitrary submodule debug execution surface are not compatibility
surfaces that must be preserved.
