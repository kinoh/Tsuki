# Backend assignment

Role: worker, model gpt-5.6-terra, no delegation. Report directly to Astra director w4:p2 through Herdr and this record. Repository /home/kino/src/tsuki, main. Read ../brief.md and agent-coordination skill worker instructions.

Purpose: implement the brief's no-limit experiment behavior, removing required cap configuration and refusal paths while keeping call/usage/error accounting. Full execution is a finite DAG; paid caps were not requested.

Allowed files: core/src/**/*.rs and core/tests/fixtures/component-experiments/**; this work record. Excludes HTML/Web tests, api-specs, docs, other .agent files, generic unrelated runtime/bench budgets. Coordinate any needed expansion with director. Existing Rust generic provider budget infrastructure may stay for unrelated consumers; remove dead experiment-specific wiring/functions as appropriate. Do not use unlimited numeric sentinel or silent default as workaround.

Contract agreed: ComponentExperimentConfig {adapter}; ResponseApi adapter has model, instructions, temperature, max_output_tokens, no paid_provider_request_limit. FullExperimentConfig {contributors,decision,action_execution}. Experiment envelopes retain adapter_invocations:{consumed}, remove provider_request_budget. Full result {components}. Remove experiment BudgetStopped and ProviderRequestBudget variants if no longer reachable; generic execution-store statuses may remain. Adjust shared CLI experiment flags/config/tests because same service must compile, but no unrelated harness budget changes. Exact counting preserved, including multiple Action generations and no-op inspect actions.

Deliverables: changes + targeted tests + progress/results in this record. Do not stage or commit: report ready so director serializes commit (explicit transfer of Git ownership). No paid network, no existing process stops, no ignored files. CARGO_TARGET_DIR=/tmp/tsuki-workbench-cargo-target already usable outside repo; cargo check --bin tsuki-core-rust then relevant full/component/thought service/CLI tests. No need full suite unless warranted. Avoid cargo fmt churn outside owned relevant changes.

Dependencies: director updates API/UI against contract above concurrently. Send uncertainty directly before modifying contract. Current state: assigned; no work started.
