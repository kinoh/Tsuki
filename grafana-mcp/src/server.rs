//! MCP のリソースとツール。ダッシュボードとアラートの今の値を、聞かれたときに読んで返す。

use anyhow::{Context, Result, bail};
use chrono::Utc;
use chrono_tz::Tz;
use futures::{StreamExt, stream};
use rmcp::{
    ErrorData, RoleServer, ServerHandler,
    handler::server::wrapper::Parameters,
    model::{
        Implementation, ListResourcesResult, PaginatedRequestParams, ReadResourceRequestParams, ReadResourceResponse,
        ReadResourceResult, Resource, ResourceContents, ServerCapabilities, ServerConfig,
    },
    schemars,
    service::RequestContext,
    tool, tool_handler, tool_router,
};
use serde_json::Value;

use crate::{grafana::{Alert, Grafana}, panel, render, timerange::TimeRange};

const DASHBOARDS: &str = "grafana://dashboards/";
const ALERTS: &str = "grafana://alerts/";
/// 1 つのダッシュボードのために、Grafana へ同時に送る問い合わせの数
const CONCURRENT_PANELS: usize = 4;

#[derive(Clone)]
pub struct GrafanaServer {
    grafana: Grafana,
    /// 時間帯を「ブラウザーに合わせる」にしたダッシュボードで使う
    timezone: Tz,
}

#[derive(serde::Deserialize, schemars::JsonSchema)]
pub struct ReadDashboard {
    /// ダッシュボードのリソース URI（grafana://dashboards/…）
    uri: String,
    /// 期間の始まり。now-7d、now/d、2026-12-20、2026-12-20 09:00 など。省略するとダッシュボードの既定の期間
    from: Option<String>,
    /// 期間の終わり。書き方は from と同じ。省略すると、from があれば今、無ければダッシュボードの既定
    to: Option<String>,
}

#[tool_router]
impl GrafanaServer {
    pub fn new(grafana: Grafana, timezone: Tz) -> Self {
        Self { grafana, timezone }
    }

    /// ダッシュボードの全パネルの値を、指定した期間についてまとめて読む。
    #[tool(annotations(read_only_hint = true))]
    async fn read_dashboard(&self, Parameters(args): Parameters<ReadDashboard>) -> Result<String, String> {
        let result = match args.uri.strip_prefix(DASHBOARDS) {
            Some(uid) if !uid.is_empty() => self.dashboard(uid, args.from.as_deref(), args.to.as_deref()).await,
            _ => Err(anyhow::anyhow!("uri は {DASHBOARDS}… の形にする")),
        };
        result.map_err(|error| {
            tracing::error!(uri = args.uri, from = args.from, to = args.to, error = format!("{error:#}"), "read_dashboard_failed");
            format!("{error:#}")
        })
    }

    async fn dashboard(&self, uid: &str, from: Option<&str>, to: Option<&str>) -> Result<String> {
        let dashboard = self.grafana.dashboard(uid).await?;
        let timezone = match dashboard["timezone"].as_str() {
            None | Some("" | "browser") => self.timezone,
            Some("utc") => Tz::UTC,
            Some(name) => name.parse().map_err(|_| anyhow::anyhow!("ダッシュボードの時間帯 {name} を扱えない"))?,
        };
        let default = &dashboard["time"];
        let default_range = from.is_none() && to.is_none();
        let to = to.or(if from.is_some() { Some("now") } else { None }).or(default["to"].as_str()).context("to が無い")?;
        let from = from.or(default["from"].as_str()).context("from が無い")?;
        let range = TimeRange::parse(from, to, Utc::now(), timezone)?;
        let mut variables = panel::Variables::from_dashboard(&dashboard);
        for (name, query) in variables.unresolved(&dashboard) {
            let results = self.grafana.query(&[query], range.from.timestamp_millis(), range.to.timestamp_millis()).await
                .with_context(|| format!("変数 {name} の候補を読めない"))?;
            variables.resolve(name, &results);
        }
        let panels = panel::panels(&dashboard);
        let reads: Vec<_> = panels.iter().copied().map(|panel| self.panel(panel, &variables, &range, timezone)).collect();
        let sections: Vec<(String, usize)> = stream::iter(reads).buffered(CONCURRENT_PANELS).collect().await;
        let failed = sections.iter().map(|(_, failed)| failed).sum::<usize>();
        // 既定の期間は「now-24h」のまま書く。時刻に直すと、値が変わらなくても読むたびに違う文章になる
        let period = if default_range { format!("{from} 〜 {to}") }
            else { format!("{} 〜 {}", render::format_time(range.from), render::format_time(range.to)) };
        let text = format!("# {}\n期間: {period}（{timezone}）\n\n{}", dashboard["title"].as_str().unwrap_or(uid),
            sections.into_iter().map(|(text, _)| text).collect::<Vec<_>>().join("\n"));
        tracing::info!(uid, from, to, panels = panels.len(), failed_panels = failed, chars = text.chars().count(), "dashboard_read");
        Ok(text)
    }

    /// 1 枚の失敗で、ほかのパネルまで読めなくしない
    async fn panel(&self, panel: &Value, variables: &panel::Variables, range: &TimeRange, timezone: Tz) -> (String, usize) {
        let heading = render::heading(panel);
        if panel["type"] == "text" {
            return (format!("{heading}{}\n", panel["options"]["content"].as_str().unwrap_or_default()), 0);
        }
        let result = async {
            if panel["libraryPanel"].is_object() && panel["targets"].is_null() { bail!("ライブラリパネルには対応していない"); }
            let range = &panel::time_range(panel, range)?;
            let queries = panel::queries(panel, variables, range)?;
            if queries.is_empty() { return Ok(Value::Null); }
            self.grafana.query(&queries, range.from.timestamp_millis(), range.to.timestamp_millis()).await
        }.await;
        match result {
            Ok(results) => {
                let errors: Vec<&str> = results.as_object().into_iter().flatten().filter_map(|(_, r)| r["error"].as_str()).collect();
                if !errors.is_empty() {
                    tracing::warn!(panel_id = panel["id"].as_i64(), title = panel["title"].as_str(), ?errors, "panel_query_failed");
                }
                (heading + &render::results(panel, &results, timezone), usize::from(!errors.is_empty()))
            }
            Err(error) => {
                tracing::warn!(panel_id = panel["id"].as_i64(), title = panel["title"].as_str(), error = format!("{error:#}"), "panel_failed");
                (format!("{heading}取得失敗: {error:#}\n"), 1)
            }
        }
    }

    async fn resources(&self) -> Result<Vec<Resource>> {
        let (dashboards, alerts) = futures::try_join!(self.grafana.dashboards(), self.grafana.alerts())?;
        let dashboards = dashboards.iter().filter_map(|d| {
            let (uid, title) = (d["uid"].as_str()?, d["title"].as_str()?);
            Some(Resource::new(format!("{DASHBOARDS}{uid}"), title).with_description("Grafana のダッシュボード").with_mime_type("text/plain"))
        });
        let alerts = alerts.iter().map(|alert| Resource::new(format!("{ALERTS}{}", alert.uid), &alert.title)
            .with_description(format!("Grafana のアラート（{}）", alert.folder)).with_mime_type("text/plain"));
        Ok(dashboards.chain(alerts).collect())
    }

    fn alert_text(&self, alert: &Alert) -> String {
        let state = alert.state.as_ref().unwrap_or(&Value::Null);
        let name = match state["state"].as_str() {
            _ if alert.paused => "評価を停止中",
            Some("firing") => "発火中",
            Some("pending") => "条件を満たし、発火の待ち時間中",
            Some("inactive") => "正常",
            Some(other) => other,
            None => "まだ評価していない",
        };
        let mut text = format!("# {}\n状態: {name}\n", alert.title);
        if let Some(health @ ("error" | "nodata")) = state["health"].as_str() {
            text += &format!("評価: {}\n", if health == "error" { "失敗" } else { "データなし" });
        }
        for instance in state["alerts"].as_array().into_iter().flatten().filter(|i| i["state"] != "Normal") {
            let since = instance["activeAt"].as_str().and_then(|at| chrono::DateTime::parse_from_rfc3339(at).ok())
                .map(|at| render::format_time(at.with_timezone(&self.timezone))).unwrap_or_default();
            text += &format!("- {since} から: {}\n", instance["annotations"]["description"].as_str()
                .or(instance["annotations"]["summary"].as_str()).unwrap_or(&alert.title));
        }
        text
    }
}

#[tool_handler]
impl ServerHandler for GrafanaServer {
    fn get_info(&self) -> ServerConfig {
        ServerConfig::new(ServerCapabilities::builder().enable_tools().enable_resources().build())
            .with_server_info(Implementation::new(env!("CARGO_PKG_NAME"), env!("CARGO_PKG_VERSION")))
            .with_instructions("Grafana のダッシュボードとアラートを読む。リソースの一覧から URI を選び、期間を指定するときは read_dashboard を使う。")
    }

    async fn list_resources(&self, _: Option<PaginatedRequestParams>, _: RequestContext<RoleServer>) -> Result<ListResourcesResult, ErrorData> {
        match self.resources().await {
            Ok(resources) => {
                tracing::info!(count = resources.len(), "resources_listed");
                Ok(ListResourcesResult::with_all_items(resources))
            }
            Err(error) => {
                tracing::error!(error = format!("{error:#}"), "list_resources_failed");
                Err(ErrorData::internal_error(format!("{error:#}"), None))
            }
        }
    }

    async fn read_resource(&self, request: ReadResourceRequestParams, _: RequestContext<RoleServer>) -> Result<ReadResourceResponse, ErrorData> {
        let uri = request.uri;
        let text = if let Some(uid) = uri.strip_prefix(DASHBOARDS).filter(|uid| !uid.is_empty()) {
            self.dashboard(uid, None, None).await
        } else if let Some(uid) = uri.strip_prefix(ALERTS).filter(|uid| !uid.is_empty()) {
            self.grafana.alerts().await.and_then(|alerts| alerts.iter().find(|a| a.uid == uid)
                .map(|alert| self.alert_text(alert)).with_context(|| format!("アラート {uid} は無い")))
        } else {
            tracing::warn!(uri, "unknown_resource");
            return Err(ErrorData::resource_not_found(format!("{uri} は無い"), None));
        };
        match text {
            Ok(text) => {
                tracing::info!(uri, "resource_read");
                Ok(ReadResourceResult::new(vec![ResourceContents::text(text, uri)]).into())
            }
            Err(error) => {
                tracing::error!(uri, error = format!("{error:#}"), "read_resource_failed");
                Err(ErrorData::internal_error(format!("{error:#}"), None))
            }
        }
    }
}
