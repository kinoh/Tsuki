# Assignment: visual and interaction review

## Role and purpose

You are an independent review worker reporting directly to the user-facing Astra director in Herdr pane `w4:p2`. Model required by the user: Claude Opus 5.5 (`claude-opus-5-5`); do not substitute another model. Read `../brief.md` for requirements and the exact image path. Read the image itself using your image-capable Read tool before evaluating it.

Review whether this concept supports a coherent self-contained Workbench workflow and whether the DAG is genuinely useful navigation and inspection. Evaluate first-time input creation, initial execution, reruns, component versus whole-process scope, provenance, history selection versus current edits, node states, branching/convergence, results, and visual hierarchy. Check typed input requirements against the spec instead of assuming a plain text field is sufficient for every component.

## Boundaries

- Read-only review; no source, documents, image, configuration, Git, or process modifications. Director owns all task record updates.
- Do not start tests, servers, provider calls, external messages, or other agents. Do not stop existing processes.
- Do not read secrets or ignored files. Only relevant non-ignored source/spec/fixtures and the explicitly supplied image.
- Do not inherit or resume conversation history. This brief is the relevant context.
- User communication: Japanese, call the user 主さま, self 僕, no honorific register.
- Read `/home/kino/.codex/skills/agent-coordination/SKILL.md` and its worker reference for coordination procedure; the explicit user model request and this read-only assignment override normal model and record-writing defaults.

## Deliverable and verification

Report in this session in Japanese: prioritized actionable findings, each with the concrete UI area, why it impedes the user's workflow or misrepresents a contract, and a specific correction. Include what should be retained and the top three changes for the next visual iteration. Do not replace the review with implementation or a long speculative redesign. Cite relevant source paths/lines when asserting contract mismatches. State explicitly whether the image was successfully inspected and any unresolved limitations. No initial report file is requested.

No dependencies on other workers. Escalate ambiguity or scope changes directly to Astra rather than broadening the task.

## Execution state

Completed in `opus-ui-review`, Herdr pane `w4:pB`, explicit Opus 5.5 confirmed by terminal banner. Director retrieved the complete report and recorded findings and assessment in `../review.md`. Reviewer confirmed image inspection and read-only source checks. No implementation or live tests. Session remains idle for follow-up.
