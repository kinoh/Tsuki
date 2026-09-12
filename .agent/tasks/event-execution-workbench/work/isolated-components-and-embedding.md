# Isolated Cognition/Action Experiments and Embedding Accounting

Updated: 2026-09-12T18:50:00+09:00
State: planned; begin after persisted Decision/contributor experiment ownership is serialized.
Owner: `tsuki-event-orch`, independent `gpt-5.6-sol` orchestrator in Herdr `w4:p6`.
Repository: `/home/kino/src/tsuki`, branch `main`, shared working tree.
Parent brief: [../brief.md](../brief.md).

## Assignment

Complete the component workbench beyond the Decision milestone and close the mandatory paid
embedding observation gap.

- Give cognition and action execution reusable typed standalone input/output envelopes shared by
  runtime, CLI, and HTTP assembly. Cognition experiments consume an explicit captured/synthetic
  snapshot capability; action experiments record selected actions and use explicit fixture results.
- Experiments must not use production graph/memory mutation, canonical event append, external
  tools/messages, or production usage accounting. Missing snapshot/fixture data fails with no
  fallback. A fixed clock is explicit where component behavior observes time.
- Thread an explicit request-scoped execution paid-call capability through cognition, concept
  retrieval, concept-graph multimodal search, and Gemini transport. Do not infer execution identity
  through globals or task-local state.
- Before an embedding transport request, enforce the shared experiment provider-request budget when
  present and durably establish the execution/component completion-risk boundary. After success or
  failure, persist one `PaidCallKind::Embedding` observation with execution/component/call IDs,
  model, timing, provider response ID when available, nullable usage, and concrete error. Unknown
  usage remains null.
- Ensure the runtime cognition component call and its embedding observations share one explicit
  component identity. A persistence failure after a possibly completed request must leave the
  execution non-retryable/`completion_unknown`; it cannot silently become success or be reissued.
- Add offline transport/snapshot/fixture tests for zero-budget refusal before transport, successful
  and failed embedding observations, persistence failure, experiment isolation, and standalone
  cognition/action execution without server or production graph startup.

## Expected Ownership After Handoff

- `core/src/application/thought_process_service.rs` after component-experiments is committed.
- `core/src/application/concept_retrieval_service.rs`.
- `core/src/activation_concept_graph.rs`.
- `core/src/multimodal_embedding.rs`.
- `core/src/application/execution_service.rs` and a new focused capability module if useful.
- New cognition/action experiment service tests and this work record.

Shared roots, `core/src/main.rs`, `core/src/server_app.rs`, static UI, OpenAPI, docs, overall status,
staging, and commits remain orchestrator-owned. Coordinate any persistence-store edit after
projection repair is serialized.

## Constraints and Evidence

- Use only explicit test doubles and task-specific `/tmp` Cargo roots. No live LLM/embedding
  provider, server, graph, production service/data, ignored-path operation, staging, or deployment.
- Preserve the already-tested Decision/contributor envelopes and provider-round observations.
- Record the concrete capability signatures and ownership before edits, then exact offline checks
  and remaining integration boundaries before handoff.
