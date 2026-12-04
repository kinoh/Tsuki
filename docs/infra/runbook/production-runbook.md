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
jq '. + {host:"0.0.0.0", port:4310, seedDir:"/run/tsuki/seed", dataDir:"/data", pushServiceAccountFile:"/run/secrets/fcm_service_account"}' config.example.json |
  sudo install -m 0600 -o 1000 -g 1000 /dev/stdin /etc/tsuki/config/config.json
```

起動設定は不足や不正な値があると起動を止める。作業記憶・トレース・ログ・通知の設定（`workingMemoryChars`、`recall`、`traceLimit`、`traceRetentionDays`、`logRetentionDays`、`pushServiceAccountFile`）を加える前の設定を使っている場合は、配備の前に一度次で補う。既にある値は変えない。

```sh
sudo jq --slurpfile defaults config.example.json \
  '($defaults[0] | {workingMemoryChars, recall, traceLimit, traceRetentionDays, logRetentionDays}) + {pushServiceAccountFile:"/run/secrets/fcm_service_account"} + .' \
  /etc/tsuki/config/config.json | sudo install -m 0600 -o 1000 -g 1000 /dev/stdin /etc/tsuki/config/config.json.new
sudo mv /etc/tsuki/config/config.json.new /etc/tsuki/config/config.json
```

各値の根拠は [現行ランタイムの記憶・保存・入出力](../../core/spec/realtime-runtime.md) を参照する。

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

初期 `state.json` の I には、`tools: ["recall"]` を持つ `means: "recall"` の I が必要。無ければ起動と `--check-seed` が止まる。作業記憶から外れた B を思い出す唯一の経路のため。保存済みの状態（version 4 以前）には、初期データにあって状態に無い recall の I を起動時に一度だけ加える。

Compose はこのディレクトリを `/run/tsuki/seed` に読み取り専用でマウントする。初期データの用意は初回に一度必要。通常の再起動では人格と名前の2ファイルを読み直し、BDI は運用ボリュームから復元する。初期 `state.json` が必要なのは初期化時と旧形式（version 1〜3）からの移行時。

## 配備

- Deploy はイメージのビルド後、同じサービス定義と実行ユーザーで `--check-seed` を実行し、起動時と同じ条件で必要なファイルを確認する。マウントまたは読み込みに失敗したらサービスの切り替え前に停止する。読み込みエラーの詳細は運用ボリュームの `/data/logs/` で確認する。
- GitHub Actions の Deploy が型チェックとテストを通したコミットを SSH 経由で Compose に配備し、コンテナ内の `GET /health` が 204 を返すまで待つ。
- GitHub Secrets に `OPENAI_API_KEY`、通知用の `FCM_SERVICE_ACCOUNT_JSON`、接続用の `SSH_PRIVATE_KEY`、`SERVER_HOST`、`SERVER_USER`、配備記録用の `GRAFANA_HOST`、`GRAFANA_TOKEN` を設定する。
- 画面で切り替えた「自発行動」は即時に反映され、配備先の `/etc/tsuki/config/config.json` に保存される。通常の再配備でも値を引き継ぐ。
- Compose の `data` ボリューム（ホスト上の名前は `tsuki_data`）に、状態・会話のジャーナル・長期記憶・トレース・ログ・画像・通知の端末を保存する。中身と保持期間は [現行ランタイムの記憶・保存・入出力](../../core/spec/realtime-runtime.md) を参照する。初回は非公開の初期データで開始し、次回はこのボリュームから復元する。旧サービスのボリュームは移行対象外。
- 旧「会話したい」の誘起・充足条件は、起動時に初期データと保存済み状態のどちらからも移行する。誘起条件が空で、充足条件が `counterpart` の「続きを返す」（0.1）と「話したかったことを十分にやり取りできた」（0.4）の2件に完全一致する D が対象。呼びかけを誘起条件に加え、小さい充足を自分の発話への返事に限定し、履歴・B・I・D の水準と数値を保持する。`desire_conditions_migrated` の `source`・`desireId`・変更前後の条件を確認する。`--check-seed` はメモリ上の移行だけを検証し、通常起動時の保存で運用状態に反映する。初期ファイルは書き換えない。移行後の状態は次回から再移行しない。

- ヘッドレス Chromium はビルド時にイメージへ組み込み、`tsuki` サービスの node ユーザーで必要なときだけ起動する。公開 HTTPS の資料を読むため、サーバーには DNS と外向き TCP 443 の接続が必要。調査の URL・結果・失敗の原因は内部イベントの tool 詳細で確認できる。

## 通知

- Firebase のサービスアカウント鍵（JSON）を GitHub Secrets の `FCM_SERVICE_ACCOUNT_JSON` に置く。Deploy がこれを Compose の secret として `/run/secrets/fcm_service_account` に渡し、起動設定の `pushServiceAccountFile` がそのパスを指す。
- Android アプリの `google-services.json` は GitHub Secrets の `FCM_GOOGLE_SERVICES_JSON` に置く。手順は [gui/README.md](../../../gui/README.md) を参照する。
- 起動ログの `push_enabled` で有効になったことを確かめる。送信の結果は `push_sent`・`push_failed`・`push_skipped`、端末の登録と削除は `push_token_registered`・`push_token_removed` で確認する。

## バックアップと復元

運用ボリューム（`data`）の全体を、全ファイルの SHA-256 の目録（`MANIFEST.sha256`）と作成時刻（`CREATED_AT`）付きの tar.gz にする。手元から実行するときは、配備と同じ `DOCKER_HOST` を設定し、リポジトリのルートで実行する。作業用のサービスは `compose.tools.yaml` にあり、`compose.yaml` と同じプロジェクトのボリュームを使う。バックアップの取得と一覧には Tsuki の鍵は要らない。

- Deploy は切り替えの前に `task backup:snapshot` を実行し、配備先の `backups` ボリュームにアーカイブを残す。新しい 10 件だけを残す。
- `task backup` は、その時点のアーカイブを手元の `./backup/`（`BACKUP_DIR` で変更できる）に取る。
- `task backup:list` で配備先に残ったアーカイブを一覧し、`task backup:fetch NAME=<ファイル名>` で手元に取る。
- `task restore FILE=<手元のアーカイブ>` は次の順で進み、途中で失敗したらそこで止まる。
  1. 現在のデータを `backup:snapshot` で残す。
  2. アーカイブを配備先の一時ボリューム（`restore`）に展開し、目録と照合する。目録に無いファイルや内容の違うファイルがあれば止まる。
  3. 本番と同じイメージ・起動設定・初期データで、展開したデータから `--check-seed` を通す。通らなければ止まる。ここまでは稼働中のサービスに触れない。
  4. サービスを止め、運用ボリュームの中身を照合済みのデータで置き換えて起動し、`/health` が通るまで待つ。
- 4 の途中で失敗した場合、サービスは止まったままになる。1 で残したアーカイブを `task backup:fetch` で取り、`task restore` をやり直す。
- `task restore` はサービスを作り直すため、Deploy と同じ `OPENAI_API_KEY` と `FCM_SERVICE_ACCOUNT_JSON` を環境に設定してから実行する。
