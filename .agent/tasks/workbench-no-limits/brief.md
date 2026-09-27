# Remove workbench call limits

User requirement (2026-09-27): "上限設定は必要ない" after rejecting the rationale for paid-request caps in the finite workbench execution graph. Authorized continuation of implemented workbench. Remove imposed call-limit configuration end to end, rather than hiding it or choosing an implicit large default. Keep actual call/usage/error observations. Preserve isolation, snapshot cognition, action sequencing, no tool loop. No changes to unrelated runtime policies or deployments.

Director decision: remove both paid_provider_request_limit and adapter_invocation_limit from full/component experiment configuration. Retain adapter_invocations as {consumed} only; remove provider_request_budget from experiment result envelopes and remove experiment-only budget failure/state variants. Generic execution-store status compatibility is out of scope unless strictly required. No backwards compatibility layer.

Constraints: Japanese casual communication with user. Commit changes without amendments; serialize Git mutations. Do not operate ignored files or secrets, stop existing processes, create port conflicts, or make paid verification calls. No system Python installs. Backend API remains 404 on current local old process; do not restart it.

Completion: no limit requirement in workbench UI/HTTP/standalone shared experiment execution, clear contracts/docs, usage preserved, targeted Rust/Web/API tests pass, browser smoke with fixtures. Backend worker owns Rust and Rust fixtures; director owns HTML/Web tests/OpenAPI/docs and integration. No cross-editing.
