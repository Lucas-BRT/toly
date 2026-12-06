use crate::telemetry::{
    auth::UploadToken,
    model::{IngestBatch, IngestResponse, MAX_BATCH_SIZE, MIN_SAMPLES_FOR_WEIGHTS, PublicReport},
    store::TelemetryStore,
};
use std::{
    sync::Arc,
    time::{Duration, Instant},
};
use tokio::sync::{Mutex, Semaphore, broadcast};
use topcoat::router::{HeaderMap, StatusCode};

/// Minimum interval between local SQLite report fits.
const LOCAL_REPORT_TTL: Duration = Duration::from_secs(60);
/// Short cache TTL for real-time upstream production API polling.
const UPSTREAM_REPORT_TTL: Duration = Duration::from_secs(10);
/// HTTP timeout when fetching reports from the upstream production API.
const UPSTREAM_TIMEOUT: Duration = Duration::from_secs(8);
/// Broadcast channel capacity for live `/quota` subscribers.
const UPDATE_CHANNEL_CAPACITY: usize = 64;

#[derive(Clone)]
pub(crate) struct ReportSnapshot {
    generated: Instant,
    pub(crate) report: PublicReport,
    pub(crate) report_json: Vec<u8>,
    pub(crate) weights_json: Vec<u8>,
    pub(crate) stale: bool,
    #[allow(dead_code)]
    pub(crate) upstream_live: bool,
}

#[derive(Clone)]
enum ReportSource {
    Local(TelemetryStore),
    Upstream { base_url: String },
}

/// Shared application service coordinating telemetry reads, caching, and uploads.
#[derive(Clone)]
pub(crate) struct TelemetryService {
    source: ReportSource,
    store: Option<TelemetryStore>,
    token: Option<UploadToken>,
    upload: Arc<Semaphore>,
    snapshot: Arc<Mutex<Option<ReportSnapshot>>>,
    updates: broadcast::Sender<()>,
}

impl TelemetryService {
    pub(crate) fn local(store: TelemetryStore, token: Option<&str>) -> Self {
        let (updates, _) = broadcast::channel(UPDATE_CHANNEL_CAPACITY);
        Self {
            source: ReportSource::Local(store.clone()),
            store: Some(store),
            token: UploadToken::from_raw(token),
            upload: Arc::new(Semaphore::new(1)),
            snapshot: Arc::new(Mutex::new(None)),
            updates,
        }
    }

    pub(crate) fn upstream(base_url: String, token: Option<&str>) -> Self {
        let (updates, _) = broadcast::channel(UPDATE_CHANNEL_CAPACITY);
        Self {
            source: ReportSource::Upstream { base_url },
            store: None,
            token: UploadToken::from_raw(token),
            upload: Arc::new(Semaphore::new(1)),
            snapshot: Arc::new(Mutex::new(None)),
            updates,
        }
    }

    /// Subscribes to live notifications emitted whenever new telemetry samples are accepted.
    #[allow(dead_code)]
    pub(crate) fn subscribe_updates(&self) -> broadcast::Receiver<()> {
        self.updates.subscribe()
    }

    pub(crate) async fn snapshot(&self, force_refresh: bool) -> Result<ReportSnapshot, StatusCode> {
        let mut cache = Arc::clone(&self.snapshot)
            .try_lock_owned()
            .map_err(|_| StatusCode::SERVICE_UNAVAILABLE)?;
        let ttl = match self.source {
            ReportSource::Local(_) => LOCAL_REPORT_TTL,
            ReportSource::Upstream { .. } => UPSTREAM_REPORT_TTL,
        };
        if !force_refresh
            && let Some(existing) = cache
                .as_ref()
                .filter(|value| value.generated.elapsed() < ttl)
        {
            return Ok(existing.clone());
        }

        match &self.source {
            ReportSource::Local(store) => {
                let next = build_local_snapshot(store).await.map_err(|error| {
                    tracing::error!(%error, "telemetry snapshot query failed");
                    StatusCode::INTERNAL_SERVER_ERROR
                })?;
                Ok(cache.insert(next).clone())
            }
            ReportSource::Upstream { base_url } => {
                let base_url = base_url.clone();
                let fetched =
                    tokio::task::spawn_blocking(move || fetch_upstream_snapshot(&base_url))
                        .await
                        .map_err(|error| {
                            tracing::error!(%error, "upstream telemetry task failed");
                            StatusCode::BAD_GATEWAY
                        })?;
                match fetched {
                    Ok(next) => Ok(cache.insert(next).clone()),
                    Err(error) => {
                        tracing::warn!(%error, "upstream telemetry refresh failed");
                        if let Some(previous) = cache.as_mut() {
                            previous.stale = true;
                            return Ok(previous.clone());
                        }
                        Err(StatusCode::BAD_GATEWAY)
                    }
                }
            }
        }
    }

    pub(crate) fn authorize_upload(
        &self,
        headers: &HeaderMap,
    ) -> Result<bool, (StatusCode, String)> {
        if !headers.contains_key(topcoat::router::header::AUTHORIZATION) {
            return Ok(false);
        }
        let Some(expected) = self.token else {
            return Err((StatusCode::UNAUTHORIZED, String::new()));
        };
        if expected.verify_headers(headers) {
            Ok(true)
        } else {
            Err((StatusCode::UNAUTHORIZED, String::new()))
        }
    }

    pub(crate) async fn ingest_batch(
        &self,
        batch: IngestBatch,
        authenticated: bool,
        budget: u32,
    ) -> Result<IngestResponse, (StatusCode, String)> {
        let Some(store) = self.store.clone() else {
            return Err((
                StatusCode::SERVICE_UNAVAILABLE,
                "uploads disabled in upstream preview mode".to_owned(),
            ));
        };
        if batch.samples.len() > MAX_BATCH_SIZE {
            return Err((
                StatusCode::PAYLOAD_TOO_LARGE,
                format!("batch exceeds max {MAX_BATCH_SIZE} samples"),
            ));
        }
        let _permit = Arc::clone(&self.upload)
            .try_acquire_owned()
            .map_err(|_| (StatusCode::SERVICE_UNAVAILABLE, String::new()))?;
        let response = store
            .insert_batch(&batch, authenticated, budget)
            .await
            .map_err(|error| {
                tracing::error!(%error, "telemetry ingest write failed");
                (
                    StatusCode::INTERNAL_SERVER_ERROR,
                    "telemetry database unavailable".to_owned(),
                )
            })?;
        if response.accepted > 0 {
            let _ = self.updates.send(());
        }
        Ok(response)
    }
}

async fn build_local_snapshot(store: &TelemetryStore) -> anyhow::Result<ReportSnapshot> {
    let report = store.compute_report().await?;
    let mut weights = report.clone();
    weights
        .models
        .retain(|model| model.samples >= MIN_SAMPLES_FOR_WEIGHTS);
    let report_json = serde_json::to_vec(&report)?;
    let weights_json = serde_json::to_vec(&weights)?;
    Ok(ReportSnapshot {
        generated: Instant::now(),
        report,
        report_json,
        weights_json,
        stale: false,
        upstream_live: false,
    })
}

fn fetch_upstream_snapshot(base_url: &str) -> anyhow::Result<ReportSnapshot> {
    let agent = ureq::Agent::config_builder()
        .timeout_global(Some(UPSTREAM_TIMEOUT))
        .build()
        .new_agent();
    let report_url = format!("{base_url}/v1/report.json");
    let report_body = agent.get(&report_url).call()?.into_body().read_to_vec()?;
    let report: PublicReport = serde_json::from_slice(&report_body)?;

    let weights_url = format!("{base_url}/v1/weights.json");
    let weights_body = if let Ok(response) = agent.get(&weights_url).call() {
        response.into_body().read_to_vec()?
    } else {
        let mut derived = report.clone();
        derived
            .models
            .retain(|model| model.samples >= MIN_SAMPLES_FOR_WEIGHTS);
        serde_json::to_vec(&derived)?
    };

    Ok(ReportSnapshot {
        generated: Instant::now(),
        report,
        report_json: report_body,
        weights_json: weights_body,
        stale: false,
        upstream_live: true,
    })
}
