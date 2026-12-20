//! Grafana HTTP API の読み取り。

use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail};
use reqwest::{Client, RequestBuilder, Url, header};
use serde_json::{Value, json};

#[derive(Clone)]
pub struct Grafana {
    client: Client,
    base: Url,
}

impl Grafana {
    pub fn new(base: &str, token: &str) -> Result<Self> {
        let base = Url::parse(&format!("{}/", base.trim_end_matches('/'))).context("GRAFANA_URL が URL ではない")?;
        let mut authorization = header::HeaderValue::from_str(&format!("Bearer {token}")).context("GRAFANA_READ_TOKEN に使えない文字がある")?;
        authorization.set_sensitive(true);
        let client = Client::builder()
            .default_headers([(header::AUTHORIZATION, authorization)].into_iter().collect())
            .redirect(reqwest::redirect::Policy::none())
            .timeout(Duration::from_secs(20))
            .build()?;
        Ok(Self { client, base })
    }

    /// segments はパスの要素。外から来た UID が別の API を指さないように、要素ごとにエスケープする
    fn url(&self, segments: &[&str]) -> Url {
        let mut url = self.base.clone();
        url.path_segments_mut().expect("http(s) URL").pop_if_empty().extend(segments);
        url
    }

    async fn send(&self, request: RequestBuilder) -> Result<(u16, Value)> {
        let started = Instant::now();
        let request = request.build()?;
        let path = request.url().path().to_owned();
        let result = async {
            let response = self.client.execute(request).await?;
            let status = response.status().as_u16();
            Ok::<_, reqwest::Error>((status, response.text().await?))
        }.await;
        let latency_ms = started.elapsed().as_millis() as u64;
        match result {
            Ok((status, body)) => {
                tracing::info!(path, status, latency_ms, bytes = body.len(), "grafana_response");
                let body = serde_json::from_str(&body).with_context(|| format!("Grafana の応答が JSON ではない（HTTP {status}）"))?;
                Ok((status, body))
            }
            Err(error) => {
                let error = anyhow::Error::from(error);
                tracing::error!(path, latency_ms, error = format!("{error:#}"), "grafana_request_failed");
                Err(error.context("Grafana に接続できない"))
            }
        }
    }

    async fn get(&self, segments: &[&str], query: &[(&str, &str)]) -> Result<Value> {
        let (status, body) = self.send(self.client.get(self.url(segments)).query(query)).await?;
        if status != 200 {
            bail!("Grafana が HTTP {status} を返した: {}", body["message"].as_str().unwrap_or_default());
        }
        Ok(body)
    }

    pub async fn dashboards(&self) -> Result<Vec<Value>> {
        let body = self.get(&["api", "search"], &[("type", "dash-db"), ("limit", "5000")]).await?;
        Ok(body.as_array().context("ダッシュボードの一覧が配列ではない")?.clone())
    }

    pub async fn dashboard(&self, uid: &str) -> Result<Value> {
        let mut body = self.get(&["api", "dashboards", "uid", uid], &[]).await?;
        Ok(body["dashboard"].take())
    }

    /// クエリごとの失敗は、結果の中の error で返る
    pub async fn query(&self, queries: &[Value], from: i64, to: i64) -> Result<Value> {
        let body = json!({ "queries": queries, "from": from.to_string(), "to": to.to_string() });
        let (status, mut body) = self.send(self.client.post(self.url(&["api", "ds", "query"])).json(&body)).await?;
        if !body["results"].is_object() {
            bail!("Grafana が HTTP {status} を返した: {}", body["message"].as_str().unwrap_or_default());
        }
        Ok(body["results"].take())
    }

    /// アラートルールと今の状態。UID は定義の API、状態は評価結果の API にあるので、フォルダー・グループ・名前で結ぶ
    pub async fn alerts(&self) -> Result<Vec<Alert>> {
        let (definitions, states) = futures::try_join!(
            self.get(&["api", "ruler", "grafana", "api", "v1", "rules"], &[]),
            self.get(&["api", "prometheus", "grafana", "api", "v1", "rules"], &[]),
        )?;
        let mut alerts = Vec::new();
        for (folder, groups) in definitions.as_object().context("アラートルールの一覧がオブジェクトではない")? {
            for group in groups.as_array().into_iter().flatten() {
                for rule in group["rules"].as_array().into_iter().flatten() {
                    let definition = &rule["grafana_alert"];
                    let (Some(uid), Some(title)) = (definition["uid"].as_str(), definition["title"].as_str()) else { continue };
                    let state = states["data"]["groups"].as_array().into_iter().flatten()
                        .filter(|g| g["file"] == folder.as_str() && g["name"] == group["name"])
                        .flat_map(|g| g["rules"].as_array().into_iter().flatten())
                        .find(|r| r["name"] == title);
                    alerts.push(Alert { uid: uid.into(), title: title.into(), folder: folder.clone(),
                        paused: definition["is_paused"] == true, state: state.cloned() });
                }
            }
        }
        Ok(alerts)
    }
}

pub struct Alert {
    pub uid: String,
    pub title: String,
    pub folder: String,
    pub paused: bool,
    /// 評価結果。作った直後や停止中のルールには無い
    pub state: Option<Value>,
}
