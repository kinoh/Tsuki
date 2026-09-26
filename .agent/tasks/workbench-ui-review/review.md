# Review outcome

Retrieved on 2026-09-27 from `opus-ui-review` (`w4:pB`). Claude Opus 5.5 reported successfully reading the revised image and inspecting the spec, OpenAPI, fixtures, and relevant implementation. The reviewer is idle. No implementation or live tests were performed.

## Actionable findings

1. The execution button and scope selector do not make the actual execution boundary clear. Current experiment routes execute individual components; the image leaves initial execution and any broader scope undefined.
2. The selected historical run (#03), editable new input, and historical result appear as one state. Editing input can leave an unrelated old result beside it without marking that mismatch. Separate saved observations from draft inputs, identify the source run, and explicitly mark results belonging to earlier input.
3. Decision input has no visible contributor-output editor, incomplete available-action fields, and no clear recalled-history field. Required input must be constructible from this screen; a text box and action-name chips do not demonstrate this. See `api-specs/openapi.yaml:1056` and referenced `DecisionContext` schemas.
4. The DAG omits direct Cognition-to-Decision and Cognition-to-Action data dependencies. Contributor instances should reflect actual configured modules rather than a fixed invented set. The director verified the missing data dependencies in `core/src/application/thought_process_service.rs:916` and `:997`.
5. Node selection and recorded execution status need separate encodings. Distinguish excluded nodes, incomplete observations, completed calls, failures, and budget stops. A persisted `started` observation does not prove a live running process.
6. Decision/Contributor LLM settings need separate adapter-invocation and paid-provider-request limits, plus the actual model identity. Unknown usage must remain unknown. The director verified the two limits in `api-specs/openapi.yaml:1257` and `:1272`.
7. Result design needs zero/multiple actions, action payloads, failure and budget-stop states, per-provider-call details, and memory observations/changes. The displayed success case does not establish those interactions.
8. History rows need meaningful component/status information. Case persistence is a new proposed concept, not an existing API contract. Environment labels and effect boundaries need clearer wording.

## Retain

The reviewer supports history on the left, a DAG above, and node-specific input/results below; selecting a node to inspect it; a prominent execution control; and LLM/fixture modes and detailed result tabs.

## Director assessment and limits

- The reviewer inferred a user requirement to run the entire process initially. The user explicitly requires initial verification and modified experiments to start in the Workbench, but has not specified all detailed execution semantics. Do not present this inference as an exact user quote or resolved requirement.
- Existing API limitations identify implementation gaps; they are not automatically constraints on the desired redesign. The reviewer's suggestion to restrict the design to single-component execution is conditional, not accepted product direction.
- Input provenance must be accurate, but exposing raw origin enums, every schema field, and both low-level controls prominently is not automatically good UX. The design may translate clear user actions into complete typed inputs; no implicit runtime fallback is authorized by that observation.
- Static imagery cannot establish what collapsed sections, inactive modes, or other node views contain. Treat those as missing design evidence rather than proven missing implementation.
- No new image or application change was authorized as part of collecting this review.
