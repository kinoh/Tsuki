# Tsuki

つきは会話と自発発話を行うエージェント。

## 起動

Node.js 24 以上を用意し、ローカルの `.env` に `OPENAI_API_KEY` を置く。

```sh
npm ci
npx --no-install playwright-core install --with-deps --only-shell chromium
cp -n config.example.json config.json
```

`config.json` の `seedDir` に自分の初期データのディレクトリを指定する。架空データで試す場合は `test/fixtures/seed` を使う。状態を保存して使う場合は `dataDir` に保存先を指定する。

```sh
task dev
```

ブラウザで <http://127.0.0.1:4310/> を開く。会話画面は <http://127.0.0.1:4310/gui>。

- [デスクトップ・Android の起動とビルド](gui/README.md)
- [本番運用手順](docs/infra/runbook/production-runbook.md)
- [ドキュメントの方針](docs/README.md)
