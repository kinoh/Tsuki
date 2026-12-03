# Tsuki の本番運用

本番の入口は `https://TSUKI_HOST/`。conoha-admin の HTTPS プロキシが Authelia で `kino` のセッションを確認し、`tsuki_default` ネットワークの `tsuki:4310` に転送する。Tsuki はホストにポートを公開しない。

## 初回の配備順

1. 配備先に以下の設定と初期データを用意する。
2. conoha-admin の認証付き構成（`compose.auth.yml`）を先に反映する。未ログインのブラウザで Tsuki を開くと `AUTH_HOST` に転送され、同一 Origin からの `/ws` の Upgrade は未ログインなら 401、ログイン後は 101 を返す。切り替え中は新しいコンテナが起動するまでログイン後の転送先が一時的に利用できない。
3. Tsuki の Deploy ワークフローを実行する。配備後にログインして画面の「自発行動」を操作し、別タブにも反映されることを確認する。

## サーバー設定

配備先で初回に一度、`config.example.json` から起動設定を作る。UI からの更新は同じディレクトリ内でファイルを置き換えるため、コンテナの UID 1000 にディレクトリの書き込み権限が必要。

```sh
sudo install -d -m 0700 -o 1000 -g 1000 /etc/tsuki/config
jq '. + {host:"0.0.0.0", port:4310, seedDir:"/run/tsuki/seed", dataDir:"/data"}' config.example.json |
  sudo install -m 0600 -o 1000 -g 1000 /dev/stdin /etc/tsuki/config/config.json
```

## 初回の配備前に初期データを置く

配備先ホストの `/srv/tsuki/seed` に `personality.md`、`identity.json`、初期 B・D・I の `state.json`（version 2）を置く。名前が旧 seed の `state.json` に入っている場合は、転送前に非公開ディレクトリで次のコマンドを一度実行する。

```sh
(umask 077; set -C; jq -e '{subject, counterpart} | select(all(.[]; type == "string" and length > 0))' state.json > identity.json)
```

SSH/SFTP で所有者だけが読める作業用ディレクトリに転送し、そのディレクトリで次を実行する。コンテナの `node` ユーザーの UID・GID は 1000。

```sh
sudo install -d -m 0700 -o 1000 -g 1000 /srv/tsuki/seed
sudo install -m 0400 -o 1000 -g 1000 personality.md identity.json state.json /srv/tsuki/seed/
```

Compose はこのディレクトリを `/run/tsuki/seed` に読み取り専用でマウントする。初期データの用意は初回に一度必要。通常の再起動では人格と名前の2ファイルを読み直し、BDI は運用ボリュームから復元する。初期 `state.json` が必要なのは初期化時と旧形式（version 1〜3）からの移行時。

## 配備

- Deploy はイメージのビルド後、同じサービス定義と実行ユーザーで `--check-seed` を実行し、起動時と同じ条件で必要なファイルを確認する。マウントまたは読み込みに失敗したらサービスの切り替え前に停止する。読み込みエラーの詳細は運用ボリュームの `/data/logs/` で確認する。
- GitHub Actions の Deploy が型チェックとテストを通したコミットを SSH 経由で Compose に配備し、コンテナ内の `GET /health` が 204 を返すまで待つ。
- GitHub Secrets に `OPENAI_API_KEY`、接続用の `SSH_PRIVATE_KEY`、`SERVER_HOST`、`SERVER_USER`、配備記録用の `GRAFANA_HOST`、`GRAFANA_TOKEN` を設定する。
- 画面で切り替えた「自発行動」は即時に反映され、配備先の `/etc/tsuki/config/config.json` に保存される。通常の再配備でも値を引き継ぐ。
- Compose の `data` ボリューム（ホスト上の名前は `tsuki_data`）に `/data/state.json` と `/data/logs/` を保存する。初回は非公開の初期データで開始し、次回はこのボリュームから復元する。旧サービスのボリュームは移行対象外。
- 旧「会話したい」の誘起・充足条件は、起動時に初期データと保存済み状態のどちらからも移行する。誘起条件が空で、充足条件が `counterpart` の「続きを返す」（0.1）と「話したかったことを十分にやり取りできた」（0.4）の2件に完全一致する D が対象。呼びかけを誘起条件に加え、小さい充足を自分の発話への返事に限定し、履歴・B・I・D の水準と数値を保持する。`desire_conditions_migrated` の `source`・`desireId`・変更前後の条件を確認する。`--check-seed` はメモリ上の移行だけを検証し、通常起動時の保存で運用状態に反映する。初期ファイルは書き換えない。移行後の状態は次回から再移行しない。

- ヘッドレス Chromium はビルド時にイメージへ組み込み、`tsuki` サービスの node ユーザーで必要なときだけ起動する。公開 HTTPS の資料を読むため、サーバーには DNS と外向き TCP 443 の接続が必要。調査の URL・結果・失敗の原因は内部イベントの tool 詳細で確認できる。
