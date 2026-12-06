//! Release downloads and opt-in quota telemetry server for `toly`.

mod assets;
mod config;
mod html;
mod landing;
mod mirror;
mod telemetry;

use anyhow::Context;
use axum::{Router, routing::get};
use config::ServerConfig;
use tracing::info;

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| "toly_server=info,tower_http=info".into()),
        )
        .init();

    let config = ServerConfig::from_env()?;
    let app = build_router(&config)?;

    let listener = tokio::net::TcpListener::bind(config.bind)
        .await
        .with_context(|| format!("bind server to {}", config.bind))?;
    info!(addr = %config.bind, "toly-server listening");
    axum::serve(listener, app)
        .with_graceful_shutdown(shutdown_signal())
        .await
        .context("serve toly HTTP routes")
}

fn build_router(config: &ServerConfig) -> anyhow::Result<Router> {
    Ok(mirror::router()?
        .merge(assets::router())
        .merge(landing::router())
        .merge(telemetry::router(
            config.telemetry_db.clone(),
            config.upload_token.as_deref(),
            config.telemetry_upstream.as_deref(),
        )?)
        .route("/health", get(|| async { "ok" })))
}

async fn shutdown_signal() {
    #[cfg(unix)]
    if let Ok(mut terminate) =
        tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())
    {
        tokio::select! {
            _ = tokio::signal::ctrl_c() => {},
            _ = terminate.recv() => {},
        }
        return;
    }
    let _ = tokio::signal::ctrl_c().await;
}
