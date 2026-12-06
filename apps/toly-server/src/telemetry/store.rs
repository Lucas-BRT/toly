use crate::telemetry::{
    fit::{FitRow, fit_nnls_weights},
    model::{
        IngestBatch, IngestResponse, ModelWeightReport, PublicReport, confidence_label,
        normalize_window,
    },
};
use anyhow::Context;
use chrono::Utc;
use rusqlite::{Connection, OptionalExtension, params};
use std::{
    collections::BTreeMap,
    ffi::OsStr,
    fs,
    path::{Path, PathBuf},
};

const TELEMETRY_DB_FILE: &str = "toly-metrics.db";
const LEGACY_TELEMETRY_DB_FILE: &str = "carcara.db";

/// Maximum retained rows before fresh uploads are rejected.
pub(crate) const MAX_STORED_SAMPLES: i64 = 10_000;
/// Total number of newest eligible rows used by each report.
const MAX_REPORT_SAMPLES: i64 = 1_000;
/// Threshold below which uncached weight is treated as zero for ratio calculation.
const RATIO_EPSILON: f64 = 1e-6;
/// Scale factor converting raw token counts into millions of tokens.
const TOKENS_PER_MILLION: f64 = 1e6;

const CREATE_SCHEMA: &str = include_str!("../../migrations/0001_init.sql");
const NORMALIZE_WINDOWS: &str = include_str!("../../migrations/0002_normalize_windows.sql");

/// SQLite-backed store for anonymized quota samples.
#[derive(Clone)]
pub(crate) struct TelemetryStore {
    path: PathBuf,
}

impl TelemetryStore {
    pub(crate) fn initialize(path: PathBuf) -> anyhow::Result<Self> {
        if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
            fs::create_dir_all(parent)
                .with_context(|| format!("create telemetry directory {}", parent.display()))?;
        }
        migrate_legacy_db_if_needed(&path)?;
        let mut connection = Connection::open(&path)
            .with_context(|| format!("open telemetry database {}", path.display()))?;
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
        Ok(Self { path })
    }

    pub(crate) fn open_read_write(&self) -> rusqlite::Result<Connection> {
        Connection::open_with_flags(&self.path, rusqlite::OpenFlags::SQLITE_OPEN_READ_WRITE)
    }

    pub(crate) fn insert_batch(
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
        let mut at_capacity = 0_usize;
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
    pub(crate) fn compute_report(
        connection: &Connection,
        trusted_only: bool,
    ) -> rusqlite::Result<PublicReport> {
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
        for (
            provider,
            model,
            window_name,
            quota_delta_pct,
            uncached_input,
            cache_read,
            output_tokens,
            turns_delta,
        ) in rows
        {
            total_turns = total_turns.saturating_add(turns_delta);
            grouped
                .entry((provider, model, window_name))
                .or_default()
                .push((
                    FitRow {
                        quota_pct: quota_delta_pct as f64,
                        uncached_mtok: uncached_input as f64 / TOKENS_PER_MILLION,
                        cache_read_mtok: cache_read as f64 / TOKENS_PER_MILLION,
                        output_mtok: output_tokens as f64 / TOKENS_PER_MILLION,
                    },
                    turns_delta,
                    quota_delta_pct,
                ));
        }

        let mut models = Vec::with_capacity(grouped.len());
        for ((provider, model, window_name), entries) in grouped {
            let samples = entries.len();
            let turns = entries
                .iter()
                .fold(0_i64, |sum, (_, count, _)| sum.saturating_add(*count));
            let quota = entries
                .iter()
                .fold(0_i64, |sum, (_, _, pct)| sum.saturating_add(*pct));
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
                window_name,
                samples,
                total_turns: turns,
                total_quota_pct: quota,
                avg_quota_per_turn: if turns > 0 {
                    quota as f64 / turns as f64
                } else {
                    0.0
                },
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

fn migrate_legacy_db_if_needed(target: &Path) -> anyhow::Result<()> {
    if target.exists() || target.file_name() != Some(OsStr::new(TELEMETRY_DB_FILE)) {
        return Ok(());
    }
    let legacy = target.with_file_name(LEGACY_TELEMETRY_DB_FILE);
    if !legacy.exists() {
        return Ok(());
    }

    let connection = Connection::open(&legacy)
        .with_context(|| format!("open legacy telemetry database {}", legacy.display()))?;
    connection
        .execute_batch("PRAGMA wal_checkpoint(TRUNCATE);")
        .with_context(|| format!("checkpoint legacy telemetry database {}", legacy.display()))?;
    drop(connection);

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
