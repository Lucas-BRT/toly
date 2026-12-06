use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

/// Maximum samples accepted per HTTP batch.
pub const MAX_BATCH_SIZE: usize = 200;
/// Minimum single-model samples before publishing empirical weights (`early` threshold).
pub const MIN_SAMPLES_FOR_WEIGHTS: usize = 4;
/// Interval count threshold for `medium` confidence.
pub const MEDIUM_CONFIDENCE_SAMPLES: usize = 10;
/// Interval count threshold for `high` confidence.
pub const HIGH_CONFIDENCE_SAMPLES: usize = 25;

const MAX_METADATA_BYTES: usize = 128;
const MAX_PROVIDER_BYTES: usize = 64;
const MAX_MODEL_BYTES: usize = 128;
const MAX_WINDOW_BYTES: usize = 32;
/// Longest accepted reasoning-effort label (`minimal`, `xhigh`, ...).
const MAX_EFFORT_BYTES: usize = 16;
const MAX_QUOTA_DELTA_PCT: i64 = 100;
const MAX_QUOTA_HUNDREDTHS: i64 = MAX_QUOTA_DELTA_PCT * 100;
/// Length of a lowercase hex-encoded SHA-256 per-window key.
const WINDOW_KEY_HEX_LEN: usize = 64;
/// Upper bound for a single interval's API-rate cost in USD.
const MAX_API_COST_USD: f64 = 10_000.0;
/// Largest `f64` strictly below `2^64` (`u64::MAX - 2047`), safe to cast directly to `u64`.
const MAX_EXACT_U64_F64: f64 = 18_446_744_073_709_549_568.0;

#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
pub struct IngestBatch {
    pub samples: Vec<QuotaSampleIn>,
}

/// Anonymized numeric quota-drop sample sent by opt-in `toly` clients.
#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
pub struct QuotaSampleIn {
    pub toly_version: String,
    #[serde(default = "default_parser_revision")]
    pub parser_revision: i64,
    pub provider: String,
    pub model: String,
    /// Reasoning effort reported apart from the model id (e.g. Codex `low`); empty when unknown
    /// or when the provider bakes it into `model`.
    #[serde(default)]
    pub effort: String,
    #[serde(default = "default_plan_kind")]
    pub plan_kind: String,
    pub window_name: String,
    #[serde(default)]
    pub bucket: String,
    pub quota_delta_pct: i64,
    /// Quota burned in hundredths of a percent: exact for providers that report fractions,
    /// otherwise `quota_delta_pct * 100`. Zero from clients that predate it.
    #[serde(default)]
    pub quota_delta_hundredths: i64,
    /// Reasoning output tokens, when the provider reports them apart from output.
    #[serde(default)]
    pub reasoning_output: i64,
    /// Subscription tier (`pro`, `max`, `plus`, ...); empty when the provider doesn't say.
    #[serde(default)]
    pub plan_tier: String,
    pub uncached_input: i64,
    pub cache_read: i64,
    #[serde(default)]
    pub cache_write: i64,
    pub output_tokens: i64,
    pub turns_delta: i64,
    #[serde(default)]
    pub peak_context_tokens: i64,
    #[serde(default)]
    pub cold_miss_turns: i64,
    #[serde(default)]
    pub compactions_in_interval: i64,
    #[serde(default = "default_true")]
    pub single_model: bool,
    /// Optional client-side timestamp bucket (minute precision) for deduplication.
    #[serde(default)]
    pub interval_key: String,
    /// Opaque lowercase hex SHA-256 of
    /// `("toly-window-v1" | provider | provider account id | canonical window | rounded reset)`.
    #[serde(default)]
    pub window_key: String,
    #[serde(default)]
    pub quota_before_pct: i64,
    #[serde(default)]
    pub quota_after_pct: i64,
    #[serde(default)]
    pub quota_before_hundredths: i64,
    #[serde(default)]
    pub quota_after_hundredths: i64,
    /// Interval token cost priced at API rates in USD; absent when the model has no price.
    #[serde(default)]
    pub api_cost_usd: Option<f64>,
}

fn default_parser_revision() -> i64 {
    2
}

fn default_plan_kind() -> String {
    "subscription".to_owned()
}

fn default_true() -> bool {
    true
}

/// Canonicalizes provider window labels (e.g. Codex `300m` -> `5h`, `10080m` -> `weekly`).
pub fn normalize_window(raw: &str) -> String {
    let name = raw.trim().to_ascii_lowercase();
    match name.as_str() {
        "300m" | "5h" | "5hr" | "5hours" | "rolling" => return "5h".to_owned(),
        "10080m" | "7d" | "week" | "weekly" => return "weekly".to_owned(),
        _ => {}
    }
    // Claude Code names its windows as its usage screen does: "current session",
    // "current week (all models)" and per-model "current week (opus)".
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

impl QuotaSampleIn {
    pub fn validate(&self) -> Result<(), &'static str> {
        if [
            &self.toly_version,
            &self.plan_kind,
            &self.bucket,
            &self.interval_key,
        ]
        .iter()
        .any(|field| field.len() > MAX_METADATA_BYTES)
        {
            return Err("telemetry metadata too long");
        }
        if self.provider.trim().is_empty() || self.provider.len() > MAX_PROVIDER_BYTES {
            return Err("invalid provider");
        }
        if self.model.trim().is_empty() || self.model.len() > MAX_MODEL_BYTES {
            return Err("invalid model");
        }
        if self.effort.len() > MAX_EFFORT_BYTES
            || !self
                .effort
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
        {
            return Err("invalid effort");
        }
        if self.window_name.trim().is_empty() || self.window_name.len() > MAX_WINDOW_BYTES {
            return Err("invalid window_name");
        }
        if !(0..=MAX_QUOTA_DELTA_PCT).contains(&self.quota_delta_pct)
            || !(1..=MAX_QUOTA_HUNDREDTHS).contains(&self.quota_hundredths())
        {
            return Err("quota delta must be above 0 and at most 100%");
        }
        if !self.window_key.is_empty()
            && (self.window_key.len() != WINDOW_KEY_HEX_LEN
                || !self
                    .window_key
                    .bytes()
                    .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)))
        {
            return Err("invalid window_key");
        }
        if !(0..=MAX_QUOTA_DELTA_PCT).contains(&self.quota_before_pct)
            || !(0..=MAX_QUOTA_DELTA_PCT).contains(&self.quota_after_pct)
            || !(0..=MAX_QUOTA_HUNDREDTHS).contains(&self.quota_before_hundredths)
            || !(0..=MAX_QUOTA_HUNDREDTHS).contains(&self.quota_after_hundredths)
        {
            return Err("quota bounds out of range");
        }
        if (self.quota_before_hundredths > 0 || self.quota_after_hundredths > 0)
            && self.quota_after_hundredths >= self.quota_before_hundredths
        {
            return Err("invalid quota_before_hundredths/quota_after_hundredths range");
        }
        if let Some(cost) = self.api_cost_usd
            && (!cost.is_finite() || cost <= 0.0 || cost > MAX_API_COST_USD)
        {
            return Err("invalid api_cost_usd");
        }
        if self.plan_tier.len() > MAX_EFFORT_BYTES
            || !self
                .plan_tier
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-' || b == b'_')
        {
            return Err("invalid plan_tier");
        }
        if self.reasoning_output < 0 {
            return Err("token/turn counts must be non-negative (turns > 0)");
        }
        if self.uncached_input < 0
            || self.cache_read < 0
            || self.cache_write < 0
            || self.output_tokens < 0
            || self.turns_delta <= 0
        {
            return Err("token/turn counts must be non-negative (turns > 0)");
        }
        if [
            self.uncached_input,
            self.cache_read,
            self.cache_write,
            self.output_tokens,
        ] == [0; 4]
        {
            return Err("zero total tokens");
        }
        Ok(())
    }

    /// Quota burned in hundredths of a percent, from whichever field the client sent.
    pub fn quota_hundredths(&self) -> i64 {
        if self.quota_delta_hundredths > 0 {
            self.quota_delta_hundredths
        } else {
            self.quota_delta_pct.saturating_mul(100)
        }
    }

    /// Remaining quota `(before, after)` in hundredths when the sample reports bounds.
    pub fn quota_range_hundredths(&self) -> Option<(i64, i64)> {
        let (before, after) = if self.quota_before_hundredths > 0 || self.quota_after_hundredths > 0
        {
            (self.quota_before_hundredths, self.quota_after_hundredths)
        } else if self.quota_before_pct > 0 || self.quota_after_pct > 0 {
            (
                self.quota_before_pct.saturating_mul(100),
                self.quota_after_pct.saturating_mul(100),
            )
        } else {
            return None;
        };
        (after >= 0 && before > after && before <= MAX_QUOTA_HUNDREDTHS).then_some((before, after))
    }

    /// Deterministic deduplication hash without storing any client identity.
    pub fn dedup_hash(&self) -> String {
        let mut h = Sha256::new();
        for part in [
            self.provider.as_str(),
            self.model.as_str(),
            self.window_name.as_str(),
            self.interval_key.as_str(),
        ] {
            h.update(part.as_bytes());
            h.update(b"|");
        }
        for n in [
            self.quota_delta_pct,
            self.uncached_input,
            self.cache_read,
            self.cache_write,
            self.output_tokens,
            self.turns_delta,
            self.peak_context_tokens,
        ] {
            h.update(n.to_le_bytes());
        }
        // Appended only when present, so hashes of samples without effort stay unchanged.
        if !self.effort.is_empty() {
            h.update(b"|effort|");
            h.update(self.effort.as_bytes());
        }
        hex::encode(h.finalize())
    }
}

#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct IngestResponse {
    pub accepted: usize,
    pub duplicates: usize,
    pub rejected: usize,
    /// Always 0: the store rotates out its oldest rows instead of refusing new ones. Kept so
    /// that older clients reading the field still parse the response.
    pub at_capacity: usize,
    /// New samples refused because this client used its daily budget; the client sends
    /// them again with a later upload.
    pub over_daily_limit: usize,
}

#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
pub struct ModelWeightReport {
    pub provider: String,
    pub model: String,
    /// Reasoning effort; empty when the provider bakes it into `model` or did not report it.
    #[serde(default)]
    pub effort: String,
    pub window_name: String,
    pub samples: usize,
    pub total_turns: i64,
    /// Sum of the quota drops, in percent (fractional when clients sent hundredths).
    pub total_quota_pct: f64,
    pub avg_quota_per_turn: f64,
    pub uncached_pct_per_mtok: f64,
    pub cache_read_pct_per_mtok: f64,
    pub output_pct_per_mtok: f64,
    pub cache_read_ratio: f64,
    pub output_ratio: f64,
    /// Legacy 3-weight ratios are no longer fitted; relative token weights come from API prices.
    #[serde(default)]
    pub weights_ready: bool,
    /// Fitted quota hundredths per API dollar (weighted median after >3x outlier exclusion).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub quota_hundredths_per_usd: Option<f64>,
    /// Priced samples kept to fit `quota_hundredths_per_usd`.
    #[serde(default)]
    pub factor_samples: usize,
    /// Priced samples excluded because their ratio exceeded 3x the median.
    #[serde(default)]
    pub outliers_excluded: usize,
    pub mae_pct: f64,
    pub confidence: String,
}

impl ModelWeightReport {
    /// Stable identifier used to preserve open disclosure state across HTMX updates.
    pub fn key(&self) -> String {
        format!(
            "{}|{}|{}|{}",
            self.provider, self.model, self.effort, self.window_name
        )
    }

    /// Model label for display: `model · effort` when effort is reported separately.
    pub fn display_model(&self) -> String {
        if self.effort.is_empty() {
            self.model.clone()
        } else {
            format!("{} · {}", self.model, self.effort)
        }
    }

    /// Estimated turns available across a full 100% quota window at the observed average burn.
    pub fn estimated_turns_per_window(&self) -> Option<u64> {
        if self.avg_quota_per_turn > 0.0 && self.avg_quota_per_turn.is_finite() {
            round_to_u64((100.0 / self.avg_quota_per_turn).max(1.0))
        } else {
            None
        }
    }
}

/// Rounds a finite, non-negative `f64` to `u64`, saturating at `u64::MAX`.
#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "range checked above"
)]
fn round_to_u64(value: f64) -> Option<u64> {
    if !value.is_finite() || value < 0.0 {
        return None;
    }
    let rounded = value.round();
    if rounded > MAX_EXACT_U64_F64 {
        return Some(u64::MAX);
    }
    Some(rounded as u64)
}

/// Converts a non-negative integer count to `f64`, clamping negative inputs to `0.0`.
#[expect(clippy::cast_precision_loss, reason = "counts stay far below 2^53")]
pub(crate) fn count_to_f64(value: i64) -> f64 {
    value.max(0) as f64
}

#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
pub struct PublicReport {
    pub generated_at: String,
    pub total_samples: usize,
    pub total_turns: i64,
    pub models: Vec<ModelWeightReport>,
}

pub fn confidence_label(samples: usize) -> &'static str {
    if samples >= HIGH_CONFIDENCE_SAMPLES {
        "high"
    } else if samples >= MEDIUM_CONFIDENCE_SAMPLES {
        "medium"
    } else if samples >= MIN_SAMPLES_FOR_WEIGHTS {
        "early"
    } else {
        "low"
    }
}

#[cfg(test)]
mod proptests {
    use super::*;
    use proptest::prelude::*;

    fn valid_sample_strategy() -> impl Strategy<Value = QuotaSampleIn> {
        (
            "[a-z0-9._-]{1,16}",
            "[a-z0-9._-]{1,32}",
            prop_oneof![
                Just("5h".to_owned()),
                Just("weekly".to_owned()),
                Just("300m".to_owned())
            ],
            1_i64..=100,
            1_i64..=1_000_000,
            0_i64..=1_000_000,
            0_i64..=1_000_000,
            0_i64..=1_000_000,
            1_i64..=500,
            "[0-9T:-]{0,20}",
        )
            .prop_map(
                |(
                    provider,
                    model,
                    window_name,
                    quota_delta_pct,
                    uncached_input,
                    cache_read,
                    cache_write,
                    output_tokens,
                    turns_delta,
                    interval_key,
                )| QuotaSampleIn {
                    toly_version: "0.7.0".to_owned(),
                    parser_revision: 2,
                    provider,
                    model,
                    effort: String::new(),
                    plan_kind: "subscription".to_owned(),
                    window_name,
                    bucket: "default".to_owned(),
                    quota_delta_pct,
                    quota_delta_hundredths: 0,
                    reasoning_output: 0,
                    plan_tier: String::new(),
                    uncached_input,
                    cache_read,
                    cache_write,
                    output_tokens,
                    turns_delta,
                    peak_context_tokens: 0,
                    cold_miss_turns: 0,
                    compactions_in_interval: 0,
                    single_model: true,
                    interval_key,
                    window_key: String::new(),
                    quota_before_pct: 0,
                    quota_after_pct: 0,
                    quota_before_hundredths: 0,
                    quota_after_hundredths: 0,
                    api_cost_usd: None,
                },
            )
    }

    #[test]
    fn round_to_u64_handles_boundaries_and_invalid_inputs() {
        assert_eq!(round_to_u64(f64::NAN), None);
        assert_eq!(round_to_u64(f64::INFINITY), None);
        assert_eq!(round_to_u64(f64::NEG_INFINITY), None);
        assert_eq!(round_to_u64(-0.1), None);
        assert_eq!(round_to_u64(-0.0), Some(0));
        assert_eq!(round_to_u64(0.4), Some(0));
        assert_eq!(round_to_u64(0.5), Some(1));
        assert_eq!(round_to_u64(MAX_EXACT_U64_F64), Some(u64::MAX - 2_047));
        assert_eq!(round_to_u64(1e20), Some(u64::MAX));
    }

    #[test]
    fn count_to_f64_clamps_negative_and_preserves_counts() {
        assert!((count_to_f64(-5) - 0.0).abs() < f64::EPSILON);
        assert!((count_to_f64(0) - 0.0).abs() < f64::EPSILON);
        assert!((count_to_f64(1_000_000) - 1_000_000.0).abs() < f64::EPSILON);
        assert!((count_to_f64(1_i64 << 53) - 9_007_199_254_740_992.0).abs() < f64::EPSILON);
    }

    #[test]
    fn claude_window_labels_get_canonical_names() {
        assert_eq!(normalize_window("current session"), "5h");
        assert_eq!(normalize_window(" Current Week (all models) "), "weekly");
        assert_eq!(normalize_window("current week (opus)"), "weekly-opus");
        assert_eq!(normalize_window("current week (sonnet)"), "weekly-sonnet");
        assert_eq!(normalize_window("300m"), "5h");
        assert_eq!(normalize_window("gemini-daily"), "gemini-daily");
    }

    proptest! {
        #[test]
        fn valid_samples_always_pass_validation_and_hash_deterministically(
            sample in valid_sample_strategy()
        ) {
            prop_assert!(sample.validate().is_ok());
            let h1 = sample.dedup_hash();
            let h2 = sample.dedup_hash();
            prop_assert_eq!(&h1, &h2);
            prop_assert_eq!(h1.len(), 64);
        }

        #[test]
        fn out_of_range_quota_delta_is_rejected(
            mut sample in valid_sample_strategy(),
            bad_delta in prop_oneof![i64::MIN..=0_i64, 101_i64..=i64::MAX],
        ) {
            sample.quota_delta_pct = bad_delta;
            prop_assert!(sample.validate().is_err());
        }

        #[test]
        fn normalize_window_is_idempotent_and_canonical(raw in "\\PC{0,32}|current (session|week)[ ()a-z]{0,12}") {
            let once = normalize_window(&raw);
            let twice = normalize_window(&once);
            prop_assert_eq!(once, twice);
        }
    }
}
