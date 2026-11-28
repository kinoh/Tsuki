# Runtime infrastructure

Compose runs one Node.js service. HTTP input and server-sent events share the same authenticated origin. The container owns its timer and writes the conversation state to a dedicated named volume so that disconnecting the browser or replacing the container preserves the conversation.

CI validates the runtime before deployment and checks authenticated service health after replacement. See the [production runbook](../runbook/production-runbook.md).

The runtime owns a read-only browser tool. It resolves each HTTPS destination and pins the connection to a public IP address. Chromium renders the returned document offline with page scripts disabled. A completed reading is an external observation for the agent's existing decision loop.

The deployment host supplies private seed files through a read-only bind mount. The build context includes only application files. CI runs server tests with a synthetic seed.
