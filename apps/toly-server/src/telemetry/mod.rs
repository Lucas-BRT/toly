mod model;

use anyhow::Context;
use axum::{
    Json, Router,
    extract::State,
    http::StatusCode,
    response::Html,
    routing::{get, post},
};
use chrono::Utc;
use model::{
    FitRow, IngestBatch, IngestResponse, MAX_BATCH_SIZE, MIN_SAMPLES_FOR_WEIGHTS,
    ModelWeightReport, PublicReport, confidence_label, fit_nnls_weights, normalize_window,
};
use rusqlite::{Connection, params};
use std::{collections::BTreeMap, path::PathBuf};
use tower_http::{cors::CorsLayer, limit::RequestBodyLimitLayer, trace::TraceLayer};

const DASHBOARD_HTML: &str = include_str!("dashboard.html");
const MAX_BODY_BYTES: usize = 512 * 1024;
const CREATE_SCHEMA: &str = include_str!("../../migrations/0001_init.sql");
const NORMALIZE_WINDOWS: &str = include_str!("../../migrations/0002_normalize_windows.sql");

pub(crate) fn router(db: PathBuf) -> anyhow::Result<Router> {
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
    transaction.commit().context("commit telemetry schema")?;

    Ok(Router::new()
        .route("/", get(dashboard))
        .route("/v1/samples", post(ingest_samples))
        .route("/v1/report.json", get(get_report))
        .route("/v1/weights.json", get(get_weights))
        .layer(RequestBodyLimitLayer::new(MAX_BODY_BYTES))
        .layer(CorsLayer::permissive())
        .layer(TraceLayer::new_for_http())
        .with_state(db))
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

async fn dashboard(State(db): State<PathBuf>) -> Html<String> {
    let initial = database(db, |connection| compute_report(connection))
        .await
        .ok()
        .and_then(|report| serde_json::to_string(&report).ok())
        .map_or_else(|| "null".to_owned(), |json| json.replace('<', "\\u003c"));
    Html(DASHBOARD_HTML.replace("__INITIAL_REPORT__", &initial))
}

async fn ingest_samples(
    State(db): State<PathBuf>,
    Json(batch): Json<IngestBatch>,
) -> Result<Json<IngestResponse>, (StatusCode, String)> {
    if batch.samples.len() > MAX_BATCH_SIZE {
        return Err((
            StatusCode::PAYLOAD_TOO_LARGE,
            format!("batch exceeds max {MAX_BATCH_SIZE} samples"),
        ));
    }
    database(db, move |connection| insert_batch(connection, &batch))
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

    let transaction = connection.transaction()?;
    {
        let mut insert = transaction.prepare(
            r"
            INSERT OR IGNORE INTO quota_samples (
                sample_hash, received_at, toly_version, parser_revision,
                provider, model, plan_kind, window_name, bucket,
                quota_delta_pct, uncached_input, cache_read, cache_write,
                output_tokens, turns_delta, peak_context_tokens,
                cold_miss_turns, compactions_in_interval, single_model
            ) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)
            ",
        )?;
        for sample in &batch.samples {
            if sample.validate().is_err() {
                rejected += 1;
                continue;
            }
            let hash = sample.dedup_hash();
            let changed = insert.execute(params![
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
            if changed > 0 {
                accepted += 1;
            } else {
                duplicates += 1;
            }
        }
    }
    transaction.commit()?;
    Ok(IngestResponse {
        accepted,
        duplicates,
        rejected,
    })
}

#[allow(clippy::cast_precision_loss)]
fn compute_report(connection: &Connection) -> rusqlite::Result<PublicReport> {
    type FitGroup = Vec<(FitRow, i64, i64)>;

    let mut query = connection.prepare(
        "SELECT provider, model, window_name, quota_delta_pct,
               uncached_input, cache_read, output_tokens, turns_delta
         FROM quota_samples
         WHERE single_model = 1",
    )?;
    let rows = query
        .query_map([], |row| {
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

async fn get_report(State(db): State<PathBuf>) -> Result<Json<PublicReport>, StatusCode> {
    database(db, |connection| compute_report(connection))
        .await
        .map(Json)
}

async fn get_weights(State(db): State<PathBuf>) -> Result<Json<PublicReport>, StatusCode> {
    let Json(mut report) = get_report(State(db)).await?;
    report
        .models
        .retain(|model| model.samples >= MIN_SAMPLES_FOR_WEIGHTS);
    Ok(Json(report))
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::body::Body;
    use axum::http::Request;
    use tower::ServiceExt;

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

        let _router = router(db.clone()).unwrap();
        let connection = Connection::open(db).unwrap();
        let report = compute_report(&connection).unwrap();
        assert_eq!(report.total_samples, 1);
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
            .merge(router(dir.path().join("carcara.db")).unwrap());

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

        let req = Request::builder()
            .method("POST")
            .uri("/v1/samples")
            .header("content-type", "application/json")
            .body(Body::from(payload.to_string()))
            .unwrap();
        let resp = app.clone().oneshot(req).await.unwrap();
        assert_eq!(resp.status(), StatusCode::OK);

        // Second identical post is deduplicated
        let req2 = Request::builder()
            .method("POST")
            .uri("/v1/samples")
            .header("content-type", "application/json")
            .body(Body::from(payload.to_string()))
            .unwrap();
        let resp2 = app.clone().oneshot(req2).await.unwrap();
        assert_eq!(resp2.status(), StatusCode::OK);

        let report_req = Request::builder()
            .uri("/v1/report.json")
            .body(Body::empty())
            .unwrap();
        let report_resp = app.clone().oneshot(report_req).await.unwrap();
        assert_eq!(report_resp.status(), StatusCode::OK);
        let body = axum::body::to_bytes(report_resp.into_body(), MAX_BODY_BYTES)
            .await
            .unwrap();
        let report: serde_json::Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(report["total_samples"], 1);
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
