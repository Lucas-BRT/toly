mod api;
mod auth;
mod fit;
mod model;
mod source;
mod store;
mod views;

use axum::{
    Router,
    routing::{get, post},
};
use source::TelemetryService;
use std::path::PathBuf;
use store::TelemetryStore;
use tower_http::{cors::CorsLayer, limit::RequestBodyLimitLayer, trace::TraceLayer};

/// Maximum HTTP request body size accepted by telemetry endpoints (512 KiB).
const MAX_BODY_BYTES: usize = 512 * 1024;

pub(crate) fn router(
    db: PathBuf,
    token: Option<&str>,
    upstream: Option<&str>,
) -> anyhow::Result<Router> {
    let service = if let Some(base_url) = upstream {
        tracing::info!(upstream = %base_url, "telemetry running in real-time upstream mode");
        TelemetryService::upstream(base_url.to_owned(), token)
    } else {
        let store = TelemetryStore::initialize(db)?;
        TelemetryService::local(store, token)
    };

    Ok(Router::new()
        .route("/quota", get(views::quota_page))
        .route("/quota/partial", get(views::quota_partial))
        .route("/v1/samples", post(api::ingest_samples))
        .route("/v1/report.json", get(api::get_report))
        .route("/v1/weights.json", get(api::get_weights))
        .layer(RequestBodyLimitLayer::new(MAX_BODY_BYTES))
        .layer(CorsLayer::permissive())
        .layer(TraceLayer::new_for_http())
        .with_state(service))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::telemetry::store::MAX_STORED_SAMPLES;
    use axum::body::Body;
    use axum::http::{Request, StatusCode, header};
    use rusqlite::Connection;
    use tower::ServiceExt;

    const CREATE_SCHEMA: &str = include_str!("../../migrations/0001_init.sql");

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

    async fn get_text(app: &Router, path: &str, htmx: bool) -> String {
        let mut builder = Request::builder().uri(path);
        if htmx {
            builder = builder.header("HX-Request", "true");
        }
        let response = app
            .clone()
            .oneshot(builder.body(Body::empty()).unwrap())
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        let body = axum::body::to_bytes(response.into_body(), MAX_BODY_BYTES)
            .await
            .unwrap();
        String::from_utf8(body.to_vec()).unwrap()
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
    fn startup_migrates_legacy_carcara_db_and_preserves_samples() {
        let dir = tempfile::tempdir().unwrap();
        let legacy_db = dir.path().join("carcara.db");
        let target_db = dir.path().join("toly-metrics.db");
        let connection = Connection::open(&legacy_db).unwrap();
        connection.pragma_update(None, "journal_mode", "WAL").unwrap();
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

        let _router = router(target_db.clone(), None, None).unwrap();
        assert!(!legacy_db.exists());
        assert!(target_db.exists());
        let connection = Connection::open(target_db).unwrap();
        let report = TelemetryStore::compute_report(&connection, false).unwrap();
        assert_eq!(report.total_samples, 1);
        assert_eq!(
            TelemetryStore::compute_report(&connection, true)
                .unwrap()
                .total_samples,
            0
        );
        assert_eq!(report.models[0].window_name, "5h");
        let hash: String = connection
            .query_row("SELECT sample_hash FROM quota_samples", [], |row| {
                row.get(0)
            })
            .unwrap();
        assert_eq!(hash, "legacy-hash");
    }

    #[tokio::test]
    async fn ingest_deduplicates_reports_weights_and_renders_htmx_views() {
        let dir = tempfile::tempdir().unwrap();
        let app = crate::mirror::router_with_data(dir.path().join("releases"))
            .unwrap()
            .merge(crate::assets::router())
            .merge(router(dir.path().join("toly-metrics.db"), Some("test-token"), None).unwrap());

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

        let full_page = get_text(&app, "/quota", false).await;
        assert!(full_page.contains("<!doctype html>"));
        assert!(full_page.contains("gemini-4-neon-low"));
        assert!(full_page.contains("/assets/htmx.min.js"));

        let partial = get_text(&app, "/quota?window=5h&provider=agy", true).await;
        assert!(!partial.contains("<!doctype html>"));
        assert!(partial.contains("id=\"quota-report\""));
        assert!(partial.contains("gemini-4-neon-low"));

        let connection = Connection::open(dir.path().join("toly-metrics.db")).unwrap();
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
