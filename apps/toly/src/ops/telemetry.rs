//! Shared telemetry collection for the CLI and dashboard.

use crate::app::App;
use chrono::Utc;
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::fs;
use std::time::Duration;
use toly_core::{
    AccountId, AccountTelemetrySummary, ProviderKind, QuotaBurnSample, TelemetryProvenance,
};
use toly_providers::AdapterRegistry;
use toly_store::{
    AppConfig, RuntimeState, TelemetryCaptureContext, TelemetryLedger, TelemetryStore, XdgPaths,
};
use toly_usage::{DEFAULT_MAX_TELEMETRY_SESSIONS, collect_account_telemetry};
use tracing::{debug, warn};

/// Path on Linux holding the local hostname for anonymous machine fingerprinting.
const ETC_HOSTNAME_PATH: &str = "/etc/hostname";
/// Timeout for best-effort opt-in telemetry uploads.
const TELEMETRY_UPLOAD_TIMEOUT: Duration = Duration::from_secs(3);
/// Maximum recent quota-burn samples sent per upload batch.
const MAX_UPLOAD_SAMPLES: usize = 100;
/// Minimum turns required in an interval before uploading it.
const MIN_UPLOAD_TURNS: u64 = 2;
/// Seconds per minute, hour, and day for quota-window length checks.
const SECONDS_PER_MINUTE: i64 = 60;
const SECONDS_PER_HOUR: i64 = 3_600;
const SECONDS_PER_DAY: i64 = 86_400;
/// Length of a 5-hour rolling quota window in seconds.
const FIVE_HOUR_WINDOW_SECS: i64 = 5 * SECONDS_PER_HOUR;
/// Domain prefix for opaque per-window SHA-256 keys sent with quota samples.
const WINDOW_KEY_DOMAIN: &str = "toly-window-v1";
/// Rounding bucket for `window_resets_at` inside `window_key` (10 minutes).
const WINDOW_RESET_ROUND_SECS: i64 = 10 * SECONDS_PER_MINUTE;
/// Length of a 7-day weekly quota window in seconds.
const WEEKLY_WINDOW_SECS: i64 = 7 * SECONDS_PER_DAY;

/// Builds provenance capture metadata for the running `toly` binary and host.
#[must_use]
pub(crate) fn capture_context() -> TelemetryCaptureContext {
    let hostname = std::env::var("HOSTNAME")
        .ok()
        .filter(|value| !value.trim().is_empty())
        .or_else(|| fs::read_to_string(ETC_HOSTNAME_PATH).ok());
    TelemetryCaptureContext {
        toly_version: env!("CARGO_PKG_VERSION").to_owned(),
        machine_id: hostname
            .as_deref()
            .and_then(TelemetryProvenance::machine_fingerprint),
    }
}

/// Collects local telemetry summaries for all configured accounts, or one named account.
#[must_use]
pub(crate) fn collect_telemetry(
    app: &App,
    account_filter: Option<&AccountId>,
    max_sessions: usize,
) -> Vec<AccountTelemetrySummary> {
    collect_telemetry_for(&app.config, &app.paths, account_filter, max_sessions)
}

/// Collects local telemetry summaries from owned `config` and `paths` (safe for background threads).
#[must_use]
pub(crate) fn collect_telemetry_for(
    config: &AppConfig,
    paths: &XdgPaths,
    account_filter: Option<&AccountId>,
    max_sessions: usize,
) -> Vec<AccountTelemetrySummary> {
    let mut summaries: Vec<AccountTelemetrySummary> = config
        .accounts
        .iter()
        .filter(|account| account_filter.is_none_or(|id| &account.id == id))
        .map(|account| {
            let profile = AdapterRegistry
                .adapter_for(account.provider)
                .build_environment(account, &paths.profiles_dir);
            collect_account_telemetry(account, &profile, max_sessions)
        })
        .collect();
    summaries.sort_by(|a, b| {
        b.turns
            .cmp(&a.turns)
            .then_with(|| a.account_id.as_str().cmp(b.account_id.as_str()))
    });
    let ledger = TelemetryLedger::for_telemetry_file(&paths.telemetry_file);
    if !summaries.is_empty() {
        let statuses: BTreeMap<_, _> =
            RuntimeState::load(&paths.state_file).map_or_default(|state| {
                state
                    .statuses
                    .into_iter()
                    .map(|status| (status.account_id.clone(), status))
                    .collect()
            });
        let capture = capture_context();
        let now = Utc::now();
        match TelemetryStore::update_locked(&paths.telemetry_file, |store| {
            let (_, entries) =
                store.record_accounts_with_quotas(&summaries, &statuses, &capture, now);
            if (!entries.is_empty() || !store.pending_ledger_entries.is_empty())
                && let Err(ledger_err) = store.record_and_flush_ledger(&ledger, entries)
            {
                warn!(
                    err = %ledger_err,
                    db = %ledger.path().display(),
                    pending = store.pending_ledger_entries.len(),
                    "failed to append telemetry ledger; queued for retry"
                );
            }
        }) {
            Ok((store, ())) => {
                share_quota_samples_if_enabled(config, paths, &store);
            }
            Err(err) => {
                debug!(%err, path = %paths.telemetry_file.display(), "failed to persist telemetry history");
            }
        }
    } else if TelemetryStore::load(&paths.telemetry_file)
        .is_ok_and(|store| !store.pending_ledger_entries.is_empty())
    {
        let _ = TelemetryStore::update_locked(&paths.telemetry_file, |store| {
            if let Err(ledger_err) = store.flush_pending_ledger(&ledger) {
                warn!(
                    err = %ledger_err,
                    db = %ledger.path().display(),
                    pending = store.pending_ledger_entries.len(),
                    "failed to flush pending telemetry ledger entries"
                );
            }
        });
    }
    summaries
}

/// FNV-1a 64-bit offset basis for deterministic opaque sample IDs.
const FNV1A_OFFSET_BASIS: u64 = 0xcbf2_9ce4_8422_2325;
/// FNV-1a 64-bit prime for deterministic opaque sample IDs.
const FNV1A_PRIME: u64 = 0x0100_0000_01b3;

/// Computes a retry-safe opaque 16-hex identifier from anonymized interval fields only.
fn sample_record_id(sample: &QuotaBurnSample) -> String {
    let mut hash = FNV1A_OFFSET_BASIS;
    let mut feed = |bytes: &[u8]| {
        for &byte in bytes {
            hash ^= u64::from(byte);
            hash = hash.wrapping_mul(FNV1A_PRIME);
        }
        hash ^= 0xff;
        hash = hash.wrapping_mul(FNV1A_PRIME);
    };
    feed(sample.provider.as_str().as_bytes());
    feed(sample.model.as_deref().unwrap_or("unknown").as_bytes());
    feed(sample.window_name.as_bytes());
    feed(sample.bucket.as_str().as_bytes());
    feed(&sample.timestamp_start.timestamp().to_le_bytes());
    feed(&sample.timestamp_end.timestamp().to_le_bytes());
    feed(&[
        sample.quota_before_pct,
        sample.quota_after_pct,
        sample.quota_delta_pct,
    ]);
    feed(&sample.tokens_delta.uncached_input.to_le_bytes());
    feed(&sample.tokens_delta.cache_read.to_le_bytes());
    feed(&sample.tokens_delta.cache_write_total().to_le_bytes());
    feed(&sample.tokens_delta.output.to_le_bytes());
    feed(&sample.tokens_delta.reasoning_output.to_le_bytes());
    feed(&sample.turns_delta.to_le_bytes());
    format!("{hash:016x}")
}

/// Quota before/after readings in hundredths of a percent: exact when both readings had
/// fractions (Claude's `utilization_precise`), otherwise whole points × 100.
fn quota_bounds_hundredths(sample: &QuotaBurnSample) -> (u32, u32) {
    match (
        sample.quota_before_hundredths,
        sample.quota_after_hundredths,
    ) {
        (Some(before), Some(after)) => (u32::from(before), u32::from(after)),
        _ => (
            u32::from(sample.quota_before_pct) * 100,
            u32::from(sample.quota_after_pct) * 100,
        ),
    }
}

/// Quota burned in hundredths of a percent: exact when both readings had a fraction
/// (Claude's `utilization_precise`), otherwise whole points × 100.
fn quota_delta_hundredths(sample: &QuotaBurnSample) -> u32 {
    match (
        sample.quota_before_hundredths,
        sample.quota_after_hundredths,
    ) {
        (Some(before), Some(after)) => u32::from(before.saturating_sub(after)),
        _ => u32::from(sample.quota_delta_pct) * 100,
    }
}

/// Canonicalizes provider window labels to match the server's `normalize_window`
/// (e.g. `"300m"` and `"current session"` -> `"5h"`, `"10080m"` -> `"weekly"`).
fn canonical_window_name(raw: &str) -> String {
    let name = raw.trim().to_ascii_lowercase();
    match name.as_str() {
        "300m" | "5h" | "5hr" | "5hours" | "rolling" => return "5h".to_owned(),
        "10080m" | "7d" | "week" | "weekly" => return "weekly".to_owned(),
        _ => {}
    }
    if name.starts_with("current session") {
        return "5h".to_owned();
    }
    if let Some(rest) = name.strip_prefix("current week") {
        let scope = rest
            .trim()
            .trim_start_matches('(')
            .trim_end_matches(')')
            .trim();
        return match scope {
            "" | "all models" => "weekly".to_owned(),
            scope => format!("weekly-{scope}"),
        };
    }
    name
}

/// Rounds a window reset timestamp to the nearest 10 minutes in Unix seconds so minor clock
/// or API jitter across machines sharing a window hashes to the same bucket.
fn round_reset_to_ten_minutes(resets_at: chrono::DateTime<Utc>) -> i64 {
    let secs = resets_at.timestamp();
    (secs + WINDOW_RESET_ROUND_SECS / 2).div_euclid(WINDOW_RESET_ROUND_SECS)
        * WINDOW_RESET_ROUND_SECS
}

/// Computes the hex SHA-256 of
/// `("toly-window-v1" | provider | provider_account_id | canonical_window | rounded_reset_secs)`.
/// Keyed with the raw provider account id (never transmitted) so separate windows and accounts
/// cannot be linked and reset times cannot be brute-forced.
fn window_key_hash(
    provider: ProviderKind,
    provider_account_id: &str,
    window_name: &str,
    window_resets_at: chrono::DateTime<Utc>,
) -> String {
    let canonical_window = canonical_window_name(window_name);
    let rounded_reset = round_reset_to_ten_minutes(window_resets_at);
    let mut hasher = Sha256::new();
    hasher.update(WINDOW_KEY_DOMAIN.as_bytes());
    hasher.update(b"|");
    hasher.update(provider.as_str().as_bytes());
    hasher.update(b"|");
    hasher.update(provider_account_id.as_bytes());
    hasher.update(b"|");
    hasher.update(canonical_window.as_bytes());
    hasher.update(b"|");
    hasher.update(rounded_reset.to_string().as_bytes());
    let digest = hasher.finalize();
    let mut out = String::with_capacity(digest.len() * 2);
    for byte in digest {
        let _ = write!(out, "{byte:02x}");
    }
    out
}

/// Resolves raw stable provider account ids from isolated profiles for configured accounts.
/// Never falls back to toly's local account name and never leaves the local process unhashed.
fn collect_provider_account_ids(
    config: &AppConfig,
    paths: &XdgPaths,
) -> BTreeMap<AccountId, String> {
    let mut ids = BTreeMap::new();
    for account in &config.accounts {
        let adapter = AdapterRegistry.adapter_for(account.provider);
        let profile = adapter.build_environment(account, &paths.profiles_dir);
        if let Some(stable_id) = adapter.stable_account_id(&profile) {
            ids.insert(account.id.clone(), stable_id);
        }
    }
    ids
}

/// Maximum plausible duration (in seconds) of a single interval in `window_name`, when known.
fn window_max_duration_secs(window_name: &str) -> Option<i64> {
    let name = window_name.trim().to_ascii_lowercase();
    match name.as_str() {
        "5h" | "5hr" | "5hours" | "300m" | "rolling" => return Some(FIVE_HOUR_WINDOW_SECS),
        "weekly" | "week" | "7d" | "10080m" => return Some(WEEKLY_WINDOW_SECS),
        "daily" | "1d" | "24h" => return Some(SECONDS_PER_DAY),
        _ => {}
    }
    if name.starts_with("current session") {
        return Some(FIVE_HOUR_WINDOW_SECS);
    }
    if name.starts_with("current week") || name.starts_with("weekly-") {
        return Some(WEEKLY_WINDOW_SECS);
    }
    if name.ends_with("-daily") {
        return Some(SECONDS_PER_DAY);
    }
    for (suffix, unit) in [
        ("hours", SECONDS_PER_HOUR),
        ("hr", SECONDS_PER_HOUR),
        ("h", SECONDS_PER_HOUR),
        ("m", SECONDS_PER_MINUTE),
        ("d", SECONDS_PER_DAY),
    ] {
        if let Some(prefix) = name.strip_suffix(suffix)
            && !prefix.is_empty()
            && let Ok(value) = prefix.parse::<i64>()
            && value > 0
        {
            return value.checked_mul(unit);
        }
    }
    None
}

/// Returns `true` when `sample` carries a valid, upload-worthy quota burn interval.
fn is_uploadable_sample(sample: &QuotaBurnSample) -> bool {
    if quota_delta_hundredths(sample) == 0 || sample.turns_delta < MIN_UPLOAD_TURNS {
        return false;
    }
    let duration = (sample.timestamp_end - sample.timestamp_start).num_seconds();
    if duration < 0 {
        return false;
    }
    if let Some(max_secs) = window_max_duration_secs(&sample.window_name)
        && duration > max_secs
    {
        return false;
    }
    true
}

/// Returns `true` when two quota intervals cover overlapping wall-clock spans.
fn intervals_overlap(a: &QuotaBurnSample, b: &QuotaBurnSample) -> bool {
    if a.timestamp_start == a.timestamp_end && b.timestamp_start == b.timestamp_end {
        a.timestamp_start == b.timestamp_start
    } else if a.timestamp_start == a.timestamp_end {
        a.timestamp_start >= b.timestamp_start && a.timestamp_start < b.timestamp_end
    } else if b.timestamp_start == b.timestamp_end {
        b.timestamp_start >= a.timestamp_start && b.timestamp_start < a.timestamp_end
    } else {
        a.timestamp_start < b.timestamp_end && b.timestamp_start < a.timestamp_end
    }
}

/// Marks which indices in `samples` should be uploaded: filters invalid intervals and,
/// when multiple windows of the same account cover overlapping turns, keeps the window
/// with the larger quota drop in hundredths (better relative precision).
fn select_uploadable_indices(samples: &[QuotaBurnSample]) -> Vec<bool> {
    let mut keep = vec![false; samples.len()];
    let mut by_account: BTreeMap<&str, Vec<usize>> = BTreeMap::new();
    for (idx, sample) in samples.iter().enumerate() {
        if is_uploadable_sample(sample) {
            by_account
                .entry(sample.account_id.as_str())
                .or_default()
                .push(idx);
        }
    }
    for mut indices in by_account.into_values() {
        indices.sort_by(|&a, &b| {
            let sa = &samples[a];
            let sb = &samples[b];
            quota_delta_hundredths(sb)
                .cmp(&quota_delta_hundredths(sa))
                .then_with(|| {
                    (sa.timestamp_end - sa.timestamp_start)
                        .cmp(&(sb.timestamp_end - sb.timestamp_start))
                })
                .then_with(|| a.cmp(&b))
        });
        let mut chosen: Vec<usize> = Vec::with_capacity(indices.len());
        for idx in indices {
            if chosen
                .iter()
                .all(|&other| !intervals_overlap(&samples[idx], &samples[other]))
            {
                chosen.push(idx);
                keep[idx] = true;
            }
        }
    }
    keep
}

/// Slice bounds of the next upload batch in `samples` after `uploaded_through`.
fn upload_batch_range(
    samples: &[QuotaBurnSample],
    uploaded_through: Option<&str>,
) -> std::ops::Range<usize> {
    let start = uploaded_through
        .and_then(|id| samples.iter().rposition(|s| sample_record_id(s) == id))
        .map_or(0, |at| at + 1);
    let end = (start + MAX_UPLOAD_SAMPLES).min(samples.len());
    start..end
}

/// The samples after the one the server last acknowledged, oldest first, at most
/// [`MAX_UPLOAD_SAMPLES`]. Without a known cursor every sample is still to send.
#[cfg(test)]
fn samples_to_upload<'a>(
    samples: &'a [QuotaBurnSample],
    uploaded_through: Option<&str>,
) -> &'a [QuotaBurnSample] {
    &samples[upload_batch_range(samples, uploaded_through)]
}

/// Encodes one uploadable sample as an anonymized JSON object for `/v1/samples`.
fn encode_sample_payload(s: &QuotaBurnSample, window_key: Option<&str>) -> serde_json::Value {
    let cache_write = s.tokens_delta.cache_write_total();
    let record_id = sample_record_id(s);
    let (quota_before_h, quota_after_h) = quota_bounds_hundredths(s);
    let mut row = serde_json::json!({
        "record_id": record_id,
        "toly_version": s.provenance.toly_version,
        "harness_version": s.provenance.harness_version,
        "parser_revision": s.provenance.parser_revision,
        "provider": s.provider.as_str(),
        "model": s.model.as_deref().unwrap_or("unknown"),
        "effort": s.effort.as_deref().unwrap_or_default(),
        "plan_kind": format!("{:?}", s.provenance.plan_kind).to_ascii_lowercase(),
        "plan_tier": s.plan_tier.as_deref().unwrap_or_default(),
        "window_name": s.window_name,
        "bucket": s.bucket,
        "quota_before_pct": s.quota_before_pct,
        "quota_after_pct": s.quota_after_pct,
        "quota_delta_pct": s.quota_delta_pct,
        "quota_before_hundredths": quota_before_h,
        "quota_after_hundredths": quota_after_h,
        "quota_delta_hundredths": quota_delta_hundredths(s),
        "uncached_input": s.tokens_delta.uncached_input,
        "cache_read": s.tokens_delta.cache_read,
        "cache_write": cache_write,
        "cache_write_5m": s.tokens_delta.cache_write_5m,
        "cache_write_1h": s.tokens_delta.cache_write_1h,
        "cache_write_unknown": s.tokens_delta.cache_write_unknown,
        "output_tokens": s.tokens_delta.output,
        "reasoning_output": s.tokens_delta.reasoning_output,
        "turns_delta": s.turns_delta,
        "peak_context_tokens": s.peak_context_tokens,
        "context_bands": s.context_bands,
        "cold_miss_turns": s.cold_miss_turns,
        "spontaneous_eviction_turns": s.spontaneous_eviction_turns,
        "compactions_in_interval": s.compactions_in_interval,
        "reported_cost_usd_delta": s.reported_cost_usd_delta,
        "single_model": s.model_attribution == toly_core::QuotaModelAttribution::Verified,
        "model_attribution": s.model_attribution,
        "duration_seconds": (s.timestamp_end - s.timestamp_start).num_seconds().max(0),
        // The server deduplicates on this; an opaque hash, so it carries no clock time.
        "interval_key": record_id,
    });
    if let Some(key) = window_key
        && let Some(obj) = row.as_object_mut()
    {
        obj.insert("window_key".to_owned(), serde_json::json!(key));
    }
    if let Some(cost_usd) = toly_core::known_model_profile(s.provider, s.model.as_deref())
        .map(|profile| profile.estimated_usd(&s.tokens_delta))
        .filter(|cost| cost.is_finite() && *cost > 0.0)
        && let Some(obj) = row.as_object_mut()
    {
        obj.insert("api_cost_usd".to_owned(), serde_json::json!(cost_usd));
    }
    row
}

/// Builds the anonymized JSON payload for the telemetry server's `/v1/samples`, deduplicating
/// overlapping windows per account across `all_samples` and emitting rows in `range`.
fn build_sample_payload_range(
    all_samples: &[QuotaBurnSample],
    range: std::ops::Range<usize>,
    provider_account_ids: &BTreeMap<AccountId, String>,
) -> Vec<serde_json::Value> {
    let keep = select_uploadable_indices(all_samples);
    range
        .filter(|&idx| keep[idx])
        .map(|idx| {
            let sample = &all_samples[idx];
            let key = provider_account_ids
                .get(&sample.account_id)
                .zip(sample.window_resets_at)
                .map(|(provider_id, resets_at)| {
                    window_key_hash(sample.provider, provider_id, &sample.window_name, resets_at)
                });
            encode_sample_payload(sample, key.as_deref())
        })
        .collect()
}

/// Builds the anonymized JSON payload for the telemetry server's `/v1/samples`.
#[cfg(test)]
fn build_sample_payload(samples: &[QuotaBurnSample]) -> Vec<serde_json::Value> {
    build_sample_payload_range(samples, 0..samples.len(), &BTreeMap::new())
}

/// Sends the anonymized quota-drop samples not uploaded yet, when the user opted in, and
/// remembers the last one the server took.
fn share_quota_samples_if_enabled(config: &AppConfig, paths: &XdgPaths, store: &TelemetryStore) {
    if !config.telemetry_share {
        return;
    }
    let range = upload_batch_range(&store.quota_burn_samples, store.uploaded_through.as_deref());
    let Some(last) = store.quota_burn_samples[range.clone()].last() else {
        return;
    };
    let cursor = sample_record_id(last);
    let endpoint = format!(
        "{}/v1/samples",
        config.effective_telemetry_endpoint().trim_end_matches('/')
    );
    if !endpoint
        .parse::<ureq::http::Uri>()
        .is_ok_and(|uri| uri.scheme_str() == Some("https"))
    {
        debug!("telemetry uploads require HTTPS");
        return;
    }
    let provider_ids = collect_provider_account_ids(config, paths);
    let payload = build_sample_payload_range(&store.quota_burn_samples, range, &provider_ids);
    if payload.is_empty() {
        // Nothing in the batch is worth sending; move past it.
        save_upload_cursor(paths, cursor);
        return;
    }
    let body = serde_json::json!({ "samples": payload });
    let agent = ureq::Agent::config_builder()
        .timeout_global(Some(TELEMETRY_UPLOAD_TIMEOUT))
        .max_redirects(0)
        .build()
        .new_agent();
    let mut response = match agent.post(&endpoint).send_json(&body) {
        Ok(response) => response,
        Err(err) => {
            debug!(%err, %endpoint, "opt-in telemetry upload failed");
            return;
        }
    };
    // Samples refused for the daily budget are sent again later, so the cursor stays.
    let refused = response
        .body_mut()
        .read_json::<serde_json::Value>()
        .ok()
        .and_then(|reply| reply.get("over_daily_limit")?.as_u64());
    if refused == Some(0) {
        save_upload_cursor(paths, cursor);
    }
}

fn save_upload_cursor(paths: &XdgPaths, cursor: String) {
    if let Err(err) = TelemetryStore::update_locked(&paths.telemetry_file, |store| {
        store.uploaded_through = Some(cursor);
    }) {
        debug!(%err, "failed to save the telemetry upload cursor");
    }
}

/// Default session cap used by the dashboard telemetry views.
#[must_use]
pub(crate) const fn default_max_sessions() -> usize {
    DEFAULT_MAX_TELEMETRY_SESSIONS
}

/// Empirical subscription-quota weight ratios pulled from the telemetry server (`/v1/weights.json`).
#[derive(Debug, Clone, Copy)]
pub(crate) struct CommunityWeightPrior {
    pub(crate) cache_read_ratio: f64,
    pub(crate) output_ratio: f64,
}

#[derive(serde::Deserialize)]
struct CommunityWeightsResponse {
    models: Vec<CommunityWeightRow>,
}

#[derive(serde::Deserialize)]
struct CommunityWeightRow {
    provider: String,
    model: String,
    #[serde(default)]
    effort: String,
    window_name: String,
    samples: usize,
    #[serde(default)]
    weights_ready: Option<bool>,
    cache_read_ratio: f64,
    output_ratio: f64,
}

/// Minimum server sample count before adopting a community weight prior.
const MIN_COMMUNITY_PRIOR_SAMPLES: usize = 4;

/// Fetches community-calibrated `5h` quota weight ratios when telemetry sharing is enabled.
#[must_use]
pub(crate) fn pull_community_weights(config: &AppConfig) -> BTreeMap<String, CommunityWeightPrior> {
    if !config.telemetry_share {
        return BTreeMap::new();
    }
    let endpoint = format!(
        "{}/v1/weights.json",
        config.effective_telemetry_endpoint().trim_end_matches('/')
    );
    let agent = ureq::Agent::config_builder()
        .timeout_global(Some(TELEMETRY_UPLOAD_TIMEOUT))
        .build()
        .new_agent();
    let Ok(mut response) = agent.get(&endpoint).call() else {
        debug!(%endpoint, "community weights pull failed");
        return BTreeMap::new();
    };
    let Ok(parsed) = response.body_mut().read_json::<CommunityWeightsResponse>() else {
        debug!(%endpoint, "community weights response parse failed");
        return BTreeMap::new();
    };
    parsed.into_priors()
}

impl CommunityWeightsResponse {
    /// Keys priors by `provider/model`. Rows that differ only by reasoning effort compete and the
    /// one with the most samples wins; true duplicates (same effort) are dropped as ambiguous.
    fn into_priors(self) -> BTreeMap<String, CommunityWeightPrior> {
        let mut priors: BTreeMap<String, (String, usize, CommunityWeightPrior)> = BTreeMap::new();
        let mut ambiguous = std::collections::BTreeSet::new();
        for row in self.models {
            if row.window_name != "5h"
                || row.weights_ready == Some(false)
                || row.samples < MIN_COMMUNITY_PRIOR_SAMPLES
                || !row.cache_read_ratio.is_finite()
                || !row.output_ratio.is_finite()
                || row.cache_read_ratio <= 0.0
                || row.output_ratio <= 0.0
            {
                continue;
            }
            let key = format!("{}/{}", row.provider, row.model);
            let prior = CommunityWeightPrior {
                cache_read_ratio: row.cache_read_ratio,
                output_ratio: row.output_ratio,
            };
            match priors.get(&key) {
                Some((effort, _, _)) if *effort == row.effort => {
                    ambiguous.insert(key);
                }
                Some((_, samples, _)) if *samples >= row.samples => {}
                _ => {
                    priors.insert(key, (row.effort, row.samples, prior));
                }
            }
        }
        priors
            .into_iter()
            .filter(|(key, _)| !ambiguous.contains(key))
            .map(|(key, (_, _, prior))| (key, prior))
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::{
        CommunityWeightsResponse, MAX_UPLOAD_SAMPLES, MIN_COMMUNITY_PRIOR_SAMPLES,
        build_sample_payload, build_sample_payload_range, collect_provider_account_ids,
        collect_telemetry_for, sample_record_id, samples_to_upload, window_key_hash,
    };
    use chrono::{Duration, Utc};
    use std::fs;
    use tempfile::TempDir;
    use toly_core::{
        AccountConfig, AccountId, AccountLabel, ContextBandTokens, ModelBucket, PlanKind,
        ProviderKind, QuotaBurnSample, QuotaModelAttribution, TelemetryProvenance, TokenUsage,
    };
    use toly_store::{AppConfig, TelemetryLedger, TelemetryStore, XdgPaths};

    #[test]
    fn community_priors_accept_legacy_rows_and_respect_explicit_readiness() {
        let legacy = serde_json::json!({
            "provider": "claude",
            "model": "legacy",
            "window_name": "5h",
            "samples": MIN_COMMUNITY_PRIOR_SAMPLES,
            "cache_read_ratio": 0.5,
            "output_ratio": 2.0,
        });
        let mut ready = legacy.clone();
        ready["model"] = serde_json::json!("ready");
        ready["weights_ready"] = serde_json::json!(true);
        let mut unready = legacy.clone();
        unready["model"] = serde_json::json!("unready");
        unready["weights_ready"] = serde_json::json!(false);
        let mut duplicate = ready.clone();
        duplicate["model"] = serde_json::json!("duplicate");
        let parsed: CommunityWeightsResponse = serde_json::from_value(serde_json::json!({
            "models": [legacy, ready, unready, duplicate.clone(), duplicate],
        }))
        .expect("community weights response");
        let priors = parsed.into_priors();
        assert_eq!(
            priors.keys().map(String::as_str).collect::<Vec<_>>(),
            ["claude/legacy", "claude/ready"]
        );
    }

    fn upload_test_sample(
        now: chrono::DateTime<Utc>,
        account: &str,
        delta_pct: u8,
    ) -> QuotaBurnSample {
        QuotaBurnSample {
            provenance: TelemetryProvenance {
                toly_version: "0.9.0".to_owned(),
                harness_version: Some("claude-code-2.1".to_owned()),
                parser_revision: 2,
                plan_kind: PlanKind::Subscription,
                machine_id: None,
                captured_at: now,
            },
            timestamp_start: now - Duration::minutes(15),
            timestamp_end: now,
            account_id: account.parse().expect("account id"),
            provider: ProviderKind::Claude,
            model: Some("claude-sonnet-4-6".to_owned()),
            effort: None,
            model_attribution: QuotaModelAttribution::Verified,
            window_name: "5h".to_owned(),
            bucket: ModelBucket::default_bucket(),
            window_resets_at: Some(now + Duration::hours(4)),
            quota_before_pct: 90,
            quota_after_pct: 90 - delta_pct,
            quota_delta_pct: delta_pct,
            plan_tier: None,
            tokens_delta: TokenUsage {
                uncached_input: 1_000,
                cache_read: 50_000,
                cache_write_5m: 2_000,
                cache_write_1h: 500,
                cache_write_unknown: 100,
                output: 3_000,
                reasoning_output: 1_200,
            },
            turns_delta: 4,
            context_bands: ContextBandTokens {
                under_100k: 20_000,
                band_100k_200k: 30_000,
                band_200k_272k: 1_000,
                band_272k_500k: 0,
                over_500k: 0,
            },
            peak_context_tokens: 210_000,
            cold_miss_turns: 1,
            spontaneous_eviction_turns: 2,
            compactions_in_interval: 1,
            reported_cost_usd_delta: Some(0.42),
            quota_before_hundredths: None,
            quota_after_hundredths: None,
        }
    }

    #[test]
    fn upload_cursor_batches_each_sample_once_with_opaque_ids() {
        let now = Utc::now();
        let a = upload_test_sample(now, "claude-a", 5);
        let b = upload_test_sample(now, "claude-b", 5);
        assert_eq!(sample_record_id(&a), sample_record_id(&b));
        assert_eq!(sample_record_id(&a).len(), 16);

        // Only what follows the acknowledged sample is sent, oldest first, in batches.
        let history: Vec<_> = (1..=MAX_UPLOAD_SAMPLES + 5)
            .map(|turns| QuotaBurnSample {
                turns_delta: u64::try_from(turns).expect("small"),
                ..upload_test_sample(now, "claude-a", 5)
            })
            .collect();
        let first = samples_to_upload(&history, None);
        assert_eq!(first.len(), MAX_UPLOAD_SAMPLES);
        assert_eq!(first[0].turns_delta, 1);
        let cursor = sample_record_id(first.last().expect("batch"));
        let next = samples_to_upload(&history, Some(&cursor));
        assert_eq!(next.len(), 5);
        let after = u64::try_from(MAX_UPLOAD_SAMPLES + 1).expect("small");
        assert_eq!(next[0].turns_delta, after);
        let done = sample_record_id(history.last().expect("sample"));
        assert_eq!(samples_to_upload(&history, Some(&done)).len(), 0);
        // A cursor whose sample was pruned starts over; the server drops the repeats.
        assert_eq!(
            samples_to_upload(&history, Some("gone")).len(),
            MAX_UPLOAD_SAMPLES
        );
    }

    #[test]
    fn upload_payload_sends_numbers_only_and_precise_sub_percent_drops() {
        let now = Utc::now();
        let a = upload_test_sample(now, "claude-a", 5);
        let zero_drop = upload_test_sample(now, "claude-a", 0);

        let payload = build_sample_payload(&[a, zero_drop]);
        assert_eq!(payload.len(), 1);
        let row = &payload[0];
        assert_eq!(row["quota_before_pct"], 90);
        assert_eq!(row["quota_after_pct"], 85);
        assert_eq!(row["quota_delta_pct"], 5);
        assert_eq!(row["cache_write"], 2_600);
        assert_eq!(row["cache_write_5m"], 2_000);
        assert_eq!(row["cache_write_1h"], 500);
        assert_eq!(row["cache_write_unknown"], 100);
        assert_eq!(row["reasoning_output"], 1_200);
        assert_eq!(row["spontaneous_eviction_turns"], 2);
        assert_eq!(row["reported_cost_usd_delta"], 0.42);
        assert_eq!(row["harness_version"], "claude-code-2.1");
        assert_eq!(row["context_bands"]["band_200k_272k"], 1_000);
        assert_eq!(row["single_model"], true);
        assert_eq!(row["model_attribution"], "verified");
        assert!(row.get("account_id").is_none());
        // No clock time leaves the machine: the dedup key is the opaque record hash.
        assert!(row.get("window_key").is_none());
        assert_eq!(row["interval_key"], row["record_id"]);
        assert_eq!(row["quota_delta_hundredths"], 500);

        // A precise drop under one whole point is still sent, with the tier.
        let mut precise = upload_test_sample(now, "claude-a", 0);
        precise.quota_before_hundredths = Some(5_000);
        precise.quota_after_hundredths = Some(4_963);
        precise.plan_tier = Some("max".to_owned());
        let payload = build_sample_payload(&[precise]);
        assert_eq!(payload.len(), 1);
        assert_eq!(payload[0]["quota_delta_hundredths"], 37);
        assert_eq!(payload[0]["plan_tier"], "max");
    }

    #[test]
    fn collect_telemetry_writes_each_turn_to_the_ledger_once() {
        let dir = TempDir::new().expect("tempdir");
        let paths = XdgPaths::under(dir.path());
        let id: AccountId = "claude-rec".parse().expect("account id");
        let mut config = AppConfig::default();
        config.accounts.push(AccountConfig::new(
            id.clone(),
            ProviderKind::Claude,
            AccountLabel::default(),
        ));

        let session_dir = paths.profiles_dir.join("claude/claude-rec/projects/proj");
        fs::create_dir_all(&session_dir).expect("mkdir projects");
        let ts = Utc::now().to_rfc3339();
        let line = format!(
            r#"{{"timestamp":"{ts}","message":{{"model":"claude-sonnet-4-6","usage":{{"input_tokens":500,"cache_creation_input_tokens":100,"cache_read_input_tokens":10000,"output_tokens":200}}}}}}"#
        );
        fs::write(session_dir.join("ses-rec.jsonl"), format!("{line}\n"))
            .expect("write transcript");

        let ledger = TelemetryLedger::for_telemetry_file(&paths.telemetry_file);
        let turns = || {
            ledger
                .read_all()
                .expect("read ledger")
                .into_iter()
                .filter(|entry| matches!(entry, toly_store::LedgerEntry::Turn(_)))
                .count()
        };

        let summaries = collect_telemetry_for(&config, &paths, None, 10);
        assert_eq!(summaries.len(), 1);
        let stored = TelemetryStore::load(&paths.telemetry_file).expect("load telemetry");
        assert_eq!(stored.pending_ledger_entries.len(), 0);
        assert_eq!(turns(), 1);

        // Collecting the unchanged transcript again records nothing twice.
        let _ = collect_telemetry_for(&config, &paths, None, 10);
        assert_eq!(turns(), 1);
    }

    #[test]
    fn payload_keeps_one_window_per_interval_and_filters_short_or_oversized_spans() {
        let t0 = Utc::now() - Duration::hours(10);
        let sample_at = |account: &str,
                         window: &str,
                         start_mins: i64,
                         end_mins: i64,
                         delta_hundredths: u16,
                         turns: u64| QuotaBurnSample {
            provenance: TelemetryProvenance {
                toly_version: "0.9.0".to_owned(),
                harness_version: None,
                parser_revision: 2,
                plan_kind: PlanKind::Subscription,
                machine_id: None,
                captured_at: t0 + Duration::minutes(end_mins),
            },
            timestamp_start: t0 + Duration::minutes(start_mins),
            timestamp_end: t0 + Duration::minutes(end_mins),
            account_id: account.parse().expect("account id"),
            provider: ProviderKind::Claude,
            model: Some("claude-sonnet-4-6".to_owned()),
            effort: None,
            model_attribution: QuotaModelAttribution::Verified,
            window_name: window.to_owned(),
            bucket: ModelBucket::default_bucket(),
            window_resets_at: None,
            quota_before_pct: 90,
            quota_after_pct: 85,
            quota_delta_pct: u8::try_from(delta_hundredths / 100).unwrap_or(0),
            plan_tier: None,
            quota_before_hundredths: Some(9_000),
            quota_after_hundredths: Some(9_000 - delta_hundredths),
            tokens_delta: TokenUsage {
                uncached_input: 1_000,
                cache_read: 50_000,
                output: 2_000,
                ..TokenUsage::default()
            },
            turns_delta: turns,
            context_bands: ContextBandTokens::default(),
            peak_context_tokens: 51_000,
            cold_miss_turns: 0,
            spontaneous_eviction_turns: 0,
            compactions_in_interval: 0,
            reported_cost_usd_delta: None,
        };

        // Two windows of the same account covering the same turns: larger drop (5h) wins.
        let five_h_1 = sample_at("claude-a", "5h", 0, 30, 500, 4);
        let weekly_same = sample_at("claude-a", "weekly", 0, 30, 100, 4);
        let five_h_2 = sample_at("claude-a", "5h", 30, 60, 400, 3);
        // A spanning weekly interval covering both 5h intervals is also dropped.
        let weekly_span = sample_at("claude-a", "weekly", 0, 60, 180, 7);
        // Different account at the exact same time is kept independently.
        let other_account = sample_at("claude-b", "5h", 0, 30, 300, 2);
        // Fewer than 2 turns is dropped.
        let one_turn = sample_at("claude-c", "5h", 0, 15, 200, 1);
        // Longer than the 5h window (301 min > 300 min) is dropped; exact 300 min is kept.
        let too_long_5h = sample_at("claude-d", "300m", 0, 301, 600, 5);
        let exact_5h = sample_at("claude-e", "current session", 0, 300, 600, 5);
        // Longer than weekly (7d + 1m) is dropped.
        let too_long_weekly = sample_at("claude-f", "weekly", 0, 7 * 24 * 60 + 1, 200, 5);

        let payload = build_sample_payload(&[
            five_h_1,
            weekly_same,
            five_h_2,
            weekly_span,
            other_account,
            one_turn,
            too_long_5h,
            exact_5h,
            too_long_weekly,
        ]);
        let kept: Vec<(&str, u64)> = payload
            .iter()
            .map(|row| {
                (
                    row["window_name"].as_str().expect("window"),
                    row["quota_delta_hundredths"].as_u64().expect("drop"),
                )
            })
            .collect();
        assert_eq!(
            kept,
            vec![
                ("5h", 500),
                ("5h", 400),
                ("5h", 300),
                ("current session", 600),
            ]
        );
    }

    #[test]
    fn provider_account_ids_read_profiles_only_and_window_key_rounds_reset_times() {
        let dir = TempDir::new().expect("temp dir");
        let paths = XdgPaths::under(dir.path());
        let claude_id: AccountId = "my-secret-claude-name".parse().expect("id");
        let codex_id: AccountId = "my-secret-codex-name".parse().expect("id");
        let copilot_id: AccountId = "my-secret-copilot-name".parse().expect("id");
        let make_account = |id: &AccountId, provider: ProviderKind, label: &str| {
            AccountConfig::new(
                id.clone(),
                provider,
                label.parse::<AccountLabel>().expect("label"),
            )
        };
        let config = AppConfig {
            accounts: vec![
                make_account(&claude_id, ProviderKind::Claude, "Claude"),
                make_account(&codex_id, ProviderKind::Codex, "Codex"),
                make_account(&copilot_id, ProviderKind::Copilot, "Copilot"),
            ],
            ..AppConfig::default()
        };

        let claude_profile = paths.profiles_dir.join("claude").join(claude_id.as_str());
        fs::create_dir_all(&claude_profile).expect("claude profile");
        fs::write(
            claude_profile.join(".claude.json"),
            r#"{"oauthAccount":{"accountUuid":"uuid-claude-123"}}"#,
        )
        .expect("write .claude.json");

        let codex_profile = paths.profiles_dir.join("codex").join(codex_id.as_str());
        fs::create_dir_all(&codex_profile).expect("codex profile");
        fs::write(
            codex_profile.join("auth.json"),
            r#"{"tokens":{"account_id":"acct-codex-456"}}"#,
        )
        .expect("write auth.json");

        let provider_ids = collect_provider_account_ids(&config, &paths);
        assert_eq!(
            provider_ids.get(&claude_id).map(String::as_str),
            Some("uuid-claude-123")
        );
        assert_eq!(
            provider_ids.get(&codex_id).map(String::as_str),
            Some("acct-codex-456")
        );
        // Provider without a stable id gets no entry, never its local account name.
        assert!(!provider_ids.contains_key(&copilot_id));

        let reset_base = chrono::DateTime::from_timestamp(1_800_000_000, 0).expect("ts");
        let key_a = window_key_hash(
            ProviderKind::Claude,
            "uuid-claude-123",
            "current session",
            reset_base - Duration::minutes(2),
        );
        let key_b = window_key_hash(
            ProviderKind::Claude,
            "uuid-claude-123",
            "5h",
            reset_base + Duration::minutes(3),
        );
        let key_next = window_key_hash(
            ProviderKind::Claude,
            "uuid-claude-123",
            "5h",
            reset_base + Duration::hours(5),
        );
        assert_eq!(key_a.len(), 64);
        assert_eq!(key_a, key_b);
        assert_ne!(key_a, key_next);
        assert_ne!(
            key_a,
            window_key_hash(ProviderKind::Claude, claude_id.as_str(), "5h", reset_base)
        );
    }

    #[test]
    fn payload_emits_window_key_only_with_provider_id_and_reset_never_account_hash() {
        let claude_id: AccountId = "my-secret-claude-name".parse().expect("id");
        let copilot_id: AccountId = "my-secret-copilot-name".parse().expect("id");
        let provider_ids =
            std::collections::BTreeMap::from([(claude_id.clone(), "uuid-claude-123".to_owned())]);
        let reset_base = chrono::DateTime::from_timestamp(1_800_000_000, 0).expect("ts");
        let reset_next = reset_base + Duration::hours(5);
        let now = Utc::now();

        let make_sample = |account_id: &AccountId,
                           provider: ProviderKind,
                           window_name: &str,
                           offset_mins: i64,
                           resets_at: Option<chrono::DateTime<Utc>>| {
            QuotaBurnSample {
                provenance: TelemetryProvenance {
                    toly_version: "0.9.0".to_owned(),
                    harness_version: None,
                    parser_revision: 2,
                    plan_kind: PlanKind::Subscription,
                    machine_id: None,
                    captured_at: now,
                },
                timestamp_start: now + Duration::minutes(offset_mins),
                timestamp_end: now + Duration::minutes(offset_mins + 10),
                account_id: account_id.clone(),
                provider,
                model: Some("claude-sonnet-4-6".to_owned()),
                effort: None,
                model_attribution: QuotaModelAttribution::Verified,
                window_name: window_name.to_owned(),
                bucket: ModelBucket::default_bucket(),
                window_resets_at: resets_at,
                quota_before_pct: 90,
                quota_after_pct: 85,
                quota_delta_pct: 5,
                plan_tier: None,
                quota_before_hundredths: Some(9_010),
                quota_after_hundredths: Some(8_510),
                tokens_delta: TokenUsage {
                    uncached_input: 1_000,
                    cache_read: 50_000,
                    output: 2_000,
                    ..TokenUsage::default()
                },
                turns_delta: 3,
                context_bands: ContextBandTokens::default(),
                peak_context_tokens: 51_000,
                cold_miss_turns: 0,
                spontaneous_eviction_turns: 0,
                compactions_in_interval: 0,
                reported_cost_usd_delta: None,
            }
        };

        let samples = vec![
            make_sample(
                &claude_id,
                ProviderKind::Claude,
                "current session",
                0,
                Some(reset_base - Duration::minutes(2)),
            ),
            make_sample(&claude_id, ProviderKind::Claude, "5h", 20, Some(reset_next)),
            make_sample(&claude_id, ProviderKind::Claude, "5h", 40, None),
            make_sample(
                &copilot_id,
                ProviderKind::Copilot,
                "5h",
                0,
                Some(reset_base),
            ),
        ];
        let payload = build_sample_payload_range(&samples, 0..samples.len(), &provider_ids);
        let key_a = window_key_hash(ProviderKind::Claude, "uuid-claude-123", "5h", reset_base);
        let key_next = window_key_hash(ProviderKind::Claude, "uuid-claude-123", "5h", reset_next);

        assert_eq!(payload.len(), 4);
        assert_eq!(payload[0]["window_key"].as_str(), Some(key_a.as_str()));
        assert_eq!(payload[1]["window_key"].as_str(), Some(key_next.as_str()));
        assert!(payload[2].get("window_key").is_none());
        assert!(payload[3].get("window_key").is_none());
        for row in &payload {
            assert!(row.get("account_hash").is_none());
            let raw = row.to_string();
            assert!(!raw.contains("uuid-claude-123"));
            assert!(!raw.contains("my-secret-claude-name"));
        }
        assert_eq!(payload[0]["quota_before_hundredths"].as_u64(), Some(9_010));
        assert_eq!(payload[0]["quota_after_hundredths"].as_u64(), Some(8_510));
        assert!(payload[0]["api_cost_usd"].as_f64().is_some_and(|c| c > 0.0));
    }

    #[test]
    fn payload_omits_api_cost_usd_when_model_has_no_known_price() {
        let now = Utc::now();
        let unpriced = QuotaBurnSample {
            provenance: TelemetryProvenance {
                toly_version: "0.9.0".to_owned(),
                harness_version: None,
                parser_revision: 2,
                plan_kind: PlanKind::Subscription,
                machine_id: None,
                captured_at: now,
            },
            timestamp_start: now - Duration::minutes(10),
            timestamp_end: now,
            account_id: "copilot-a".parse().expect("id"),
            provider: ProviderKind::Copilot,
            model: Some("custom-model".to_owned()),
            effort: None,
            model_attribution: QuotaModelAttribution::Verified,
            window_name: "5h".to_owned(),
            bucket: ModelBucket::default_bucket(),
            window_resets_at: None,
            quota_before_pct: 90,
            quota_after_pct: 85,
            quota_delta_pct: 5,
            plan_tier: None,
            quota_before_hundredths: Some(9_000),
            quota_after_hundredths: Some(8_500),
            tokens_delta: TokenUsage {
                uncached_input: 1_000,
                cache_read: 50_000,
                output: 2_000,
                ..TokenUsage::default()
            },
            turns_delta: 3,
            context_bands: ContextBandTokens::default(),
            peak_context_tokens: 51_000,
            cold_miss_turns: 0,
            spontaneous_eviction_turns: 0,
            compactions_in_interval: 0,
            reported_cost_usd_delta: None,
        };
        let payload = build_sample_payload(&[unpriced]);
        assert_eq!(payload.len(), 1);
        assert!(payload[0].get("api_cost_usd").is_none());
    }
}
