## Tsuki: Kawaii chat agent

### Features

- **Conversation**: Chat and spontaneous speech driven by beliefs, desires, and intentions
- **Web Research**: Read public web pages during conversations
- **GUI Client**: Browser, Tauri desktop, and Android apps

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
cd gui/desktop
npm ci
npm run dev
```

### Architecture

- **Backend** (`src/`): TypeScript agent runtime and HTTP/WebSocket server
- **GUI Client** (`public/gui/`, `gui/`): Browser UI, Tauri desktop, and native Android app
- **Deployment**: Docker Compose behind conoha-admin authentication

### Documentation

- **[AGENTS.md](AGENTS.md)**: Development guidelines
- **[docs/README.md](docs/README.md)**: Documentation strategy and historical design documents
- **[gui/README.md](gui/README.md)**: Desktop and Android setup
- **[Production runbook](docs/infra/runbook/production-runbook.md)**: Production setup and deployment
