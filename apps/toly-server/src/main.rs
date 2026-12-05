//! Release downloads and opt-in quota telemetry for `toly`.

mod mirror;
mod telemetry;

use anyhow::Context;
use axum::routing::get;
use std::{env, net::SocketAddr, path::PathBuf};
use tracing::info;

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| "toly_server=info,tower_http=info".into()),
        )
        .init();

    let bind = env::var("TOLY_SERVER_BIND").unwrap_or_else(|_| "0.0.0.0:3000".to_owned());
    let addr: SocketAddr = bind.parse().context("parse TOLY_SERVER_BIND")?;
    let db = env::var_os("TOLY_TELEMETRY_DB")
        .map_or_else(|| PathBuf::from("/data/carcara.db"), PathBuf::from);
    let upload_token = env::var("TOLY_TELEMETRY_UPLOAD_TOKEN").ok();
    let app = mirror::router()?
        .merge(telemetry::router(db, upload_token.as_deref())?)
        .route("/health", get(|| async { "ok" }));

    let listener = tokio::net::TcpListener::bind(addr)
        .await
        .with_context(|| format!("bind server to {addr}"))?;
    info!(%addr, "toly-server listening");
    axum::serve(listener, app)
        .with_graceful_shutdown(shutdown_signal())
        .await
        .context("serve toly HTTP routes")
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
