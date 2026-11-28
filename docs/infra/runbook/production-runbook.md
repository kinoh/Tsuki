# Tsuki の本番運用

本番は単一ユーザー向け。既存の HTTPS 入口からホストの 2953 番へ転送する。アプリは画面、SSE、操作 API、ヘルスチェックに同じ Basic 認証を要求する。ユーザー名は `tsuki`。

## 初回の配備前に初期データを置く

配備先ホストの `/srv/tsuki/seed` に `personality.md` と version 2 の `state.json` を置く。SSH/SFTP で所有者だけが読める作業用ディレクトリに転送し、そのディレクトリで次を実行する。コンテナの `node` ユーザーの UID・GID は 1000。

```sh
sudo install -d -m 0700 -o 1000 -g 1000 /srv/tsuki/seed
sudo install -m 0400 -o 1000 -g 1000 personality.md state.json /srv/tsuki/seed/
```

Compose はこのディレクトリを `/run/tsuki/seed` に読み取り専用でマウントする。初期データの用意は初回に一度必要。以降も人格ファイルと初期データは起動時に使う。

## 配備

- Deploy はイメージのビルド後、同じサービス定義と実行ユーザーで `--check-seed` を実行する。マウントまたは読み込みに失敗したらサービスの切り替え前に停止する。読み込みエラーの詳細は運用ボリュームの `/data/logs/` で確認する。
- GitHub Actions の Deploy が型チェックとテストを通したコミットを SSH 経由で Compose に配備し、認証付き `GET /health` が 204 を返すまで待つ。
- GitHub Secrets に `OPENAI_API_KEY`、`ADMIN_AUTH_PASSWORD`、接続用の `SSH_PRIVATE_KEY`、`SERVER_HOST`、`SERVER_USER`、配備記録用の `GRAFANA_HOST`、`GRAFANA_TOKEN` を設定する。
- 自発行動はリポジトリの `config.json` の `mode` に `active` または `passive` を指定し、再配備して反映する。起動ログの `listening.mode` と画面の「自発行動」で確認できる。
- Compose の `realtime-data` ボリュームに `/data/state.json` と `/data/logs/` を保存する。初回は非公開の初期データで開始し、次回はこのボリュームから復元する。旧サービスのボリュームは移行対象外。

- ヘッドレス Chromium はビルド時にイメージへ組み込み、`realtime` の node ユーザーで必要なときだけ起動する。公開 HTTPS の資料を読むため、サーバーには DNS と外向き TCP 443 の接続が必要。調査の URL・結果・失敗の原因は内部イベントの tool 詳細で確認できる。
