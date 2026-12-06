use crate::telemetry::{
    fit::{FactorRow, fit_quota_factor},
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

/// Rows kept: past this many, each ingest deletes the oldest, so new samples always fit.
pub(crate) const MAX_STORED_SAMPLES: usize = 50_000;
/// Total number of newest eligible rows used by each report.
const MAX_REPORT_SAMPLES: usize = 1_000;

const CREATE_SCHEMA: &str = include_str!("../../migrations/0001_init.sql");
const NORMALIZE_WINDOWS: &str = include_str!("../../migrations/0002_normalize_windows.sql");
const PRECISE_QUOTA_AND_DAY_ONLY: &str =
    include_str!("../../migrations/0003_precise_quota_and_day_only.sql");
const ACCOUNT_HASH_AND_OVERLAP: &str =
    include_str!("../../migrations/0004_account_hash_and_overlap.sql");
const API_COST_USD: &str = include_str!("../../migrations/0005_api_cost_usd.sql");

type ReportRow = (String, String, String, String, i64, i64, Option<f64>);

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
        let mut over_daily_limit = 0_usize;

        let mut tx = self
            .pool
            .begin()
            .await
            .context("begin telemetry ingest transaction")?;
        for sample in &batch.samples {
            if sample.validate().is_err() {
                rejected += 1;
                continue;
            }
            let hash = sample.dedup_hash();
            let already_merged: bool = sqlx::query_scalar(
                "SELECT EXISTS(SELECT 1 FROM merged_sample_hashes WHERE sample_hash = ?1)",
            )
            .bind(&hash)
            .fetch_one(&mut *tx)
            .await
            .context("lookup merged quota sample")?;
            if already_merged {
                duplicates += 1;
                continue;
            }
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
                }
                None => {}
            }

            store_sample_with_account_dedup(&mut tx, &hash, &now, sample, authenticated).await?;

            budget -= 1;
            accepted += 1;
        }

        if accepted > 0 {
            sqlx::query(
                "DELETE FROM quota_samples WHERE rowid <=
                 (SELECT rowid FROM quota_samples ORDER BY rowid DESC LIMIT 1 OFFSET ?1)",
            )
            .bind(i64::try_from(MAX_STORED_SAMPLES).unwrap_or(i64::MAX))
            .execute(&mut *tx)
            .await
            .context("rotate out the oldest quota samples")?;
            sqlx::query(
                "DELETE FROM merged_sample_hashes
                 WHERE target_hash NOT IN (SELECT sample_hash FROM quota_samples)",
            )
            .execute(&mut *tx)
            .await
            .context("prune rotated merged sample hashes")?;
        }

        tx.commit()
            .await
            .context("commit telemetry ingest transaction")?;

        Ok(IngestResponse {
            accepted,
            duplicates,
            rejected,
            at_capacity: 0,
            over_daily_limit,
        })
    }

    #[allow(clippy::cast_precision_loss)]
    /// Fits every single-model sample, anonymous or not: in an open-source client an upload token
    /// cannot stay secret, so `authenticated` is kept as provenance only.
    pub(crate) async fn compute_report(&self) -> anyhow::Result<PublicReport> {
        type FitGroup = Vec<(i64, i64, Option<f64>)>;

        let sql = "SELECT provider, model, effort, window_name, quota_delta_hundredths, turns_delta, api_cost_usd
             FROM quota_samples
             WHERE single_model = 1 AND overlap_excluded = 0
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
            turns_delta,
            api_cost_usd,
        ) in rows
        {
            total_turns = total_turns.saturating_add(turns_delta);
            grouped
                .entry((provider, model, effort, window_name))
                .or_default()
                .push((quota_delta_hundredths, turns_delta, api_cost_usd));
        }

        let mut models = Vec::with_capacity(grouped.len());
        for ((provider, model, effort, window_name), entries) in grouped {
            let samples = entries.len();
            let turns = entries
                .iter()
                .fold(0_i64, |sum, (_, count, _)| sum.saturating_add(*count));
            let quota = entries.iter().fold(0_i64, |sum, (hundredths, _, _)| {
                sum.saturating_add(*hundredths)
            }) as f64
                / 100.0;
            let factor_rows: Vec<FactorRow> = entries
                .iter()
                .filter_map(|&(quota_delta_hundredths, _, cost)| {
                    cost.map(|api_cost_usd| FactorRow {
                        quota_delta_hundredths,
                        api_cost_usd,
                    })
                })
                .collect();
            let fit = fit_quota_factor(&factor_rows);
            models.push(ModelWeightReport {
                provider,
                model,
                effort,
                window_name,
                samples,
                total_turns: turns,
                total_quota_pct: quota,
                avg_quota_per_turn: if turns > 0 { quota / turns as f64 } else { 0.0 },
                uncached_pct_per_mtok: 0.0,
                cache_read_pct_per_mtok: 0.0,
                output_pct_per_mtok: 0.0,
                cache_read_ratio: 0.0,
                output_ratio: 0.0,
                weights_ready: false,
                quota_hundredths_per_usd: fit.quota_hundredths_per_usd,
                factor_samples: fit.factor_samples,
                outliers_excluded: fit.outliers_excluded,
                mae_pct: fit.mae_pct,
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
    let has_account_hash: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM pragma_table_info('quota_samples') WHERE name = 'account_hash')",
    )
    .fetch_one(&mut *tx)
    .await
    .context("check telemetry account_hash column")?;
    if !has_account_hash {
        sqlx::raw_sql(ACCOUNT_HASH_AND_OVERLAP)
            .execute(&mut *tx)
            .await
            .context("add account_hash, quota bounds and overlap flag")?;
    }
    let has_api_cost: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM pragma_table_info('quota_samples') WHERE name = 'api_cost_usd')",
    )
    .fetch_one(&mut *tx)
    .await
    .context("check telemetry api_cost_usd column")?;
    if !has_api_cost {
        sqlx::raw_sql(API_COST_USD)
            .execute(&mut *tx)
            .await
            .context("add telemetry api_cost_usd column")?;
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

async fn store_sample_with_account_dedup(
    tx: &mut sqlx::Transaction<'_, sqlx::Sqlite>,
    hash: &str,
    now: &str,
    sample: &QuotaSampleIn,
    authenticated: bool,
) -> anyhow::Result<()> {
    let window_name = normalize_window(&sample.window_name);
    let range = sample.quota_range_hundredths();
    if !sample.account_hash.is_empty()
        && let Some((before_h, after_h)) = range
    {
        let exact: Option<(String, String, String)> = sqlx::query_as(
            "SELECT sample_hash, model, effort FROM quota_samples
             WHERE account_hash = ?1
               AND window_name = ?2
               AND quota_before_hundredths = ?3
               AND quota_after_hundredths = ?4
             LIMIT 1",
        )
        .bind(&sample.account_hash)
        .bind(&window_name)
        .bind(before_h)
        .bind(after_h)
        .fetch_optional(&mut **tx)
        .await
        .context("lookup matching account drop for merge")?;

        if let Some((target_hash, target_model, target_effort)) = exact {
            let keep_single = sample.single_model
                && target_model == sample.model.trim()
                && target_effort == sample.effort.trim();
            merge_into_existing_drop(tx, hash, &target_hash, sample, keep_single).await?;
            return Ok(());
        }

        let overlap_updated = sqlx::query(
            "UPDATE quota_samples
             SET overlap_excluded = 1
             WHERE account_hash = ?1
               AND window_name = ?2
               AND quota_before_hundredths > quota_after_hundredths
               AND quota_after_hundredths < ?3
               AND ?4 < quota_before_hundredths",
        )
        .bind(&sample.account_hash)
        .bind(&window_name)
        .bind(before_h)
        .bind(after_h)
        .execute(&mut **tx)
        .await
        .context("flag overlapping account intervals")?
        .rows_affected();

        return insert_sample(
            tx,
            hash,
            now,
            sample,
            authenticated,
            &window_name,
            (before_h, after_h),
            overlap_updated > 0,
        )
        .await;
    }

    let bounds = range.unwrap_or((0, 0));
    insert_sample(tx, hash, now, sample, authenticated, &window_name, bounds, false).await
}

async fn merge_into_existing_drop(
    tx: &mut sqlx::Transaction<'_, sqlx::Sqlite>,
    hash: &str,
    target_hash: &str,
    sample: &QuotaSampleIn,
    keep_single: bool,
) -> anyhow::Result<()> {
    sqlx::query(
        "UPDATE quota_samples
         SET uncached_input = uncached_input + ?1,
             cache_read = cache_read + ?2,
             cache_write = cache_write + ?3,
             output_tokens = output_tokens + ?4,
             reasoning_output = reasoning_output + ?5,
             turns_delta = turns_delta + ?6,
             peak_context_tokens = MAX(peak_context_tokens, ?7),
             cold_miss_turns = cold_miss_turns + ?8,
             compactions_in_interval = compactions_in_interval + ?9,
             single_model = CASE WHEN ?10 = 1 THEN single_model ELSE 0 END,
             api_cost_usd = CASE
                 WHEN api_cost_usd IS NOT NULL AND ?11 IS NOT NULL THEN api_cost_usd + ?11
                 ELSE NULL
             END
         WHERE sample_hash = ?12",
    )
    .bind(sample.uncached_input)
    .bind(sample.cache_read)
    .bind(sample.cache_write)
    .bind(sample.output_tokens)
    .bind(sample.reasoning_output)
    .bind(sample.turns_delta)
    .bind(sample.peak_context_tokens)
    .bind(sample.cold_miss_turns)
    .bind(sample.compactions_in_interval)
    .bind(i64::from(keep_single))
    .bind(sample.api_cost_usd)
    .bind(target_hash)
    .execute(&mut **tx)
    .await
    .context("merge shared-account quota drop")?;
    sqlx::query(
        "INSERT OR IGNORE INTO merged_sample_hashes (sample_hash, target_hash)
         VALUES (?1, ?2)",
    )
    .bind(hash)
    .bind(target_hash)
    .execute(&mut **tx)
    .await
    .context("record merged sample hash")?;
    Ok(())
}

#[allow(clippy::too_many_arguments)]
async fn insert_sample(
    tx: &mut sqlx::Transaction<'_, sqlx::Sqlite>,
    hash: &str,
    now: &str,
    sample: &QuotaSampleIn,
    authenticated: bool,
    window_name: &str,
    bounds: (i64, i64),
    overlap_excluded: bool,
) -> anyhow::Result<()> {
    sqlx::query(
        "INSERT INTO quota_samples (
            sample_hash, received_at, toly_version, parser_revision,
            provider, model, plan_kind, window_name, bucket,
            quota_delta_pct, uncached_input, cache_read, cache_write,
            output_tokens, turns_delta, peak_context_tokens,
            cold_miss_turns, compactions_in_interval, single_model, authenticated, effort,
            quota_delta_hundredths, reasoning_output, plan_tier,
            account_hash, quota_before_hundredths, quota_after_hundredths, overlap_excluded,
            api_cost_usd
        ) VALUES (
            ?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10,
            ?11, ?12, ?13, ?14, ?15, ?16, ?17, ?18, ?19, ?20, ?21, ?22, ?23, ?24,
            ?25, ?26, ?27, ?28, ?29
        )",
    )
    .bind(hash)
    .bind(now)
    .bind(sample.toly_version.trim())
    .bind(sample.parser_revision)
    .bind(sample.provider.trim().to_ascii_lowercase())
    .bind(sample.model.trim())
    .bind(sample.plan_kind.trim().to_ascii_lowercase())
    .bind(window_name)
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
    .bind(&sample.account_hash)
    .bind(bounds.0)
    .bind(bounds.1)
    .bind(i64::from(overlap_excluded))
    .bind(sample.api_cost_usd)
    .execute(&mut **tx)
    .await
    .context("insert quota sample")?;
    Ok(())
}
