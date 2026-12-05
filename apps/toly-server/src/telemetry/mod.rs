mod model;

use anyhow::Context;
use axum::{
    Json, Router,
    body::Bytes,
    extract::{FromRequest, Request, State},
    http::{StatusCode, header},
    response::IntoResponse,
    routing::{get, post},
};
use chrono::Utc;
use model::{
    FitRow, IngestBatch, IngestResponse, MAX_BATCH_SIZE, MIN_SAMPLES_FOR_WEIGHTS,
    ModelWeightReport, PublicReport, confidence_label, fit_nnls_weights, normalize_window,
};
use rusqlite::{Connection, OptionalExtension, params};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    path::PathBuf,
    sync::Arc,
    time::{Duration, Instant},
};
use subtle::ConstantTimeEq;
use tokio::sync::{Mutex, Semaphore};
use tower_http::{cors::CorsLayer, limit::RequestBodyLimitLayer, trace::TraceLayer};

const DASHBOARD_HTML: &str = include_str!("dashboard.html");
const MAX_BODY_BYTES: usize = 512 * 1024;
/// Maximum retained rows before fresh uploads are rejected.
const MAX_STORED_SAMPLES: i64 = 10_000;
/// Total number of newest eligible rows used by each report.
const MAX_REPORT_SAMPLES: i64 = 1_000;
/// Minimum interval between report fits.
const REPORT_TTL: Duration = Duration::from_secs(60);
const CREATE_SCHEMA: &str = include_str!("../../migrations/0001_init.sql");
const NORMALIZE_WINDOWS: &str = include_str!("../../migrations/0002_normalize_windows.sql");

struct Snapshot {
    generated: Instant,
    dashboard: Bytes,
    report: Bytes,
    weights: Bytes,
}

#[derive(Clone)]
struct Telemetry {
    db: PathBuf,
    token_hash: Option<[u8; 32]>,
    upload: Arc<Semaphore>,
    snapshot: Arc<Mutex<Option<Snapshot>>>,
}

pub(crate) fn router(db: PathBuf, token: Option<&str>) -> anyhow::Result<Router> {
    if let Some(parent) = db.parent().filter(|p| !p.as_os_str().is_empty()) {
        std::fs::create_dir_all(parent)
            .with_context(|| format!("create telemetry directory {}", parent.display()))?;
    }
    let mut connection = Connection::open(&db)
        .with_context(|| format!("open telemetry database {}", db.display()))?;
    connection
        .pragma_update(None, "journal_mode", "WAL")
        .context("enable telemetry WAL")?;
    let transaction = connection
        .transaction()
        .context("begin telemetry schema setup")?;
    transaction
        .execute_batch(CREATE_SCHEMA)
        .context("create telemetry schema")?;
    transaction
        .execute_batch(NORMALIZE_WINDOWS)
        .context("normalize telemetry windows")?;
    let has_authenticated = transaction
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM pragma_table_info('quota_samples') WHERE name = 'authenticated')",
            [],
            |row| row.get::<_, bool>(0),
        )
        .context("check telemetry schema")?;
    if !has_authenticated {
        transaction
            .execute_batch(
                "ALTER TABLE quota_samples ADD COLUMN authenticated INTEGER NOT NULL DEFAULT 0",
            )
            .context("record authenticated telemetry provenance")?;
    }
    transaction.commit().context("commit telemetry schema")?;

    Ok(Router::new()
        .route("/", get(dashboard))
        .route("/v1/samples", post(ingest_samples))
        .route("/v1/report.json", get(get_report))
        .route("/v1/weights.json", get(get_weights))
        .layer(RequestBodyLimitLayer::new(MAX_BODY_BYTES))
        .layer(CorsLayer::permissive())
        .layer(TraceLayer::new_for_http())
        .with_state(Telemetry {
            db,
            token_hash: token
                .map(str::trim)
                .filter(|token| !token.is_empty())
                .map(|token| Sha256::digest(token.as_bytes()).into()),
            upload: Arc::new(Semaphore::new(1)),
            snapshot: Arc::new(Mutex::new(None)),
        }))
}

async fn database<T: Send + 'static>(
    path: PathBuf,
    operation: impl FnOnce(&mut Connection) -> rusqlite::Result<T> + Send + 'static,
) -> Result<T, StatusCode> {
    let result = tokio::task::spawn_blocking(move || {
        operation(&mut Connection::open_with_flags(
            path,
            rusqlite::OpenFlags::SQLITE_OPEN_READ_WRITE,
        )?)
    })
    .await;
    match result {
        Ok(Ok(value)) => Ok(value),
        Ok(Err(error)) => {
            tracing::error!(%error, "telemetry database operation failed");
            Err(StatusCode::INTERNAL_SERVER_ERROR)
        }
        Err(error) => {
            tracing::error!(%error, "telemetry database task failed");
            Err(StatusCode::INTERNAL_SERVER_ERROR)
        }
    }
}

impl Telemetry {
    async fn snapshot(&self, select: fn(&Snapshot) -> &Bytes) -> Result<Bytes, StatusCode> {
        let mut cache = Arc::clone(&self.snapshot)
            .try_lock_owned()
            .map_err(|_| StatusCode::SERVICE_UNAVAILABLE)?;
        if let Some(snapshot) = cache
            .as_ref()
            .filter(|value| value.generated.elapsed() < REPORT_TTL)
        {
            return Ok(select(snapshot).clone());
        }
        database(self.db.clone(), move |connection| {
            let report = compute_report(connection, false)?;
            let mut weights = compute_report(connection, true)?;
            weights
                .models
                .retain(|model| model.samples >= MIN_SAMPLES_FOR_WEIGHTS);
            let report = serde_json::to_string(&report)
                .map_err(|error| rusqlite::Error::ToSqlConversionFailure(Box::new(error)))?;
            let weights = serde_json::to_vec(&weights)
                .map_err(|error| rusqlite::Error::ToSqlConversionFailure(Box::new(error)))?;
            let snapshot = cache.insert(Snapshot {
                generated: Instant::now(),
                dashboard: DASHBOARD_HTML
                    .replace("__INITIAL_REPORT__", &report.replace('<', "\\u003c"))
                    .into(),
                report: report.into(),
                weights: weights.into(),
            });
            Ok(select(snapshot).clone())
        })
        .await
    }
}

async fn dashboard(State(state): State<Telemetry>) -> Result<impl IntoResponse, StatusCode> {
    let body = state.snapshot(|snapshot| &snapshot.dashboard).await?;
    Ok(([(header::CONTENT_TYPE, "text/html; charset=utf-8")], body))
}

async fn ingest_samples(
    State(state): State<Telemetry>,
    request: Request,
) -> Result<Json<IngestResponse>, (StatusCode, String)> {
    let expected = state
        .token_hash
        .ok_or_else(|| (StatusCode::SERVICE_UNAVAILABLE, String::new()))?;
    let authorized = request
        .headers()
        .get(header::AUTHORIZATION)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.strip_prefix("Bearer "))
        .is_some_and(|token| {
            Sha256::digest(token.as_bytes())
                .as_slice()
                .ct_eq(&expected)
                .into()
        });
    if !authorized {
        return Err((StatusCode::UNAUTHORIZED, String::new()));
    }
    let permit = Arc::clone(&state.upload)
        .try_acquire_owned()
        .map_err(|_| (StatusCode::SERVICE_UNAVAILABLE, String::new()))?;
    let Json(batch) = Json::<IngestBatch>::from_request(request, &state)
        .await
        .map_err(|error| (error.status(), error.body_text()))?;
    if batch.samples.len() > MAX_BATCH_SIZE {
        return Err((
            StatusCode::PAYLOAD_TOO_LARGE,
            format!("batch exceeds max {MAX_BATCH_SIZE} samples"),
        ));
    }
    database(state.db, move |connection| {
        let _permit = permit;
        insert_batch(connection, &batch)
    })
    .await
    .map(Json)
    .map_err(|status| (status, "telemetry database unavailable".to_owned()))
}

fn insert_batch(
    connection: &mut Connection,
    batch: &IngestBatch,
) -> rusqlite::Result<IngestResponse> {
    let now = Utc::now().to_rfc3339();
    let mut accepted = 0_usize;
    let mut duplicates = 0_usize;
    let mut rejected = 0_usize;

    let transaction =
        connection.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
    let mut remaining = MAX_STORED_SAMPLES.saturating_sub(transaction.query_row(
        "SELECT count(*) FROM quota_samples",
        [],
        |row| row.get(0),
    )?);
    let mut at_capacity = 0;
    {
        let mut insert = transaction.prepare(
            r"
            INSERT INTO quota_samples (
                sample_hash, received_at, toly_version, parser_revision,
                provider, model, plan_kind, window_name, bucket,
                quota_delta_pct, uncached_input, cache_read, cache_write,
                output_tokens, turns_delta, peak_context_tokens,
                cold_miss_turns, compactions_in_interval, single_model, authenticated
            ) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, 1)
            ",
        )?;
        for sample in &batch.samples {
            if sample.validate().is_err() {
                rejected += 1;
                continue;
            }
            let hash = sample.dedup_hash();
            match transaction
                .query_row(
                    "SELECT authenticated FROM quota_samples WHERE sample_hash = ?",
                    [&hash],
                    |row| row.get::<_, bool>(0),
                )
                .optional()?
            {
                Some(true) => {
                    duplicates += 1;
                    continue;
                }
                Some(false) => {
                    transaction
                        .execute("DELETE FROM quota_samples WHERE sample_hash = ?", [&hash])?;
                    remaining += 1;
                }
                None if remaining <= 0 => {
                    at_capacity += 1;
                    continue;
                }
                None => {}
            }
            insert.execute(params![
                &hash,
                &now,
                sample.toly_version.trim(),
                sample.parser_revision,
                sample.provider.trim().to_ascii_lowercase(),
                sample.model.trim(),
                sample.plan_kind.trim().to_ascii_lowercase(),
                normalize_window(&sample.window_name),
                sample.bucket.trim().to_ascii_lowercase(),
                sample.quota_delta_pct,
                sample.uncached_input,
                sample.cache_read,
                sample.cache_write,
                sample.output_tokens,
                sample.turns_delta,
                sample.peak_context_tokens,
                sample.cold_miss_turns,
                sample.compactions_in_interval,
                i64::from(sample.single_model),
            ])?;
            remaining -= 1;
            accepted += 1;
        }
    }
    transaction.commit()?;
    Ok(IngestResponse {
        accepted,
        duplicates,
        rejected,
        at_capacity,
    })
}

#[allow(clippy::cast_precision_loss)]
fn compute_report(connection: &Connection, trusted_only: bool) -> rusqlite::Result<PublicReport> {
    type FitGroup = Vec<(FitRow, i64, i64)>;

    let mut query = connection.prepare(
        "SELECT provider, model, window_name, quota_delta_pct,
               uncached_input, cache_read, output_tokens, turns_delta
         FROM quota_samples
         WHERE single_model = 1 AND (NOT ? OR authenticated = 1)
         ORDER BY rowid DESC LIMIT ?",
    )?;
    let rows = query
        .query_map(params![trusted_only, MAX_REPORT_SAMPLES], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, i64>(3)?,
                row.get::<_, i64>(4)?,
                row.get::<_, i64>(5)?,
                row.get::<_, i64>(6)?,
                row.get::<_, i64>(7)?,
            ))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;

    let mut grouped: BTreeMap<_, FitGroup> = BTreeMap::new();
    let mut total_turns = 0_i64;
    let total_samples = rows.len();
    for row in rows {
        let (
            provider,
            model,
            window_name,
            quota_delta_pct,
            uncached_input,
            cache_read,
            output_tokens,
            turns_delta,
        ) = row;
        total_turns = total_turns.saturating_add(turns_delta);

        grouped
            .entry((provider, model, window_name))
            .or_default()
            .push((
                FitRow {
                    quota_pct: quota_delta_pct as f64,
                    uncached_mtok: uncached_input as f64 / 1e6,
                    cache_read_mtok: cache_read as f64 / 1e6,
                    output_mtok: output_tokens as f64 / 1e6,
                },
                turns_delta,
                quota_delta_pct,
            ));
    }

    let mut models = Vec::with_capacity(grouped.len());
    for ((provider, model, window_name), entries) in grouped {
        let samples = entries.len();
        let turns: i64 = entries
            .iter()
            .fold(0_i64, |sum, (_, turns, _)| sum.saturating_add(*turns));
        let quota = entries
            .iter()
            .fold(0_i64, |sum, (_, _, quota)| sum.saturating_add(*quota));
        let fit_rows: Vec<FitRow> = entries.iter().map(|(r, _, _)| *r).collect();
        let (w, mae) = fit_nnls_weights(&fit_rows);
        let cache_read_ratio = if w[0] > 1e-6 { w[1] / w[0] } else { 0.0 };
        let output_ratio = if w[0] > 1e-6 { w[2] / w[0] } else { 0.0 };
        models.push(ModelWeightReport {
            provider,
            model,
            window_name,
            samples,
            total_turns: turns,
            total_quota_pct: quota,
            avg_quota_per_turn: if turns > 0 {
                quota as f64 / turns as f64
            } else {
                0.0
            },
            uncached_pct_per_mtok: w[0],
            cache_read_pct_per_mtok: w[1],
            output_pct_per_mtok: w[2],
            cache_read_ratio,
            output_ratio,
            mae_pct: mae,
            confidence: confidence_label(samples),
        });
    }

    Ok(PublicReport {
        generated_at: Utc::now().to_rfc3339(),
        total_samples,
        total_turns,
        models,
    })
}

async fn get_report(State(state): State<Telemetry>) -> Result<impl IntoResponse, StatusCode> {
    let body = state.snapshot(|snapshot| &snapshot.report).await?;
    Ok(([(header::CONTENT_TYPE, "application/json")], body))
}

async fn get_weights(State(state): State<Telemetry>) -> Result<impl IntoResponse, StatusCode> {
    let body = state.snapshot(|snapshot| &snapshot.weights).await?;
    Ok(([(header::CONTENT_TYPE, "application/json")], body))
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::body::Body;
    use axum::http::Request;
    use tower::ServiceExt;

    async fn json_response(app: &Router, request: Request<Body>) -> serde_json::Value {
        let response = app.clone().oneshot(request).await.unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        let body = axum::body::to_bytes(response.into_body(), MAX_BODY_BYTES)
            .await
            .unwrap();
        serde_json::from_slice(&body).unwrap()
    }

    async fn get_json(app: &Router, path: &str) -> serde_json::Value {
        let request = Request::builder().uri(path).body(Body::empty()).unwrap();
        json_response(app, request).await
    }

    async fn post_samples(app: &Router, payload: &serde_json::Value) -> serde_json::Value {
        let request = Request::builder()
            .method("POST")
            .uri("/v1/samples")
            .header(header::AUTHORIZATION, "Bearer test-token")
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(payload.to_string()))
            .unwrap();
        json_response(app, request).await
    }

    #[test]
    fn startup_preserves_existing_carcara_samples() {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("carcara.db");
        let connection = Connection::open(&db).unwrap();
        connection.execute_batch(CREATE_SCHEMA).unwrap();
        connection
            .execute_batch(
                "INSERT INTO quota_samples VALUES (
                    'legacy-hash', '2026-12-05', '0.7.0', 2, 'codex', 'gpt',
                    'subscription', '300m', 'default', 4, 1000, 0, 0, 0, 1, 0, 0, 0, 1
                )",
            )
            .unwrap();
        drop(connection);

        let _router = router(db.clone(), None).unwrap();
        let connection = Connection::open(db).unwrap();
        let report = compute_report(&connection, false).unwrap();
        assert_eq!(report.total_samples, 1);
        assert_eq!(compute_report(&connection, true).unwrap().total_samples, 0);
        assert_eq!(report.models[0].window_name, "5h");
        let hash: String = connection
            .query_row("SELECT sample_hash FROM quota_samples", [], |row| {
                row.get(0)
            })
            .unwrap();
        assert_eq!(hash, "legacy-hash");
    }

    #[tokio::test]
    async fn ingest_deduplicates_and_reports_weights() {
        let dir = tempfile::tempdir().unwrap();
        let app = crate::mirror::router_with_data(dir.path().join("releases"))
            .unwrap()
            .merge(router(dir.path().join("carcara.db"), Some("test-token")).unwrap());

        let payload = serde_json::json!({
            "samples": [
                {
                    "toly_version": "0.7.0",
                    "provider": "agy",
                    "model": "gemini-4-neon-low",
                    "window_name": "5h",
                    "quota_delta_pct": 4,
                    "uncached_input": 127_000,
                    "cache_read": 1_880_000,
                    "output_tokens": 14_100,
                    "turns_delta": 33,
                    "interval_key": "2026-12-05T07:00"
                }
            ]
        });

        for token in [None, Some("Bearer wrong-token")] {
            let mut request = Request::builder().method("POST").uri("/v1/samples");
            if let Some(token) = token {
                request = request.header(header::AUTHORIZATION, token);
            }
            let response = app
                .clone()
                .oneshot(request.body(Body::empty()).unwrap())
                .await
                .unwrap();
            assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
        }

        assert_eq!(post_samples(&app, &payload).await["accepted"], 1);
        assert_eq!(post_samples(&app, &payload).await["duplicates"], 1);

        let report = get_json(&app, "/v1/report.json").await;
        assert_eq!(report["total_samples"], 1);
        assert_eq!(get_json(&app, "/v1/weights.json").await["total_samples"], 1);
        let connection = Connection::open(dir.path().join("carcara.db")).unwrap();
        connection
            .execute(
                "INSERT INTO quota_samples
             SELECT 'fixture-' || value, received_at, toly_version, parser_revision,
                    provider, model, plan_kind, window_name, bucket, quota_delta_pct,
                    uncached_input, cache_read, cache_write, output_tokens, turns_delta,
                    peak_context_tokens, cold_miss_turns, compactions_in_interval,
                    single_model, authenticated
             FROM quota_samples CROSS JOIN (
                 WITH RECURSIVE sequence(value) AS (
                     SELECT 1 UNION ALL SELECT value + 1 FROM sequence WHERE value < ?1
                 ) SELECT value FROM sequence
             )",
                [MAX_STORED_SAMPLES - 1],
            )
            .unwrap();
        assert_eq!(get_json(&app, "/v1/report.json").await, report);

        let mut fresh_payload = payload;
        fresh_payload["samples"][0]["interval_key"] = serde_json::json!("2026-12-05T08:00");
        let at_capacity = post_samples(&app, &fresh_payload).await;
        assert_eq!(at_capacity["at_capacity"], 1);
        assert_eq!(at_capacity["accepted"], 0);
        let mirror_request = Request::builder()
            .uri("/install.sh")
            .body(Body::empty())
            .unwrap();
        assert_eq!(
            app.oneshot(mirror_request).await.unwrap().status(),
            StatusCode::OK
        );
    }
}
