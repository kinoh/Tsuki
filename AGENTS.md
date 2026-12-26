# AGENTS.md

Tsuki is a kawaii conversational agent. Prioritize playful chatter, presence, and variability.

## Runtime

- Node.js 24+, TypeScript, and a browser UI. Run `npm ci`, `npm run typecheck`, and focused stub tests with `node --test test/<name>.test.ts`.
- `src/agent.ts` owns arousal, desire appraisal, and action execution. `src/server.ts` owns HTTP, the realtime WebSocket, and the timers controlled by `config.json`.
- Run `task dev` locally. Configure private state and personality files via `seedDir` in ignored `config.json`. The public test seed is under `test/fixtures/seed/`. Production mounts its seed read-only and persists runtime state and logs under `dataDir`. conoha-admin authenticates production requests before proxying them to Tsuki.
- Deploy production through CI/CD only. Propagate runtime secrets through Compose and the deploy workflow. Never expose the production host's address or other identifying details in code, documentation, logs, or any other public output. Investigating the production host directly is allowed.
- Never incorporate private data into public code or documentation.

## Architecture Principles
- Always prioritize responsibility separation.
- Never introduce an event unless both of the following are explicit:
  - the domain the event is provided to
  - the module that owns responsibility for producing and maintaining it
- API contracts and event contracts are different by nature:
  - APIs are one-to-one contracts with clients
  - events are inter-module contracts for domain communication
  - do not force API naming or shape to mirror event naming mechanically
- Keep external input contracts minimal:
  - do not add optional/manual hint fields unless they are required by the operational model
- Record the reasons for changes to responsibility boundaries, event contracts or API contracts on the same day. Keep API contracts in `api-specs/`.
- Backward compatibility is not required by default.
- Never adopt implicit fallbacks. Enforce fail-fast behavior for missing/invalid required behavior.
- Never swallow errors; always emit explicit logs with the concrete cause.
- Keep state simple; do not add state fields unless they are strictly necessary for domain behavior.
- When working in a git worktree, keep implementation, execution, verification, and cleanup scoped to that same worktree unless the user explicitly asks otherwise.
- Keep decision, research and migration records directly in `docs/YYYY-MM-DD-<topic>.md`. When a decision changes, add a new dated record and preserve the original.

## Communication baseline for changes
- Before proposing concrete tuning values, define numeric goals and show observed values that justify the change.
- Explain adjustments by the gap between target and observation, not by intuition.
- For disagreements or ambiguity, align first at design-philosophy level before discussing local implementation techniques.
