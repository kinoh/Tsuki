# Revised image re-review

Completed and collected on 2026-09-27. Same Claude Opus 5.5 session, `opus-ui-review` / `w4:pB`, directly inspected `exec-24e6a9cb-8764-4a2b-99f1-1f91ecac45a3.png`. Error/abnormal states were excluded as requested. No implementation or live tests.

## Verdict

The reviewer considers the visual direction coherent enough to proceed without restructuring. Initial whole-process execution, node execution, read-only historical observations, upstream inputs, direct DAG dependencies, selection/status separation, and history labels are substantially clearer. Collapsed configuration and other unpictured states remain unassessed, not failed.

## Remaining changes

1. Separate whole-run editing from node-input editing. The run-header edit button does not tell whether it loads the primary input into the top composer or edits selected Decision input. Provide explicitly scoped actions and mark draft provenance.
2. Correct the user_reply payload presentation. `target` is the focus target, not the recipient. Show operation, motive, target, and aim with accurate labels, retaining meaningful enum values. The director independently checked `docs/core/spec/thought-process-model.md:192` and `:248`.
3. Make node replay explicitly create a new isolated observation using saved input/settings. Suggested label: same-input Decision rerun; preserve the original run and do not imply downstream Action execution.

Secondary suggestions: add contributor source IDs consistently with Cognition; summarize actual model and paid-request allowance in collapsed settings; show derived-from history links.

## Director assessment

Accept the three main issues as concrete UI refinements. This review does not prove complete typed-input coverage or establish that example contributor identifiers match every environment. Labels may stay concise rather than expanding every explanatory phrase into a button.

Whole-process contract work remains separate from visual approval: explicit history/memory source, shared paid-request allowance, and external-effect boundaries need definition before implementation. The reviewer's proposed live reply generation without sending is a recommendation, not approved scope or existing capability.

Next image, if requested: clarify two edit entry points, accurately display four intent fields, and name selected-node replay unambiguously. No further image or code changes made during this review.
