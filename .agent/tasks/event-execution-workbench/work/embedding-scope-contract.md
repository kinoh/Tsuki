# Explicit Embedding Scope Contract

Updated: 2026-09-12T19:21:00+09:00
State: assigned after prior component ownership release.
Role/model/owner: independent Terra worker `tsuki-component-lab`, `gpt-5.6-terra`, Herdr `w4:p7`.
Reports to: main Astra `w4:p2`; no further delegation or Git mutations.
Repository: `/home/kino/src/tsuki`, shared `main`; brief: [../brief.md](../brief.md).

## Concrete integration defect

Main review found that the new default
`ConceptGraphActivationReader::concept_search_multimodal_with_scope` silently ignores the
supplied accounting capability and calls an unscoped method. The production implementation
overrides it, but another implementation can bypass the declared request budget/observations.
This also introduced a compatibility wrapper contrary to the repository's breaking-by-default
policy. Do not merely document or suppress the gap.

## Bounded correction and exclusive paths

- Replace the dual graph trait methods with one required `concept_search_multimodal` accepting
  the explicit optional scope argument. Every implementation must handle it explicitly; no
  default body may drop a supplied scope.
- Update concrete forwarding, caller and test doubles; preserve recorded paid-call semantics.
- Own only `core/src/activation_concept_graph.rs`,
  `core/src/application/concept_retrieval_service.rs`,
  `core/src/application/concept_activation_service.rs` (affected test implementation), and this
  record. Existing uncommitted changes in the first two files are handed back only for this fix.
- Do not edit thought-process, execution-service, Gemini, server, CLI, UI, docs/API or status.
- Verify forwarding with a scope-aware double and run focused retrieval/activation tests offline
  using the established `/tmp` Cargo roots. No live provider/graph/server, ignored paths, process
  stops, staging or commits. Use apply_patch and scoped formatting.
- Use actual `date --iso-8601=seconds` timestamps in this record; prior worker log times running
  ahead of the actual clock are not reliable timing evidence.

Report exact checks and release these paths to main when complete.

## Execution Log

- 2026-09-12T19:20:37+09:00 — Confirmed Terra worker role/model, the bounded re-acquisition, and main Astra `w4:p2` as the direct handoff target. Reconciled shared `main` at `f2b6e4c`: the old default `concept_search_multimodal_with_scope` is present and silently calls the unscoped trait method, exactly matching the reported defect. The only permitted code changes will be in `activation_concept_graph.rs`, `concept_retrieval_service.rs`, and `concept_activation_service.rs`; existing uncommitted edits in the first two are preserved and corrected in place. Next consequential operation: replace both trait methods with a single required `concept_search_multimodal(input, limit, embedding_scope)` signature, update all three local implementations/doubles and the retrieval caller, then run scoped Rustfmt/diff and focused offline retrieval/activation tests using the task `/tmp` Cargo roots. No live graph/provider/server/process, staging, or commit is authorized.
