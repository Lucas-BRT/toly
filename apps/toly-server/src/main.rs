//! Release downloads and opt-in quota telemetry server for `toly`.

#[allow(dead_code)]
mod components;
mod config;
mod landing;
mod layout;
mod mascot;
mod mirror;
mod rate_limit;
mod telemetry;

use anyhow::Context;
use config::ServerConfig;
use mirror::MirrorState;
use rate_limit::RateLimiters;
use std::time::Instant;
use telemetry::source::TelemetryService;
use topcoat::{
    asset::{AssetBundle, RouterBuilderAssetExt},
    context::Cx,
    router::{
        Body, Next, Router, RouterBuilderDiscoverExt, layer, module_router,
        request::{method, uri},
        response::Response,
        route,
    },
    runtime::RuntimeLayer,
};
use tracing::info;

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| "toly_server=info,topcoat=info".into()),
        )
        .init();

    let config = ServerConfig::from_env()?;
    let service = telemetry::init_service(
        config.telemetry_db.clone(),
        config.upload_token.as_deref(),
        config.telemetry_upstream.as_deref(),
    )
    .await?;
    let mirror_state = MirrorState::from_env()?;
    let limiters = RateLimiters::new(
        config.rate_limit_samples_per_min,
        config.rate_limit_report_per_min,
        config.rate_limit_samples_per_day,
    );
    let app = build_router(service, mirror_state, limiters);

    let listener = tokio::net::TcpListener::bind(config.bind)
        .await
        .with_context(|| format!("bind server to {}", config.bind))?;
    info!(addr = %config.bind, "toly-server listening");
    topcoat::serve(listener, app)
        .await
        .context("serve toly HTTP routes")
}

pub(crate) fn build_router(
    service: TelemetryService,
    mirror_state: MirrorState,
    limiters: RateLimiters,
) -> Router {
    let mut builder = module_router!().discover();
    if let Ok(bundle) = AssetBundle::load() {
        builder = builder.assets(bundle);
    }
    builder
        .layer(RuntimeLayer::new())
        .with(service)
        .with(mirror_state)
        .with(limiters)
        .build()
}

#[layer]
async fn request_log(cx: &Cx, body: Body, next: Next<'_>) -> topcoat::Result<Response> {
    let start = Instant::now();
    let req_method = method(cx).clone();
    let req_path = uri(cx).path().to_owned();
    let response = next.run(cx, body).await?;
    let status = response.status().as_u16();
    let latency_ms = start.elapsed().as_millis();
    info!(
        method = %req_method,
        path = %req_path,
        status,
        latency_ms,
        "http request"
    );
    Ok(response)
}

#[route(GET "/health")]
async fn health(cx: &Cx) -> topcoat::Result<&'static str> {
    let _ = cx;
    Ok("ok")
}
