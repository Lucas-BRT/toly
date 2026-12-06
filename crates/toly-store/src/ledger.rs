//! Append-only telemetry ledger, stored in the `ledger` table of `telemetry.db`.
//!
//! Keeps durable, untruncated empirical records (turns, session snapshots, quota burns,
//! compaction events) stamped with binary/harness provenance and exact UTC timestamps so
//! long-term calibration and offline analysis never lose history to the store's ring caps.

use crate::error::StoreError;
use crate::telemetry::{CompactionEventRecord, RecordedSessionTelemetry};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use toly_core::{
    AccountId, LedgerTurn, ProviderKind, QuotaBurnSample, StaticContextOverhead,
    TelemetryProvenance,
};

/// Directory of the monthly JSONL files used before `telemetry.db`; imported on first open.
pub const TELEMETRY_LEDGER_DIR_NAME: &str = "telemetry-ledger";

/// Single append-only ledger record.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "kebab-case")]
pub enum LedgerEntry {
    /// Updated session summary snapshot captured after new turns or a parser upgrade.
    SessionSnapshot {
        provenance: TelemetryProvenance,
        session: RecordedSessionTelemetry,
    },
    /// Paired quota-window burn and token delta observed for one account.
    QuotaBurn(QuotaBurnSample),
    /// BRT / autocompact evaluation or compaction trigger event.
    CompactionEvent {
        provenance: TelemetryProvenance,
        event: CompactionEventRecord,
    },
    /// Static profile prompt-overhead snapshot (rules, MCP schemas, skill catalog).
    OverheadSnapshot {
        provenance: TelemetryProvenance,
        account_id: AccountId,
        provider: ProviderKind,
        overhead: StaticContextOverhead,
    },
    /// One model call, written once when it is first seen.
    Turn(LedgerTurn),
}

impl LedgerEntry {
    /// The entry's primary UTC time, used to order and filter the ledger.
    #[must_use]
    pub const fn timestamp(&self) -> DateTime<Utc> {
        match self {
            Self::SessionSnapshot { provenance, .. }
            | Self::OverheadSnapshot { provenance, .. } => provenance.captured_at,
            Self::QuotaBurn(sample) => sample.timestamp_end,
            Self::Turn(turn) => match turn.timestamp {
                Some(timestamp) => timestamp,
                None => turn.provenance.captured_at,
            },
            Self::CompactionEvent { event, .. } => event.timestamp,
        }
    }
}

/// Handle to the append-only ledger table in `telemetry.db`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TelemetryLedger {
    telemetry_file: PathBuf,
}

impl TelemetryLedger {
    /// The ledger stored beside the configured `telemetry.json` path.
    #[must_use]
    pub fn for_telemetry_file(telemetry_file: &Path) -> Self {
        Self {
            telemetry_file: telemetry_file.to_path_buf(),
        }
    }

    /// The database file holding the ledger.
    #[must_use]
    pub fn path(&self) -> PathBuf {
        crate::db::db_path(&self.telemetry_file)
    }

    /// Appends `entries`; a turn already recorded is skipped.
    ///
    /// # Errors
    /// Returns [`StoreError`] if the database can't be opened or written.
    pub fn append_entries(&self, entries: &[LedgerEntry]) -> Result<(), StoreError> {
        if entries.is_empty() {
            return Ok(());
        }
        crate::db::open(&self.telemetry_file)?.append_ledger(entries)
    }

    /// Entries whose time falls in `year_month` (e.g. `"2026-12"`), oldest first.
    ///
    /// # Errors
    /// Returns [`StoreError`] if the database can't be read.
    pub fn read_month(&self, year_month: &str) -> Result<Vec<LedgerEntry>, StoreError> {
        crate::db::open(&self.telemetry_file)?.read_ledger(Some(year_month))
    }

    /// Every entry, oldest first.
    ///
    /// # Errors
    /// Returns [`StoreError`] if the database can't be read.
    pub fn read_all(&self) -> Result<Vec<LedgerEntry>, StoreError> {
        crate::db::open(&self.telemetry_file)?.read_ledger(None)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;
    use tempfile::TempDir;
    use toly_core::{
        AccountId, CURRENT_PARSER_REVISION, ContextBandTokens, ModelBucket, PlanKind, ProviderKind,
        TokenUsage,
    };

    #[test]
    fn ledger_reads_entries_by_month() {
        let dir = TempDir::new().expect("tempdir");
        let ledger = TelemetryLedger::for_telemetry_file(&dir.path().join("telemetry.json"));
        let dec = Utc.with_ymd_and_hms(2026, 12, 4, 12, 0, 0).unwrap();
        let nov = Utc.with_ymd_and_hms(2026, 11, 28, 10, 0, 0).unwrap();
        let account: AccountId = "claude-main".parse().expect("account");

        let make_sample = |ts: DateTime<Utc>, delta: u8| {
            LedgerEntry::QuotaBurn(QuotaBurnSample {
                provenance: TelemetryProvenance {
                    toly_version: "0.7.0".to_owned(),
                    harness_version: Some("2.1.332".to_owned()),
                    parser_revision: CURRENT_PARSER_REVISION,
                    machine_id: TelemetryProvenance::machine_fingerprint("host-a"),
                    plan_kind: PlanKind::Subscription,
                    captured_at: ts,
                },
                timestamp_start: ts,
                timestamp_end: ts,
                account_id: account.clone(),
                provider: ProviderKind::Claude,
                model: Some("claude-sonnet-5-5".to_owned()),
                effort: None,
                model_attribution: toly_core::QuotaModelAttribution::default(),
                window_name: "5h".to_owned(),
                bucket: ModelBucket::default_bucket(),
                window_resets_at: None,
                quota_before_pct: 90,
                quota_after_pct: 90 - delta,
                quota_delta_pct: delta,
                plan_tier: None,
                tokens_delta: TokenUsage {
                    cache_read: 500_000,
                    output: 2_000,
                    ..TokenUsage::default()
                },
                turns_delta: 4,
                context_bands: ContextBandTokens::default(),
                peak_context_tokens: 150_000,
                cold_miss_turns: 0,
                spontaneous_eviction_turns: 0,
                compactions_in_interval: 0,
                reported_cost_usd_delta: None,
                quota_after_hundredths: None,
                quota_before_hundredths: None,
            })
        };

        ledger
            .append_entries(&[make_sample(nov, 3), make_sample(dec, 5)])
            .expect("append");
        assert_eq!(ledger.read_month("2026-11").expect("nov").len(), 1);
        assert_eq!(ledger.read_month("2026-12").expect("dec").len(), 1);
        assert_eq!(ledger.read_all().expect("all").len(), 2);
    }
}
