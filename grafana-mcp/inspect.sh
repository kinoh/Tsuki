#!/usr/bin/env bash
# MCP Inspector で、実際の Grafana につないだ grafana-mcp を開く。Ctrl+C で両方止まる。
# 使い方: ./inspect.sh <Grafana の URL>
set -euo pipefail
cd "$(dirname "$0")"

url=${1:?Grafana の URL を渡す}
address=127.0.0.1:18765
# トークンは保存せず、サーバーのプロセスにだけ渡す
read -rsp "$url の閲覧用トークン: " token
echo
status=$(curl -s -m 20 -o /dev/null -w '%{http_code}' -H @- "$url/api/search?limit=1" <<<"Authorization: Bearer $token")
if [ "$status" != 200 ]; then
  echo "このトークンでは Grafana を読めない（HTTP $status）" >&2
  exit 1
fi

cargo build --release --quiet
GRAFANA_URL=$url GRAFANA_READ_TOKEN=$token TZ=Asia/Tokyo MCP_LISTEN_ADDRESS=$address target/release/grafana-mcp &
server=$!
unset token
trap 'kill $server 2>/dev/null' EXIT
sleep 1
kill -0 $server
MCP_INSPECTOR_SECRET_STORE=memory npx --yes @modelcontextprotocol/inspector@2.20.0 --server-url "http://$address/mcp" --transport http
