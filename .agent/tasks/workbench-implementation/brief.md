# Workbench implementation

User authorized implementation of the latest reviewed UI image on 2026-09-27 ("implement it"). Director: Astra in /home/kino/src/tsuki. No preexisting changes.

## Requirements
- Self-contained verification at /admin/prompts, no regular chat or CLI required.
- Match image /home/kino/.codex/generated_images/01a0deb0-7635-74d3-bb15-d257353ce507/exec-1bf39951-29ce-408b-9586-893e5ec8ad94.png: narrow history sidebar, top whole-run composer/settings, saved execution header, selectable DAG with Cognition direct context edges to Decision and Action, component input/result panes.
- Distinguish immutable saved executions from whole-run drafts and selected-component drafts. Replay creates a new execution, never runs downstream. Display Decision operation/motive/target/aim accurately.
- Error states were excluded from the concept image only; implementation must surface actual errors.
- Experiments never append canonical events, mutate production memory, send messages, invoke external tools, or write production usage. Snapshot cognition must be explicit; full runs compose the existing component logic, using shared paid-request budget.

## Integration contract (director decision)
- GET /admin/thought-process/experiments/template returns {input: CognitionComponentInput, configuration: FullExperimentConfig}. Synthetic empty-memory snapshot is explicitly labeled; model/prompts/contributors sourced from current runtime configuration. Return paid limits 0 to require user choice before live run; UI leaves budget blank. Input latest_input can be blank before editing, not at execution.
- FullExperimentConfig: {contributors:[{name,context_template,configuration:ComponentExperimentConfig}], decision:ComponentExperimentConfig, action_execution:ComponentExperimentConfig, paid_provider_request_limit: integer}. Live component limits must equal global limit (UI updates all); one shared atomic allowance enforces aggregate. Fixture configs reuse existing {kind:fixture,response:{text,usage}}. Action fixture response is the boundary response for each selected action; live action adapters have no tools or emit capability.
- POST /admin/thought-process/experiments/full accepts {input:CognitionComponentInput,configuration:FullExperimentConfig}; returns {execution:ExecutionRecord,result:{components:[ComponentExperimentEnvelope],provider_request_budget: snapshot|null}}. One full_experiment execution with real component_calls, existing GET execution detail shape. Input/config stored exactly for editing/rerun.
- Full input text is input.snapshot.latest_input. UI updates latest_input and the synthetic event/history representation explicitly when submitting an authored input. Editable advanced snapshot settings permit captured/imported context; never falsely imply production recall occurred.
- Existing component endpoints remain. Node replay uses saved exact typed input/config; missing runtime executable config requires explicit editing. Full Action component call input must support existing isolated action replay: persist ActionComponentInput with actual boundary results in fixture_effects. configuration can be inspected; component replay of action uses existing fixture route.

## Constraints and acceptance
Follow AGENTS.md, no ignored files/secrets/process disruption; no built-in subagents, no re-delegation. Only director stages/commits (serialize Git). Workers may edit assigned files and own work record only. Director verifies integration, docs/OpenAPI, meaningful Rust and web tests, browser rendering if available, then commits. No paid provider calls for verification. No production actions. No env/delivery additions expected.
