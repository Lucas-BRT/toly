use crate::telemetry::{
    fit::{FitRow, fit_nnls_weights},
    model::{
        IngestBatch, IngestResponse, ModelWeightReport, PublicReport, QuotaSampleIn,
        confidence_label, normalize_window,
    },
};
use anyhow::Context;
use chrono::Utc;
use sqlx::{
    Connection as _, SqliteConnection, SqlitePool,
    sqlite::{SqliteConnectOptions, SqliteJournalMode},
};
use std::{
    collections::BTreeMap,
    ffi::OsStr,
    fs,
    path::{Path, PathBuf},
};

const TELEMETRY_DB_FILE: &str = "toly-metrics.db";
const LEGACY_TELEMETRY_DB_FILE: &str = "carcara.db";

/// Maximum retained rows before fresh uploads are rejected.
pub(crate) const MAX_STORED_SAMPLES: usize = 10_000;
/// Total number of newest eligible rows used by each report.
const MAX_REPORT_SAMPLES: usize = 1_000;
/// Threshold below which uncached weight is treated as zero for ratio calculation.
const RATIO_EPSILON: f64 = 1e-6;
/// Scale factor converting raw token counts into millions of tokens.
const TOKENS_PER_MILLION: f64 = 1e6;

const CREATE_SCHEMA: &str = include_str!("../../migrations/0001_init.sql");
const NORMALIZE_WINDOWS: &str = include_str!("../../migrations/0002_normalize_windows.sql");
const PRECISE_QUOTA_AND_DAY_ONLY: &str =
    include_str!("../../migrations/0003_precise_quota_and_day_only.sql");

type ReportRow = (String, String, String, String, i64, i64, i64, i64, i64);

/// SQLite-backed store for anonymized quota samples.
#[derive(Clone)]
pub(crate) struct TelemetryStore {
    pool: SqlitePool,
}

impl TelemetryStore {
    pub(crate) async fn initialize(path: PathBuf) -> anyhow::Result<Self> {
        if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
            fs::create_dir_all(parent)
                .with_context(|| format!("create telemetry directory {}", parent.display()))?;
        }
        migrate_legacy_db_if_needed(&path).await?;

        let options = SqliteConnectOptions::new()
            .filename(&path)
            .create_if_missing(true)
            .journal_mode(SqliteJournalMode::Wal);
        let pool = SqlitePool::connect_with(options)
            .await
            .with_context(|| format!("connect SQLite telemetry store at {}", path.display()))?;
        ensure_sqlite_schema(&pool).await?;

        Ok(Self { pool })
    }

    pub(crate) async fn insert_batch(
        &self,
        batch: &IngestBatch,
        authenticated: bool,
        mut budget: u32,
    ) -> anyhow::Result<IngestResponse> {
        // The day only: an exact arrival time would show when people work.
        let now = Utc::now().format("%Y-%m-%d").to_string();
        let mut accepted = 0_usize;
        let mut duplicates = 0_usize;
        let mut rejected = 0_usize;
        let mut at_capacity = 0_usize;
        let mut over_daily_limit = 0_usize;

        let mut tx = self
            .pool
            .begin()
            .await
            .context("begin telemetry ingest transaction")?;
        let existing_count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM quota_samples")
            .fetch_one(&mut *tx)
            .await
            .context("count stored quota samples")?;
        let existing_count = usize::try_from(existing_count).unwrap_or(0);
        let mut remaining = MAX_STORED_SAMPLES.saturating_sub(existing_count);

        for sample in &batch.samples {
            if sample.validate().is_err() {
                rejected += 1;
                continue;
            }
            let hash = sample.dedup_hash();
            let existing: Option<i64> = sqlx::query_scalar(
                "SELECT authenticated FROM quota_samples WHERE sample_hash = ?1",
            )
            .bind(&hash)
            .fetch_optional(&mut *tx)
            .await
            .context("lookup existing quota sample")?;

            match existing {
                // Only an authenticated copy replaces a stored anonymous one; anything
                // else is a re-send, which clients do on every upload.
                Some(stored) if stored != 0 || !authenticated => {
                    duplicates += 1;
                    continue;
                }
                _ if budget == 0 => {
                    over_daily_limit += 1;
                    continue;
                }
                Some(_) => {
                    sqlx::query("DELETE FROM quota_samples WHERE sample_hash = ?1")
                        .bind(&hash)
                        .execute(&mut *tx)
                        .await
                        .context("replace unauthenticated quota sample")?;
                    remaining += 1;
                }
                None if remaining == 0 => {
                    at_capacity += 1;
                    continue;
                }
                None => {}
            }

            insert_sample(&mut tx, &hash, &now, sample, authenticated).await?;

            remaining = remaining.saturating_sub(1);
            budget -= 1;
            accepted += 1;
        }

        tx.commit()
            .await
            .context("commit telemetry ingest transaction")?;

        Ok(IngestResponse {
            accepted,
            duplicates,
            rejected,
            at_capacity,
            over_daily_limit,
        })
    }

    #[allow(clippy::cast_precision_loss)]
    /// Fits every single-model sample, anonymous or not: in an open-source client an upload token
    /// cannot stay secret, so `authenticated` is kept as provenance only.
    pub(crate) async fn compute_report(&self) -> anyhow::Result<PublicReport> {
        type FitGroup = Vec<(FitRow, i64, i64)>;

        let sql = "SELECT provider, model, effort, window_name, quota_delta_hundredths, uncached_input, cache_read, output_tokens, turns_delta
             FROM quota_samples
             WHERE single_model = 1
             ORDER BY rowid DESC
             LIMIT ?1";

        let limit = i64::try_from(MAX_REPORT_SAMPLES).unwrap_or(i64::MAX);
        let rows: Vec<ReportRow> = sqlx::query_as(sql)
            .bind(limit)
            .fetch_all(&self.pool)
            .await
            .context("query quota samples for report")?;

        let mut grouped: BTreeMap<_, FitGroup> = BTreeMap::new();
        let mut total_turns = 0_i64;
        let total_samples = rows.len();
        for (
            provider,
            model,
            effort,
            window_name,
            quota_delta_hundredths,
            uncached_input,
            cache_read,
            output_tokens,
            turns_delta,
        ) in rows
        {
            total_turns = total_turns.saturating_add(turns_delta);
            grouped
                .entry((provider, model, effort, window_name))
                .or_default()
                .push((
                    FitRow {
                        quota_pct: quota_delta_hundredths as f64 / 100.0,
                        uncached_mtok: uncached_input as f64 / TOKENS_PER_MILLION,
                        cache_read_mtok: cache_read as f64 / TOKENS_PER_MILLION,
                        output_mtok: output_tokens as f64 / TOKENS_PER_MILLION,
                    },
                    turns_delta,
                    quota_delta_hundredths,
                ));
        }

        let mut models = Vec::with_capacity(grouped.len());
        for ((provider, model, effort, window_name), entries) in grouped {
            let samples = entries.len();
            let turns = entries
                .iter()
                .fold(0_i64, |sum, (_, count, _)| sum.saturating_add(*count));
            let quota = entries.iter().fold(0_i64, |sum, (_, _, hundredths)| {
                sum.saturating_add(*hundredths)
            }) as f64
                / 100.0;
            let fit_rows: Vec<FitRow> = entries.iter().map(|(row, _, _)| *row).collect();
            let (weights, mae) = fit_nnls_weights(&fit_rows);
            let cache_read_ratio = if weights[0] > RATIO_EPSILON {
                weights[1] / weights[0]
            } else {
                0.0
            };
            let output_ratio = if weights[0] > RATIO_EPSILON {
                weights[2] / weights[0]
            } else {
                0.0
            };
            models.push(ModelWeightReport {
                provider,
                model,
                effort,
                window_name,
                samples,
                total_turns: turns,
                total_quota_pct: quota,
                avg_quota_per_turn: if turns > 0 { quota / turns as f64 } else { 0.0 },
                uncached_pct_per_mtok: weights[0],
                cache_read_pct_per_mtok: weights[1],
                output_pct_per_mtok: weights[2],
                cache_read_ratio,
                output_ratio,
                mae_pct: mae,
                confidence: confidence_label(samples).to_owned(),
            });
        }

        Ok(PublicReport {
            generated_at: Utc::now().to_rfc3339(),
            total_samples,
            total_turns,
            models,
        })
    }
}

async fn ensure_sqlite_schema(pool: &SqlitePool) -> anyhow::Result<()> {
    let mut tx = pool.begin().await.context("begin telemetry schema setup")?;
    sqlx::raw_sql(CREATE_SCHEMA)
        .execute(&mut *tx)
        .await
        .context("create telemetry schema")?;
    sqlx::raw_sql(NORMALIZE_WINDOWS)
        .execute(&mut *tx)
        .await
        .context("normalize telemetry windows")?;
    let has_authenticated: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM pragma_table_info('quota_samples') WHERE name = 'authenticated')",
    )
    .fetch_one(&mut *tx)
    .await
    .context("check telemetry schema")?;
    if !has_authenticated {
        sqlx::raw_sql(
            "ALTER TABLE quota_samples ADD COLUMN authenticated INTEGER NOT NULL DEFAULT 0",
        )
        .execute(&mut *tx)
        .await
        .context("record authenticated telemetry provenance")?;
    }
    let has_effort: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM pragma_table_info('quota_samples') WHERE name = 'effort')",
    )
    .fetch_one(&mut *tx)
    .await
    .context("check telemetry effort column")?;
    if !has_effort {
        sqlx::raw_sql("ALTER TABLE quota_samples ADD COLUMN effort TEXT NOT NULL DEFAULT ''")
            .execute(&mut *tx)
            .await
            .context("add telemetry effort column")?;
    }
    let has_hundredths: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM pragma_table_info('quota_samples') WHERE name = 'quota_delta_hundredths')",
    )
    .fetch_one(&mut *tx)
    .await
    .context("check telemetry precise quota column")?;
    if !has_hundredths {
        sqlx::raw_sql(PRECISE_QUOTA_AND_DAY_ONLY)
            .execute(&mut *tx)
            .await
            .context("add precise quota, reasoning and tier; keep only arrival days")?;
    }
    tx.commit().await.context("commit telemetry schema")?;
    Ok(())
}

async fn migrate_legacy_db_if_needed(target: &Path) -> anyhow::Result<()> {
    if target.exists() || target.file_name() != Some(OsStr::new(TELEMETRY_DB_FILE)) {
        return Ok(());
    }
    let legacy = target.with_file_name(LEGACY_TELEMETRY_DB_FILE);
    if !legacy.exists() {
        return Ok(());
    }

    let options = SqliteConnectOptions::new().filename(&legacy);
    let mut connection = SqliteConnection::connect_with(&options)
        .await
        .with_context(|| format!("open legacy telemetry database {}", legacy.display()))?;
    sqlx::raw_sql("PRAGMA wal_checkpoint(TRUNCATE);")
        .execute(&mut connection)
        .await
        .with_context(|| format!("checkpoint legacy telemetry database {}", legacy.display()))?;
    connection
        .close()
        .await
        .with_context(|| format!("close legacy telemetry database {}", legacy.display()))?;

    fs::rename(&legacy, target).with_context(|| {
        format!(
            "rename legacy telemetry database {} to {}",
            legacy.display(),
            target.display()
        )
    })?;
    for suffix in ["-wal", "-shm"] {
        let mut sidecar = legacy.as_os_str().to_os_string();
        sidecar.push(suffix);
        let sidecar_path = PathBuf::from(sidecar);
        if sidecar_path.exists() {
            let _ = fs::remove_file(sidecar_path);
        }
    }
    tracing::info!(
        from = %legacy.display(),
        to = %target.display(),
        "migrated legacy telemetry database"
    );
    Ok(())
}

async fn insert_sample(
    tx: &mut sqlx::Transaction<'_, sqlx::Sqlite>,
    hash: &str,
    now: &str,
    sample: &QuotaSampleIn,
    authenticated: bool,
) -> anyhow::Result<()> {
    sqlx::query(
        "INSERT INTO quota_samples (
            sample_hash, received_at, toly_version, parser_revision,
            provider, model, plan_kind, window_name, bucket,
            quota_delta_pct, uncached_input, cache_read, cache_write,
            output_tokens, turns_delta, peak_context_tokens,
            cold_miss_turns, compactions_in_interval, single_model, authenticated, effort,
            quota_delta_hundredths, reasoning_output, plan_tier
        ) VALUES (
            ?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10,
            ?11, ?12, ?13, ?14, ?15, ?16, ?17, ?18, ?19, ?20, ?21, ?22, ?23, ?24
        )",
    )
    .bind(hash)
    .bind(now)
    .bind(sample.toly_version.trim())
    .bind(sample.parser_revision)
    .bind(sample.provider.trim().to_ascii_lowercase())
    .bind(sample.model.trim())
    .bind(sample.plan_kind.trim().to_ascii_lowercase())
    .bind(normalize_window(&sample.window_name))
    .bind(sample.bucket.trim().to_ascii_lowercase())
    .bind(sample.quota_delta_pct)
    .bind(sample.uncached_input)
    .bind(sample.cache_read)
    .bind(sample.cache_write)
    .bind(sample.output_tokens)
    .bind(sample.turns_delta)
    .bind(sample.peak_context_tokens)
    .bind(sample.cold_miss_turns)
    .bind(sample.compactions_in_interval)
    .bind(i64::from(sample.single_model))
    .bind(i64::from(authenticated))
    .bind(sample.effort.trim())
    .bind(sample.quota_hundredths())
    .bind(sample.reasoning_output)
    .bind(sample.plan_tier.trim())
    .execute(&mut **tx)
    .await
    .context("insert quota sample")?;
    Ok(())
}
