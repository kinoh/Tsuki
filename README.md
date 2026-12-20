## Tsuki: Kawaii chat agent

### Features

- **Conversation**: Chat and spontaneous speech guided by beliefs, desires, and low or high arousal
- **Web Research**: Read public web pages during conversations
- **MCP servers**: Read the resources you choose, and react when they change
- **Memory**: Keep recent beliefs in working memory and recall older ones by searching for them
- **Images**: Look at images shown in the conversation
- **Notifications**: Notify the Android app of speech while no screen is watching
- **GUI Client**: Browser and Tauri apps for desktop and Android

### Quick Start

Requires Node.js 24+ and `OPENAI_API_KEY` in a local `.env` file.

```bash
# Install dependencies
npm ci
npx --no-install playwright-core install --with-deps --only-shell chromium
cp -n config.example.json config.json
```

Set `seedDir` in `config.json` to your initial data directory, or `test/fixtures/seed` to try the app with fictional data. Set `dataDir` to a directory to persist state.

```bash
# Start the backend (http://127.0.0.1:4310/)
task dev

# Start the desktop client (requires Rust and Tauri system dependencies, see gui/README.md)
cd gui/app
npm ci
npm run dev
```

High arousal delivers a heartbeat to the response model every `heartbeatIntervalSeconds` (60 seconds in the example configuration). The response model can read a page, follow its links, and reply in the same activity. It can wait for feedback or end the activity and return to low arousal.

### Try a different reply

Choose **返答を試す** on a reply in the chat, or open `/playground` to pick a past reply. The original generation must still be available. You can also open completed generations under **内部**. Edit the structured fields on the left and review the instructions and serialized input in the center. Choose an available model from GPT-6.3 Astra, GPT-6.2 Sol, GPT-6.1 Terra and GPT-6 Luna and set the reasoning effort below, review **差分**, then choose **生成する**. Each run makes a billable model request and shows the result on the right. The chosen action is displayed without executing it or updating the conversation. Closing or reloading the page discards the trials.

### Connect an MCP server

Open **MCP サーバー** on the settings page (`/`), enter a name and a Streamable HTTP URL, then choose **接続**. For each resource, choose whether Tsuki can read it (**ツキに見せる**) and how often to check it for changes (**変化を知らせる**). Each detected change makes billable model requests. Changes are not checked while **自発行動** is off.

### Architecture

- **Backend** (`src/`): TypeScript agent runtime and HTTP/WebSocket server
- **Grafana MCP server** (`grafana-mcp/`): Rust service that reads Grafana dashboards and alerts
- **GUI Client** (`public/gui/`, `gui/`): Browser UI, Tauri desktop and Android apps
- **Deployment**: Docker Compose behind conoha-admin authentication

### Documentation

- **[AGENTS.md](AGENTS.md)**: Development guidelines
- **[docs/README.md](docs/README.md)**: Documentation strategy and historical design documents
- **[Runtime memory, storage and I/O](docs/core/spec/realtime-runtime.md)**: Working memory, recall, persistence layout, images and notifications
- **[api-specs/](api-specs/)**: AsyncAPI and OpenAPI contracts with the JSON Schemas the server validates against
- **[gui/README.md](gui/README.md)**: Desktop and Android setup
- **[Production runbook](docs/infra/runbook/production-runbook.md)**: Production setup and deployment
