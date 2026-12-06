pub(crate) mod api;
pub(crate) mod auth;
mod fit;
pub(crate) mod model;
pub(crate) mod source;
pub(crate) mod store;
pub(crate) mod views;

use source::TelemetryService;
use std::path::PathBuf;
use store::TelemetryStore;

pub(crate) async fn init_service(
    db: PathBuf,
    token: Option<&str>,
    upstream: Option<&str>,
) -> anyhow::Result<TelemetryService> {
    if let Some(base_url) = upstream {
        tracing::info!(upstream = %base_url, "telemetry running in real-time upstream mode");
        Ok(TelemetryService::upstream(base_url.to_owned(), token))
    } else {
        let store = TelemetryStore::initialize(db).await?;
        Ok(TelemetryService::local(store, token))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        build_router, mirror::MirrorState, rate_limit::RateLimiters,
        telemetry::store::MAX_STORED_SAMPLES,
    };
    use sqlx::{
        Connection as _, SqliteConnection,
        sqlite::{SqliteConnectOptions, SqliteJournalMode},
    };
    use topcoat::router::{Body, Router, StatusCode, header, request::Request};

    const CREATE_SCHEMA: &str = include_str!("../../migrations/0001_init.sql");

    async fn read_body_bytes(response: topcoat::router::response::Response) -> Vec<u8> {
        use topcoat::router::request::{Bytes, FromRequest};
        Bytes::from_request(&topcoat::context::Cx::new(), response.into_body())
            .await
            .expect("collect response body")
            .to_vec()
    }

    async fn json_response(app: &Router, request: Request) -> serde_json::Value {
        let response = app.handle(request).await;
        assert_eq!(response.status(), StatusCode::OK);
        let body = read_body_bytes(response).await;
        serde_json::from_slice(&body).expect("parse json response")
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

    #[tokio::test]
    async fn startup_migrates_legacy_carcara_db_and_preserves_samples() {
        let dir = tempfile::tempdir().unwrap();
        let legacy_db = dir.path().join("carcara.db");
        let target_db = dir.path().join("toly-metrics.db");
        let mut connection = SqliteConnection::connect_with(
            &SqliteConnectOptions::new()
                .filename(&legacy_db)
                .create_if_missing(true)
                .journal_mode(SqliteJournalMode::Wal),
        )
        .await
        .unwrap();
        sqlx::raw_sql(CREATE_SCHEMA)
            .execute(&mut connection)
            .await
            .unwrap();
        sqlx::raw_sql(
            "INSERT INTO quota_samples VALUES (
                'legacy-hash', '2026-12-05', '0.7.0', 2, 'codex', 'gpt',
                'subscription', '300m', 'default', 4, 1000, 0, 0, 0, 1, 0, 0, 0, 1
            )",
        )
        .execute(&mut connection)
        .await
        .unwrap();
        connection.close().await.unwrap();

        let store = TelemetryStore::initialize(target_db.clone()).await.unwrap();
        assert!(!legacy_db.exists());
        assert!(target_db.exists());

        let report = store.compute_report().await.unwrap();
        assert_eq!(report.total_samples, 1);
        assert_eq!(report.models[0].effort, "");
        assert_eq!(report.models[0].window_name, "5h");

        let mut connection =
            SqliteConnection::connect_with(&SqliteConnectOptions::new().filename(&target_db))
                .await
                .unwrap();
        let hash: String = sqlx::query_scalar("SELECT sample_hash FROM quota_samples")
            .fetch_one(&mut connection)
            .await
            .unwrap();
        assert_eq!(hash, "legacy-hash");
    }

    #[tokio::test]
    #[allow(clippy::too_many_lines, reason = "one end-to-end scenario")]
    async fn ingest_dedup_capacity_openapi_mirror_health_and_rate_limit() {
        let dir = tempfile::tempdir().unwrap();
        let db_path = dir.path().join("toly-metrics.db");
        let service = init_service(db_path.clone(), Some("test-token"), None)
            .await
            .unwrap();
        let mut updates = service.subscribe_updates();
        let mirror = MirrorState::with_data_dir(dir.path().join("releases")).unwrap();
        let limiters = RateLimiters::new(60, 120);
        let app = build_router(service, mirror, limiters);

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

        // Wrong bearer token -> 401
        let bad_auth = Request::builder()
            .method("POST")
            .uri("/v1/samples")
            .header(header::AUTHORIZATION, "Bearer wrong-token")
            .body(Body::empty())
            .unwrap();
        assert_eq!(
            app.handle(bad_auth).await.status(),
            StatusCode::UNAUTHORIZED
        );

        // Anonymous opt-in upload (no Authorization header) -> 200
        let anon_payload = serde_json::json!({
            "samples": [{
                "record_id": "rec-anon",
                "toly_version": "0.7.0",
                "provider": "agy",
                "model": "gemini-4-neon-high",
                "plan_kind": "pro",
                "window_name": "5h",
                "bucket": "default",
                "quota_before_pct": 100,
                "quota_after_pct": 98,
                "quota_delta_pct": 2,
                "uncached_input": 500,
                "cache_read": 2_000,
                "cache_write": 0,
                "output_tokens": 300,
                "turns_delta": 1,
                "single_model": true
            }]
        });
        let anon_req = Request::builder()
            .method("POST")
            .uri("/v1/samples")
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(anon_payload.to_string()))
            .unwrap();
        assert_eq!(app.handle(anon_req).await.status(), StatusCode::OK);
        assert!(updates.try_recv().is_ok());

        // First upload accepted & broadcasts update; second upload deduplicated
        assert_eq!(post_samples(&app, &payload).await["accepted"], 1);
        assert!(updates.try_recv().is_ok());
        assert_eq!(post_samples(&app, &payload).await["duplicates"], 1);

        // Report and weights both count anonymous + authenticated samples
        let report = get_json(&app, "/v1/report.json").await;
        assert_eq!(report["total_samples"], 2);
        assert_eq!(get_json(&app, "/v1/weights.json").await["total_samples"], 2);

        // OpenAPI 3.1 spec
        let openapi = get_json(&app, "/openapi.json").await;
        assert_eq!(openapi["info"]["title"], "Toly Server API");
        assert!(openapi["paths"]["/v1/samples"]["post"].is_object());
        assert!(openapi["paths"]["/v1/report.json"]["get"].is_object());
        assert!(openapi["components"]["securitySchemes"]["bearer"].is_object());

        // Health, landing, quota, and install.sh
        let health_res = app
            .handle(
                Request::builder()
                    .uri("/health")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await;
        assert_eq!(health_res.status(), StatusCode::OK);
        assert_eq!(read_body_bytes(health_res).await, b"ok");

        let install_res = app
            .handle(
                Request::builder()
                    .uri("/install.sh")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await;
        assert_eq!(install_res.status(), StatusCode::OK);

        // Fill to MAX_STORED_SAMPLES and verify at_capacity behavior
        let mut connection =
            SqliteConnection::connect_with(&SqliteConnectOptions::new().filename(&db_path))
                .await
                .unwrap();
        sqlx::query(
            "INSERT INTO quota_samples
             SELECT 'fixture-' || value, received_at, toly_version, parser_revision,
                    provider, model, plan_kind, window_name, bucket, quota_delta_pct,
                    uncached_input, cache_read, cache_write, output_tokens, turns_delta,
                    peak_context_tokens, cold_miss_turns, compactions_in_interval,
                    single_model, authenticated, effort
             FROM (SELECT * FROM quota_samples LIMIT 1) CROSS JOIN (
                 WITH RECURSIVE sequence(value) AS (
                     SELECT 1 UNION ALL SELECT value + 1 FROM sequence WHERE value < ?1
                 ) SELECT value FROM sequence
             )",
        )
        .bind(i64::try_from(MAX_STORED_SAMPLES - 2).unwrap())
        .execute(&mut connection)
        .await
        .unwrap();
        connection.close().await.unwrap();

        // Cached report still returned within TTL
        assert_eq!(get_json(&app, "/v1/report.json").await, report);

        let mut fresh_payload = payload;
        fresh_payload["samples"][0]["interval_key"] = serde_json::json!("2026-12-05T08:00");
        let at_capacity = post_samples(&app, &fresh_payload).await;
        assert_eq!(at_capacity["at_capacity"], 1);
        assert_eq!(at_capacity["accepted"], 0);
    }

    #[tokio::test]
    async fn rate_limiter_returns_429_when_exceeded() {
        let dir = tempfile::tempdir().unwrap();
        let service = init_service(dir.path().join("toly-metrics.db"), Some("tok"), None)
            .await
            .unwrap();
        let mirror = MirrorState::with_data_dir(dir.path().join("releases")).unwrap();
        let limiters = RateLimiters::new(1, 1);
        let app = build_router(service, mirror, limiters);

        let first = app
            .handle(
                Request::builder()
                    .uri("/v1/report.json")
                    .header("x-forwarded-for", "203.0.113.10")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await;
        assert_eq!(first.status(), StatusCode::OK);

        let second = app
            .handle(
                Request::builder()
                    .uri("/v1/report.json")
                    .header("x-forwarded-for", "203.0.113.10")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await;
        assert_eq!(second.status(), StatusCode::TOO_MANY_REQUESTS);
    }
}
