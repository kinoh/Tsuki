# Runtime infrastructure

Compose runs the Node.js service and `grafana-mcp`, a separate MCP server that alone holds the Grafana read token. HTTP input and server-sent events share the same authenticated origin. The container owns its timer and writes the conversation state to a dedicated named volume so that disconnecting the browser or replacing the container preserves the conversation.

CI validates the runtime, builds the images and sends them to the host over SSH. The host never builds, so compilation cannot take memory from the running services. CI checks authenticated service health after replacement. See the [production runbook](../runbook/production-runbook.md).

The runtime owns a read-only browser tool. It resolves each HTTPS destination and pins the connection to a public IP address. Chromium renders the returned document offline with page scripts disabled. The runtime records a completed reading in working memory and returns it to the response model during the same activity.

The read-only host mount supplies personality and identity at each startup. The runtime reads the seed state when initializing an empty volume. Subsequent startups restore memory, desires and arousal from the volume. The build context includes only application files. CI runs server tests with a synthetic seed.
