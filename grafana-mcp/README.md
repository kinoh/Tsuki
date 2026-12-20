# grafana-mcp

Grafana のダッシュボードとアラートを読む MCP サーバー。ダッシュボードは、全パネルの値を 1 回の呼び出しで、画面に近い形の短い文章にして返す。

聞かれたときに今の値を読むだけで、書き込み、定期確認、通知はしない。

## 提供するもの

| 種類 | 名前 | 内容 |
|---|---|---|
| リソース | `grafana://dashboards/{uid}` | ダッシュボードの既定の期間の値 |
| リソース | `grafana://alerts/{uid}` | アラートルールの今の状態 |
| ツール | `read_dashboard(uri, from?, to?)` | 期間を指定してダッシュボードを読む |

トークンで見えるものはすべて一覧に出る。どれを使わせるかは、つなぐ側で選ぶ。

## 読み方

- クエリは Grafana の `/api/ds/query` に任せる。変数、期間、パネル独自の期間、単位、値の読み替え、列の変換（`extractFields`・`convertFieldType`・`organize`）は、ダッシュボードの定義に合わせる。
- 期間は 100 点ほどに分けて読む。状態の帯（state-timeline）だけは 1440 点まで細かくする。
- 1 つの表は 60 行まで。時系列は新しいほうを残し、省いた行数を書く。
- 一部のパネルが失敗しても、ほかのパネルの値は返す。
- 変数の「すべて」（`allValue` なし）、`timeShift`、ライブラリパネルには対応していない。該当するパネルに理由を出す。

## 設定

| 環境変数 | 内容 |
|---|---|
| `GRAFANA_URL` | Grafana の URL |
| `GRAFANA_READ_TOKEN` | Viewer ロールのサービスアカウントのトークン |
| `TZ` | ダッシュボードの時間帯が「ブラウザー」のときに使う時間帯 |
| `MCP_LISTEN_ADDRESS` | 待ち受けるアドレス。パスは `/mcp`（Streamable HTTP） |

MCP の接続には認証が無い。信頼できるネットワークの中だけで待ち受ける。

## 開発

```sh
cargo test
GRAFANA_URL=http://127.0.0.1:3000 GRAFANA_READ_TOKEN=... TZ=Asia/Tokyo MCP_LISTEN_ADDRESS=127.0.0.1:8000 cargo run
```

MCP Inspector で実際の Grafana の値を見るときは `./inspect.sh <Grafana の URL>`。トークンは起動時に入力し、保存しない。
