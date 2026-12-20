mod grafana;
mod panel;
mod render;
mod server;
mod timerange;

use std::env;

use anyhow::{Context, Result};
use rmcp::transport::streamable_http_server::{StreamableHttpServerConfig, StreamableHttpService, session::never::NeverSessionManager};

fn required(name: &str) -> Result<String> {
    env::var(name).ok().filter(|value| !value.trim().is_empty()).with_context(|| format!("環境変数 {name} が必要"))
}

#[tokio::main]
async fn main() {
    tracing_subscriber::fmt().json().flatten_event(true).with_max_level(tracing::Level::INFO).init();
    if let Err(error) = run().await {
        tracing::error!(error = format!("{error:#}"), "startup_failed");
        std::process::exit(1);
    }
}

async fn run() -> Result<()> {
    let url = required("GRAFANA_URL")?;
    let grafana = grafana::Grafana::new(&url, &required("GRAFANA_READ_TOKEN")?)?;
    let timezone = required("TZ")?.parse().map_err(|_| anyhow::anyhow!("TZ が時間帯の名前ではない"))?;
    let address = required("MCP_LISTEN_ADDRESS")?;
    let server = server::GrafanaServer::new(grafana, timezone);
    let config = StreamableHttpServerConfig::default()
        .with_legacy_session_mode(false)
        .with_json_response(true)
        // compose.yaml のサービス名と、手元での確認用
        .with_allowed_hosts(["grafana-mcp", "localhost", "127.0.0.1"]);
    let service = StreamableHttpService::new(move || Ok(server.clone()), NeverSessionManager::default().into(), config);
    let listener = tokio::net::TcpListener::bind(&address).await.with_context(|| format!("{address} で待ち受けられない"))?;
    tracing::info!(address = %listener.local_addr()?, grafana = url, %timezone, "started");
    axum::serve(listener, axum::Router::new().route_service("/mcp", service)).with_graceful_shutdown(shutdown()).await?;
    tracing::info!("stopped");
    Ok(())
}

async fn shutdown() {
    let mut terminate = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()).expect("SIGTERM を受け取れる");
    tokio::select! { _ = terminate.recv() => {}, _ = tokio::signal::ctrl_c() => {} }
}
