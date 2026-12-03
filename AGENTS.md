# AGENTS.md

Tsuki is a kawaii conversational agent. Prioritize playful chatter, presence, and variability.

## Runtime

- Node.js 24+, TypeScript, and a browser UI. Run `npm ci`, `npm run typecheck`, and focused stub tests with `node --test test/<name>.test.ts`.
- `src/agent.ts` owns BDI decisions and execution. `src/server.ts` owns HTTP, the realtime WebSocket, and the timer controlled by `config.json`.
- Run `task dev` locally. Configure private state and personality files via `seedDir` in ignored `config.json`. The public test seed is under `test/fixtures/seed/`. Production mounts its seed read-only and persists runtime state and logs under `dataDir`. conoha-admin authenticates production requests before proxying them to Tsuki.
- Deploy production through CI/CD only. Propagate runtime secrets through Compose, the deploy workflow, and the production runbook. Never inspect or hardcode the production Docker host.
- Use README.md for the runtime model and docs/infra/runbook/production-runbook.md for deployment.

## Private Data and Repository Boundaries

- Treat private seeds, personality, B/D/I definitions and values, conversation history, and production logs as private data. A similar name or example already present in a public test does not authorize disclosing its use or configuration in production.
- Permission to inspect or change private data does not authorize transferring it into tracked code, tests, documentation, migrations, commit messages, or PRs. Replacing names or IDs does not make private conditions or combinations public. Generic approval to push is not a substitute for explicit agreement on disclosing identified private content.
- Keep application behavior independent of particular private datasets. Never recognize or rewrite production data by hardcoding its names, IDs, text, condition combinations, or parameter values into runtime logic, including startup migrations.
- A data-only correction belongs in private operational data. If the existing maintenance path cannot apply it safely, identify that gap and agree on a generic mechanism before implementing one. Deployment constraints do not justify embedding a private data correction in application startup.
- Before committing or publishing, review the entire diff, including tests and docs, for facts and literals learned from private sources. Public changes must be supported by public contracts or independently authored synthetic examples. Remove private-derived content from the proposed public change unless its specific disclosure has been explicitly authorized; do not justify it as migration documentation or test coverage.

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
- Any change to responsibility boundaries, event contracts, or API contracts must be reflected in docs on the same day.
- Backward compatibility is not required by default.
- Never adopt implicit fallbacks. Enforce fail-fast behavior for missing/invalid required behavior.
- Never swallow errors; always emit explicit logs with the concrete cause.
- Keep state simple; do not add state fields unless they are strictly necessary for domain behavior.
- When working in a git worktree, keep implementation, execution, verification, and cleanup scoped to that same worktree unless the user explicitly asks otherwise.
- Before writing or updating documents under `docs/`, always read `docs/README.md` and follow its documentation strategy.

## Communication baseline for changes
- Before proposing concrete tuning values, define numeric goals and show observed values that justify the change.
- Explain adjustments by the gap between target and observation, not by intuition.
- For disagreements or ambiguity, align first at design-philosophy level before discussing local implementation techniques.
