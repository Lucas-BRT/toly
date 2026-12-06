use anyhow::Context;
use std::{env, net::SocketAddr, path::PathBuf};

const DEFAULT_BIND_ADDR: &str = "0.0.0.0:3000";
const DEFAULT_TELEMETRY_DB: &str = "/data/toly-metrics.db";
const DEFAULT_RATE_LIMIT_SAMPLES_PER_MIN: u32 = 60;
const DEFAULT_RATE_LIMIT_REPORT_PER_MIN: u32 = 120;
/// Accepted samples per client IP per day: well above one heavy user with several
/// accounts, far below the store's capacity.
const DEFAULT_RATE_LIMIT_SAMPLES_PER_DAY: u32 = 1_000;

/// Runtime configuration loaded from environment variables.
#[derive(Debug, Clone)]
pub(crate) struct ServerConfig {
    pub(crate) bind: SocketAddr,
    pub(crate) telemetry_db: PathBuf,
    pub(crate) upload_token: Option<String>,
    /// Optional upstream base URL (e.g. `https://toly.lucasbrt.dev`) used to fetch
    /// real-time production reports during local previews.
    pub(crate) telemetry_upstream: Option<String>,
    pub(crate) rate_limit_samples_per_min: u32,
    pub(crate) rate_limit_report_per_min: u32,
    pub(crate) rate_limit_samples_per_day: u32,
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
        let rate_limit_samples_per_min = parse_env_u32(
            "TOLY_RATE_LIMIT_SAMPLES_PER_MIN",
            DEFAULT_RATE_LIMIT_SAMPLES_PER_MIN,
        )?;
        let rate_limit_report_per_min = parse_env_u32(
            "TOLY_RATE_LIMIT_REPORT_PER_MIN",
            DEFAULT_RATE_LIMIT_REPORT_PER_MIN,
        )?;
        let rate_limit_samples_per_day = parse_env_u32(
            "TOLY_RATE_LIMIT_SAMPLES_PER_DAY",
            DEFAULT_RATE_LIMIT_SAMPLES_PER_DAY,
        )?;

        Ok(Self {
            bind,
            telemetry_db,
            upload_token,
            telemetry_upstream,
            rate_limit_samples_per_min,
            rate_limit_report_per_min,
            rate_limit_samples_per_day,
        })
    }
}

fn parse_env_u32(name: &str, default: u32) -> anyhow::Result<u32> {
    match env::var(name) {
        Ok(raw) if !raw.trim().is_empty() => raw
            .trim()
            .parse::<u32>()
            .with_context(|| format!("parse {name}")),
        _ => Ok(default),
    }
}
