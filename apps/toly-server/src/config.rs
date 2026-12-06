use anyhow::Context;
use std::{env, net::SocketAddr, path::PathBuf};

const DEFAULT_BIND_ADDR: &str = "0.0.0.0:3000";
const DEFAULT_TELEMETRY_DB: &str = "/data/toly-metrics.db";

/// Runtime configuration loaded from environment variables.
#[derive(Debug, Clone)]
pub(crate) struct ServerConfig {
    pub(crate) bind: SocketAddr,
    pub(crate) telemetry_db: PathBuf,
    pub(crate) upload_token: Option<String>,
    /// Optional upstream base URL (e.g. `https://toly.lucasbrt.dev`) used to fetch
    /// real-time production reports during local previews.
    pub(crate) telemetry_upstream: Option<String>,
}

impl ServerConfig {
    pub(crate) fn from_env() -> anyhow::Result<Self> {
        let bind_raw =
            env::var("TOLY_SERVER_BIND").unwrap_or_else(|_| DEFAULT_BIND_ADDR.to_owned());
        let bind: SocketAddr = bind_raw.parse().context("parse TOLY_SERVER_BIND")?;
        let telemetry_db = env::var_os("TOLY_TELEMETRY_DB")
            .map_or_else(|| PathBuf::from(DEFAULT_TELEMETRY_DB), PathBuf::from);
        let upload_token = env::var("TOLY_TELEMETRY_UPLOAD_TOKEN")
            .ok()
            .map(|value| value.trim().to_owned())
            .filter(|value| !value.is_empty());
        let telemetry_upstream = env::var("TOLY_TELEMETRY_UPSTREAM")
            .ok()
            .map(|value| value.trim().trim_end_matches('/').to_owned())
            .filter(|value| !value.is_empty());

        Ok(Self {
            bind,
            telemetry_db,
            upload_token,
            telemetry_upstream,
        })
    }
}
