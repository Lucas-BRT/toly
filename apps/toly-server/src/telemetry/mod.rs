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
    upstream: Option<&str>,
) -> anyhow::Result<TelemetryService> {
    if let Some(base_url) = upstream {
        tracing::info!(upstream = %base_url, "telemetry running in real-time upstream mode");
        Ok(TelemetryService::upstream(base_url.to_owned()))
    } else {
        let store = TelemetryStore::initialize(db).await?;
        Ok(TelemetryService::local(store))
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
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(payload.to_string()))
            .unwrap();
        json_response(app, request).await
    }

    #[tokio::test]
    async fn startup_gives_stored_claude_windows_canonical_names() {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("toly-metrics.db");
        drop(TelemetryStore::initialize(db.clone()).await.unwrap());
        let mut connection =
            SqliteConnection::connect_with(&SqliteConnectOptions::new().filename(&db))
                .await
                .unwrap();
        for (hash, window) in [
            ("a", "current session"),
            ("b", "current week (all models)"),
            ("c", "current week (opus)"),
            ("d", "300m"),
        ] {
            sqlx::query(
                "INSERT INTO quota_samples (sample_hash, received_at, toly_version, parser_revision,
                    provider, model, plan_kind, window_name, bucket, quota_delta_pct, uncached_input,
                    cache_read, cache_write, output_tokens, turns_delta, peak_context_tokens,
                    cold_miss_turns, compactions_in_interval, single_model)
                 VALUES (?1, '2026-12-06', '0.7.0', 2, 'claude', 'claude-opus-5-5', 'subscription',
                    ?2, 'default', 1, 1000, 0, 0, 10, 1, 0, 0, 0, 1)",
            )
            .bind(hash)
            .bind(window)
            .execute(&mut connection)
            .await
            .unwrap();
        }
        connection.close().await.unwrap();

        drop(TelemetryStore::initialize(db.clone()).await.unwrap());
        let mut connection =
            SqliteConnection::connect_with(&SqliteConnectOptions::new().filename(&db))
                .await
                .unwrap();
        let names: Vec<String> =
            sqlx::query_scalar("SELECT window_name FROM quota_samples ORDER BY sample_hash")
                .fetch_all(&mut connection)
                .await
                .unwrap();
        assert_eq!(names, ["5h", "weekly", "weekly-opus", "5h"]);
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

    fn sample_agy_payload(interval_key: &str) -> serde_json::Value {
        serde_json::json!({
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
                    "interval_key": interval_key
                }
            ]
        })
    }

    async fn seed_capacity_rows(db_path: &std::path::Path) {
        let mut connection =
            SqliteConnection::connect_with(&SqliteConnectOptions::new().filename(db_path))
                .await
                .unwrap();
        sqlx::query(
            "INSERT INTO quota_samples (
                    sample_hash, received_at, toly_version, parser_revision,
                    provider, model, plan_kind, window_name, bucket, quota_delta_pct,
                    uncached_input, cache_read, cache_write, output_tokens, turns_delta,
                    peak_context_tokens, cold_miss_turns, compactions_in_interval,
                    single_model, authenticated, effort,
                    quota_delta_hundredths, reasoning_output, plan_tier
             )
             SELECT 'fixture-' || value, received_at, toly_version, parser_revision,
                    provider, model, plan_kind, window_name, bucket, quota_delta_pct,
                    uncached_input, cache_read, cache_write, output_tokens, turns_delta,
                    peak_context_tokens, cold_miss_turns, compactions_in_interval,
                    single_model, authenticated, effort,
                    quota_delta_hundredths, reasoning_output, plan_tier
             FROM (SELECT * FROM quota_samples LIMIT 1) CROSS JOIN (
                 WITH RECURSIVE sequence(value) AS (
                     SELECT 1 UNION ALL SELECT value + 1 FROM sequence WHERE value < ?1
                 ) SELECT value FROM sequence
             )",
        )
        .bind(i64::try_from(MAX_STORED_SAMPLES).unwrap())
        .execute(&mut connection)
        .await
        .unwrap();
        connection.close().await.unwrap();
    }

    #[tokio::test]
    async fn ingest_dedup_updates_report_openapi_health_and_install() {
        let dir = tempfile::tempdir().unwrap();
        let db_path = dir.path().join("toly-metrics.db");
        let service = init_service(db_path, None).await.unwrap();
        let mut updates = service.subscribe_updates();
        let mirror = MirrorState::with_data_dir(dir.path().join("releases")).unwrap();
        let app = build_router(service, mirror, RateLimiters::new(60, 120, 1_000));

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
        assert_eq!(post_samples(&app, &anon_payload).await["accepted"], 1);
        assert!(updates.try_recv().is_ok());

        // First upload accepted & broadcasts update; second upload deduplicated
        let payload = sample_agy_payload("2026-12-05T07:00");
        assert_eq!(post_samples(&app, &payload).await["accepted"], 1);
        assert!(updates.try_recv().is_ok());
        assert_eq!(post_samples(&app, &payload).await["duplicates"], 1);

        // Report and weights both count accepted samples
        let report = get_json(&app, "/v1/report.json").await;
        assert_eq!(report["total_samples"], 2);
        assert_eq!(get_json(&app, "/v1/weights.json").await["total_samples"], 2);

        // OpenAPI 3.1 spec
        let openapi = get_json(&app, "/openapi.json").await;
        assert_eq!(openapi["info"]["title"], "Toly Server API");
        assert!(openapi["paths"]["/v1/samples"]["post"].is_object());
        assert!(openapi["paths"]["/v1/report.json"]["get"].is_object());
        assert!(openapi["components"]["securitySchemes"]["bearer"].is_object());

        // Health and install.sh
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
    }

    #[tokio::test]
    async fn capacity_rotation_keeps_newest_samples_and_serves_cached_report() {
        let dir = tempfile::tempdir().unwrap();
        let db_path = dir.path().join("toly-metrics.db");
        let service = init_service(db_path.clone(), None).await.unwrap();
        let mirror = MirrorState::with_data_dir(dir.path().join("releases")).unwrap();
        let app = build_router(service, mirror, RateLimiters::new(60, 120, 1_000));

        assert_eq!(
            post_samples(&app, &sample_agy_payload("2026-12-05T07:00")).await["accepted"],
            1
        );
        let report = get_json(&app, "/v1/report.json").await;

        // Fill the store to its limit: a new sample still gets in and the oldest goes.
        seed_capacity_rows(&db_path).await;

        // Cached report still returned within TTL
        assert_eq!(get_json(&app, "/v1/report.json").await, report);

        let full = post_samples(&app, &sample_agy_payload("2026-12-05T08:00")).await;
        assert_eq!(full["accepted"], 1);
        assert_eq!(full["at_capacity"], 0);
        let mut connection =
            SqliteConnection::connect_with(&SqliteConnectOptions::new().filename(&db_path))
                .await
                .unwrap();
        let stored: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM quota_samples")
            .fetch_one(&mut connection)
            .await
            .unwrap();
        assert_eq!(stored, i64::try_from(MAX_STORED_SAMPLES).unwrap());
        let newest: String =
            sqlx::query_scalar("SELECT sample_hash FROM quota_samples ORDER BY rowid DESC LIMIT 1")
                .fetch_one(&mut connection)
                .await
                .unwrap();
        assert!(!newest.starts_with("fixture-"), "{newest}");
    }

    #[tokio::test]
    async fn rate_limiter_returns_429_when_exceeded() {
        let dir = tempfile::tempdir().unwrap();
        let service = init_service(dir.path().join("toly-metrics.db"), None)
            .await
            .unwrap();
        let mirror = MirrorState::with_data_dir(dir.path().join("releases")).unwrap();
        let limiters = RateLimiters::new(1, 1, 1_000);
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

    #[tokio::test]
    async fn a_precise_sub_percent_drop_is_kept_with_tier_and_only_the_arrival_day() {
        let dir = tempfile::tempdir().unwrap();
        let db_path = dir.path().join("toly-metrics.db");
        let service = init_service(db_path.clone(), None).await.unwrap();
        let mirror = MirrorState::with_data_dir(dir.path().join("releases")).unwrap();
        let app = build_router(service, mirror, RateLimiters::new(60, 120, 1_000));
        let payload = serde_json::json!({"samples": [{
            "toly_version": "0.7.0", "provider": "claude", "model": "claude-opus-5-5",
            "plan_kind": "subscription", "plan_tier": "max", "window_name": "5h",
            "quota_delta_pct": 0, "quota_delta_hundredths": 37,
            "uncached_input": 1_000, "cache_read": 90_000, "output_tokens": 800,
            "reasoning_output": 120, "turns_delta": 3, "interval_key": "9f1c2e7a5b3d4c11"
        }]});
        assert_eq!(post_samples(&app, &payload).await["accepted"], 1);

        let mut connection =
            SqliteConnection::connect_with(&SqliteConnectOptions::new().filename(&db_path))
                .await
                .unwrap();
        let (hundredths, reasoning, tier, received): (i64, i64, String, String) = sqlx::query_as(
            "SELECT quota_delta_hundredths, reasoning_output, plan_tier, received_at FROM quota_samples",
        )
        .fetch_one(&mut connection)
        .await
        .unwrap();
        assert_eq!((hundredths, reasoning, tier.as_str()), (37, 120, "max"));
        assert_eq!(received.len(), "2026-12-06".len(), "{received}");

        let report = get_json(&app, "/v1/report.json").await;
        assert!((report["models"][0]["total_quota_pct"].as_f64().unwrap() - 0.37).abs() < 1e-9);
    }

    #[tokio::test]
    async fn daily_budget_counts_accepted_samples_per_client_and_resends_are_free() {
        let dir = tempfile::tempdir().unwrap();
        let service = init_service(dir.path().join("toly-metrics.db"), None)
            .await
            .unwrap();
        let mirror = MirrorState::with_data_dir(dir.path().join("releases")).unwrap();
        let app = build_router(service, mirror, RateLimiters::new(60, 120, 2));
        let sample = |turns: u64| {
            serde_json::json!({
                "toly_version": "0.7.0", "provider": "codex", "model": "gpt-6.2-sol",
                "effort": "low", "plan_kind": "subscription", "window_name": "5h",
                "bucket": "default", "quota_delta_pct": 1, "uncached_input": 1_000,
                "cache_read": 10_000, "cache_write": 0, "output_tokens": 100,
                "turns_delta": turns, "single_model": true
            })
        };
        let upload = |client: &'static str, samples: Vec<serde_json::Value>| {
            Request::builder()
                .method("POST")
                .uri("/v1/samples")
                .header(header::CONTENT_TYPE, "application/json")
                .header("x-forwarded-for", client)
                .body(Body::from(
                    serde_json::json!({ "samples": samples }).to_string(),
                ))
                .unwrap()
        };

        // Three new samples against a budget of two: one waits for a later upload.
        let first = json_response(
            &app,
            upload("203.0.113.20", vec![sample(1), sample(2), sample(3)]),
        )
        .await;
        assert_eq!(first["accepted"], 2);
        assert_eq!(first["over_daily_limit"], 1);

        // With the budget spent, the same client is refused before any work.
        let refused = app.handle(upload("203.0.113.20", vec![sample(4)])).await;
        assert_eq!(refused.status(), StatusCode::TOO_MANY_REQUESTS);

        // Another client has its own budget, and an anonymous re-send of a stored
        // anonymous sample is a duplicate that spends none of it.
        let other = json_response(&app, upload("203.0.113.21", vec![sample(1), sample(3)])).await;
        assert_eq!(other["duplicates"], 1);
        assert_eq!(other["accepted"], 1);
        assert_eq!(get_json(&app, "/v1/report.json").await["total_samples"], 3);
    }

    fn test_window_key(provider_id: &str, window: &str, reset_secs: i64) -> String {
        use sha2::Digest as _;
        let rounded = (reset_secs + 300).div_euclid(600) * 600;
        let mut h = sha2::Sha256::new();
        h.update(format!("toly-window-v1|claude|{provider_id}|{window}|{rounded}").as_bytes());
        hex::encode(h.finalize())
    }

    fn window_drop_row(
        window_key: &str,
        before: i64,
        after: i64,
        uncached: i64,
        turns: i64,
        key: &str,
    ) -> serde_json::Value {
        serde_json::json!({
            "toly_version": "0.9.0",
            "provider": "claude",
            "model": "claude-sonnet-4-6",
            "effort": "",
            "plan_kind": "subscription",
            "window_name": "5h",
            "bucket": "default",
            "quota_before_hundredths": before,
            "quota_after_hundredths": after,
            "quota_delta_pct": (before - after) / 100,
            "quota_delta_hundredths": before - after,
            "uncached_input": uncached,
            "cache_read": 10_000,
            "cache_write": 0,
            "output_tokens": 500,
            "turns_delta": turns,
            "single_model": true,
            "interval_key": key,
            "window_key": window_key,
        })
    }

    #[tokio::test]
    async fn window_key_merges_same_reset_period_and_isolates_distinct_reset_periods() {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("toly-metrics.db");
        let service = init_service(db.clone(), None).await.unwrap();
        let mirror = MirrorState::with_data_dir(dir.path().join("releases")).unwrap();
        let app = build_router(service, mirror, RateLimiters::new(60, 120, 500));

        let reset_p1 = 1_800_000_000_i64;
        let key_p1_m1 = test_window_key("acct-1", "5h", reset_p1 - 120);
        let key_p1_m2 = test_window_key("acct-1", "5h", reset_p1 + 180);
        let key_p2 = test_window_key("acct-1", "5h", reset_p1 + 5 * 3_600);
        let key_p3 = test_window_key("acct-1", "5h", reset_p1 + 10 * 3_600);
        assert_eq!(key_p1_m1, key_p1_m2);
        assert_ne!(key_p1_m1, key_p2);
        assert_ne!(key_p1_m1, key_p3);
        assert_ne!(key_p2, key_p3);

        let machine_a = window_drop_row(&key_p1_m1, 9_000, 8_500, 1_000, 3, "m1-drop1");
        let machine_b = window_drop_row(&key_p1_m2, 9_000, 8_500, 2_000, 4, "m2-drop1");
        let adjacent = window_drop_row(&key_p1_m1, 8_500, 8_000, 1_500, 2, "m1-drop2");
        let overlap_1 = window_drop_row(&key_p1_m1, 7_000, 6_500, 1_000, 3, "m1-ov1");
        let overlap_2 = window_drop_row(&key_p1_m1, 6_800, 6_200, 1_200, 3, "m2-ov2");
        let next_period_same = window_drop_row(&key_p2, 9_000, 8_500, 900, 2, "p2-drop1");
        let third_period_overlap = window_drop_row(&key_p3, 8_800, 8_200, 700, 2, "p3-drop1");
        let mut standalone = window_drop_row("", 9_000, 8_500, 800, 2, "standalone-1");
        standalone["account_hash"] = serde_json::json!("c".repeat(64));

        let resp = post_samples(
            &app,
            &serde_json::json!({
                "samples": [
                    machine_a,
                    machine_b.clone(),
                    adjacent,
                    overlap_1,
                    overlap_2,
                    next_period_same,
                    third_period_overlap,
                    standalone,
                ]
            }),
        )
        .await;
        assert_eq!(resp["accepted"], 8);

        // Retrying machine_b must be detected as a duplicate and not merged a second time.
        let retry = post_samples(&app, &serde_json::json!({ "samples": [machine_b] })).await;
        assert_eq!(retry["duplicates"], 1);
        assert_eq!(retry["accepted"], 0);

        let mut conn = SqliteConnection::connect_with(&SqliteConnectOptions::new().filename(&db))
            .await
            .unwrap();
        let query_drop = "SELECT uncached_input, turns_delta, overlap_excluded
             FROM quota_samples
             WHERE window_key = ?1 AND quota_before_hundredths = 9000 AND quota_after_hundredths = 8500";
        let p1_row: (i64, i64, i64) = sqlx::query_as(query_drop)
            .bind(&key_p1_m1)
            .fetch_one(&mut conn)
            .await
            .unwrap();
        assert_eq!(p1_row, (3_000, 7, 0));

        let p2_row: (i64, i64, i64) = sqlx::query_as(query_drop)
            .bind(&key_p2)
            .fetch_one(&mut conn)
            .await
            .unwrap();
        assert_eq!(p2_row, (900, 2, 0));

        let excluded_count: i64 =
            sqlx::query_scalar("SELECT COUNT(*) FROM quota_samples WHERE overlap_excluded = 1")
                .fetch_one(&mut conn)
                .await
                .unwrap();
        assert_eq!(excluded_count, 2);

        let report = get_json(&app, "/v1/report.json").await;
        assert_eq!(report["total_samples"], 5);
        assert_eq!(report["total_turns"], 15);
    }

    #[tokio::test]
    async fn fits_weighted_median_factor_excludes_outliers_and_keeps_weights_json_compatible() {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("toly-metrics.db");
        let service = init_service(db, None).await.unwrap();
        let mirror = MirrorState::with_data_dir(dir.path().join("releases")).unwrap();
        let app = build_router(service, mirror, RateLimiters::new(60, 120, 500));

        let priced = |delta_h: i64, cost: f64, key: &str| {
            serde_json::json!({
                "toly_version": "0.9.0",
                "provider": "claude",
                "model": "claude-sonnet-4-6",
                "effort": "high",
                "plan_kind": "subscription",
                "window_name": "5h",
                "bucket": "default",
                "quota_delta_pct": delta_h / 100,
                "quota_delta_hundredths": delta_h,
                "uncached_input": 10_000,
                "cache_read": 50_000,
                "cache_write": 0,
                "output_tokens": 1_000,
                "turns_delta": 4,
                "single_model": true,
                "interval_key": key,
                "api_cost_usd": cost,
            })
        };

        // Ratios: 200, 210, 220, and one outlier at 1500 (> 3 * median).
        let resp = post_samples(
            &app,
            &serde_json::json!({
                "samples": [
                    priced(200, 1.0, "s1"),
                    priced(420, 2.0, "s2"),
                    priced(220, 1.0, "s3"),
                    priced(1_500, 1.0, "s4-outlier"),
                ]
            }),
        )
        .await;
        assert_eq!(resp["accepted"], 4);

        let weights = get_json(&app, "/v1/weights.json").await;
        let model = &weights["models"][0];
        // Backward-compatible fields are preserved and legacy 3-weight ratios marked unready.
        assert_eq!(model["weights_ready"], false);
        assert!(model["cache_read_ratio"].is_number());
        assert!(model["output_ratio"].is_number());
        assert!(model["uncached_pct_per_mtok"].is_number());
        // Weighted median of inliers (200 w=1, 210 w=2, 220 w=1) is 210 hundredths/$.
        assert!((model["quota_hundredths_per_usd"].as_f64().unwrap() - 210.0).abs() < 1e-6);
        assert_eq!(model["factor_samples"], 3);
        assert_eq!(model["outliers_excluded"], 1);

        let report = get_json(&app, "/v1/report.json").await;
        assert!(
            (report["models"][0]["quota_hundredths_per_usd"]
                .as_f64()
                .unwrap()
                - 210.0)
                .abs()
                < 1e-6
        );
        assert_eq!(report["models"][0]["outliers_excluded"], 1);
    }
}
