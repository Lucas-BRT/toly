//! Account health and quota text.

use super::accounts::AccountState;
use super::theme::{Theme, ThemeRole};
use super::view::{THIN_METER_TRACK, thin_meter_segments, thin_meter_spans};
use super::{QUOTA_BAR_WIDTH, QUOTA_CRITICAL_PERCENT, QUOTA_LOW_PERCENT};
use crate::render::format_countdown;
use chrono::{DateTime, TimeDelta, Utc};
use ratatui::style::Style;
use ratatui::text::{Line, Span};
use std::collections::BTreeSet;
use toly_core::{
    AccountConfig, AccountHealth, AccountStatus, ModelBucket, ProviderKind, QuotaWindow,
    RESET_LABEL, RemainingPercent, WindowState,
};

/// From this age or distance on, time is told in days.
const DAYS_FROM_HOURS: i64 = 48;
/// Most windows named in one line.
const MAX_NAMED_WINDOWS: usize = 2;
/// Compact bar width for multi-bucket Home detail lines.
const DETAIL_BAR_WIDTH: usize = 5;
/// Width of the window name before its bar.
const NAME_WIDTH: usize = 18;

/// A duration in its largest useful unit: `12m`, `3h05m` or `4d`.
pub(super) fn span(duration: TimeDelta) -> String {
    let duration = duration.max(TimeDelta::zero());
    if duration.num_hours() >= DAYS_FROM_HOURS {
        format!("{}d", duration.num_days())
    } else {
        format_countdown(duration)
    }
}

pub(super) fn model_visible(status: &AccountStatus, model: &ModelBucket) -> bool {
    status.is_model_visible(model)
}

pub(super) fn model_scopes(status: &AccountStatus) -> Vec<ModelBucket> {
    status
        .model_buckets
        .iter()
        .filter(|(model, _)| model_visible(status, model))
        .map(|(_, scope)| scope.clone())
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect()
}

pub(super) fn quota_view_lines(
    provider: Option<toly_core::ProviderKind>,
    status: Option<&AccountStatus>,
    now: DateTime<Utc>,
    show_models: bool,
    scope_index: usize,
    theme: &Theme,
) -> Vec<Line<'static>> {
    let Some(status) = status else {
        return vec![Line::from("No quota data, press r")];
    };
    let mut entries = Vec::new();
    if show_models {
        let scopes = model_scopes(status);
        let selected_scope = scopes.get(scope_index % scopes.len().max(1));
        for (model, scope) in &status.model_buckets {
            if Some(scope) == selected_scope && model_visible(status, model) {
                entries.push(quota_line(
                    model.as_str(),
                    status.lowest_remaining_percent(model, now),
                    status.active_cooldown(model, now).is_some(),
                    theme,
                ));
            }
        }
        if entries.is_empty() {
            let msg = if provider == Some(ProviderKind::Opencode) {
                "No models in catalog"
            } else {
                "Model catalog: OpenCode only"
            };
            entries.push(Line::from(msg));
        }
    } else {
        for window in status
            .windows
            .iter()
            .filter(|window| window.remaining.is_some() || window.is_unlimited())
        {
            entries.push(window_line(provider, window, now, theme));
        }
        if let Some(budget) = status.key_budget.as_ref() {
            let stale = status.last_probe_error.is_some();
            entries.push(Line::from(budget.summary_line(stale)));
        }
        let stale = status.last_probe_error.is_some();
        for metric in &status.metrics {
            entries.push(Line::from(
                metric.summary_line(stale || metric.request_quota_expired_at(now)),
            ));
        }
        if entries.is_empty() {
            if status.has_confirmed_auth() {
                entries.push(Line::from("Authenticated, quota unmeasured"));
            } else {
                entries.push(Line::from("No measured quota, press r"));
            }
        }
    }
    entries
}

pub(super) fn quota_line(
    name: &str,
    remaining: Option<toly_core::RemainingPercent>,
    blocked: bool,
    theme: &Theme,
) -> Line<'static> {
    let mut spans = bar_spans(remaining, blocked, theme);
    spans.push(Span::raw(name.to_owned()));
    Line::from(spans)
}

/// What is left in `bucket` and in the account as a whole, window by window; `None` when
/// nothing was measured.
pub(super) fn windows_left(
    status: &AccountStatus,
    bucket: &ModelBucket,
    now: DateTime<Utc>,
) -> Option<String> {
    let default_bucket = ModelBucket::default_bucket();
    let named: Vec<String> = status
        .windows
        .iter()
        .filter(|window| &window.bucket == bucket || window.bucket == default_bucket)
        .filter(|window| window.resets_at.is_none_or(|reset| reset > now))
        .filter_map(|window| {
            let remaining = window.remaining?;
            let name = match window.period() {
                Some(period) => period.label(),
                None => &window.window_name,
            };
            Some(format!("{name} {remaining} left"))
        })
        .take(MAX_NAMED_WINDOWS)
        .collect();
    (!named.is_empty()).then(|| named.join(", "))
}

/// All active quota windows across all model buckets, showing bars and bucket names when
/// an account tracks multiple model families (e.g. `agy`: `gemini` and `claude`).
pub(super) fn all_buckets_left(status: &AccountStatus, now: DateTime<Utc>) -> Option<String> {
    let default_bucket = ModelBucket::default_bucket();
    let active: Vec<&QuotaWindow> = status
        .windows
        .iter()
        .filter(|window| window.remaining.is_some())
        .filter(|window| window.resets_at.is_none_or(|reset| reset > now))
        .collect();
    if active.is_empty() {
        return None;
    }
    let has_named_bucket = active.iter().any(|window| window.bucket != default_bucket);
    if !has_named_bucket {
        return windows_left(status, &default_bucket, now);
    }
    let parts: Vec<String> = active
        .into_iter()
        .filter_map(|window| {
            let remaining = window.remaining?;
            let bar = quota_bar(remaining.value(), DETAIL_BAR_WIDTH);
            let period = match window.period() {
                Some(period) => period.label(),
                None => &window.window_name,
            };
            if window.bucket == default_bucket {
                Some(format!("{period} {bar} {remaining} left"))
            } else {
                Some(format!("{} {period} {bar} {remaining} left", window.bucket))
            }
        })
        .collect();
    (!parts.is_empty()).then(|| parts.join(" | "))
}

pub(super) fn summarize_buckets(status: Option<&AccountStatus>, now: DateTime<Utc>) -> Vec<String> {
    let Some(st) = status else {
        return vec!["unknown".to_owned()];
    };
    let mut buckets = BTreeSet::new();
    for win in st
        .windows
        .iter()
        .filter(|window| window.remaining.is_some() || window.is_unlimited())
    {
        buckets.insert(win.bucket.clone());
    }
    for cd in &st.cooldowns {
        if cd.is_active(now) {
            buckets.insert(cd.bucket.clone());
        }
    }
    let mut lines: Vec<String> = buckets
        .iter()
        .map(|bucket| {
            let label = st.quota_label(bucket, now);
            let pct =
                if st.last_probe_error.is_some() && !label.starts_with('~') && label != RESET_LABEL
                {
                    format!("{label} stale")
                } else {
                    label
                };
            if let Some(cd) = st.active_cooldown(bucket, now) {
                let rem = cd
                    .remaining(now)
                    .map_or_else(|| "0m".to_owned(), format_countdown);
                format!("{bucket}:{pct}({rem})")
            } else {
                format!("{bucket}:{pct}")
            }
        })
        .collect();
    let stale = st.last_probe_error.is_some();
    if let Some(budget) = st.key_budget.as_ref() {
        lines.push(budget.compact_label(stale));
    }
    for metric in &st.metrics {
        lines.push(metric.compact_label(stale || metric.request_quota_expired_at(now)));
    }
    if lines.is_empty() {
        return vec!["unknown".to_owned()];
    }
    lines
}

pub(super) fn account_state(
    account: &AccountConfig,
    status: Option<&AccountStatus>,
    bucket: &ModelBucket,
    now: DateTime<Utc>,
) -> AccountState {
    match toly_core::AccountStatus::classify(account, status, bucket, now) {
        toly_core::AccountHealth::Disabled => AccountState::Disabled,
        toly_core::AccountHealth::AuthRequired => AccountState::AuthRequired,
        toly_core::AccountHealth::ProbeError => AccountState::ProbeError,
        toly_core::AccountHealth::Cooling(rem) => AccountState::Cooling(rem),
        toly_core::AccountHealth::Exhausted => AccountState::Exhausted,
        toly_core::AccountHealth::Partial => AccountState::Partial,
        toly_core::AccountHealth::Unknown => AccountState::Unknown,
        toly_core::AccountHealth::Ready => AccountState::Ready,
    }
}

/// The colour of a state, which only reinforces the word that names it.
pub(super) fn state_style(state: AccountState, theme: &Theme) -> Style {
    match state {
        AccountState::Disabled | AccountState::Unknown => theme.muted(),
        AccountState::AuthRequired | AccountState::Partial => theme.warn(),
        AccountState::ProbeError | AccountState::Cooling(_) | AccountState::Exhausted => {
            theme.danger()
        }
        AccountState::Ready => theme.leaf(),
    }
}

/// A window's length and the bucket it limits, when that is not the whole account.
fn window_name(provider: Option<toly_core::ProviderKind>, window: &QuotaWindow) -> String {
    let bucket =
        if provider == Some(toly_core::ProviderKind::Agy) && window.bucket.as_str() == "claude" {
            "claude+gpt"
        } else {
            window.bucket.as_str()
        };
    let length = window.period().map_or_else(
        || window.window_name.clone(),
        |period| period.label().to_owned(),
    );
    if window.bucket == ModelBucket::default_bucket() {
        length
    } else {
        format!("{length} {bucket}")
    }
}

fn window_line(
    provider: Option<toly_core::ProviderKind>,
    window: &QuotaWindow,
    now: DateTime<Utc>,
    theme: &Theme,
) -> Line<'static> {
    let name = window_name(provider, window);
    if window.is_unlimited() {
        return Line::from(format!("{name:<NAME_WIDTH$} unlimited"));
    }
    let expired = window.has_reset_at(now);
    let remaining = window.remaining.filter(|_| !expired);
    let reset = match window.resets_at {
        _ if expired => "expired".to_owned(),
        Some(at) => format!("resets in {}", span(at.signed_duration_since(now))),
        None => String::new(),
    };
    let mut spans = Vec::with_capacity(4);
    spans.push(Span::raw(format!("{name:<NAME_WIDTH$} ")));
    spans.extend(bar_spans(remaining, window.is_exhausted_at(now), theme));
    spans.push(Span::raw(reset));
    Line::from(spans)
}

fn quota_bar(pct: u8, width: usize) -> String {
    let (filled, empty) = thin_meter_segments(pct, width);
    format!("{filled}{empty}")
}

/// The bar, colour and words for what is left.
fn bar_spans(
    remaining: Option<toly_core::RemainingPercent>,
    force_danger: bool,
    theme: &Theme,
) -> Vec<Span<'static>> {
    match remaining {
        None => {
            let role = if force_danger {
                ThemeRole::Failure
            } else {
                ThemeRole::Supporting
            };
            vec![Span::styled(
                format!(
                    "{} {:<12}",
                    THIN_METER_TRACK.repeat(QUOTA_BAR_WIDTH),
                    "unknown"
                ),
                theme.role(role),
            )]
        }
        Some(value) => {
            let pct = value.value();
            let role = if force_danger || pct < QUOTA_CRITICAL_PERCENT {
                ThemeRole::Failure
            } else if pct < QUOTA_LOW_PERCENT {
                ThemeRole::Attention
            } else {
                ThemeRole::Healthy
            };
            let mut spans = thin_meter_spans(
                QUOTA_BAR_WIDTH,
                pct,
                role,
                ThemeRole::Supporting,
                false,
                theme,
            );
            spans.push(Span::styled(
                format!(" {:<12}", format!("{value} left")),
                theme.role(role),
            ));
            spans
        }
    }
}

/// Compact 5-cell ASCII track width for quota meters (`[###..]`).
#[cfg_attr(not(test), allow(dead_code))]
pub(super) const QUOTA_TRACK_WIDTH: usize = 5;
/// Filled cell symbol in the compact ASCII quota track.
#[cfg_attr(not(test), allow(dead_code))]
const QUOTA_TRACK_FILLED: &str = "#";
/// Empty cell symbol in the compact ASCII quota track.
#[cfg_attr(not(test), allow(dead_code))]
const QUOTA_TRACK_EMPTY: &str = ".";

/// Formats a 5-cell ASCII quota track (`[###..]`), flooring filled cells.
#[allow(dead_code)]
pub(super) fn quota_track(pct: u8) -> String {
    let clamped = usize::from(pct.min(toly_core::MAX_REMAINING_PERCENT));
    let filled = clamped * QUOTA_TRACK_WIDTH / usize::from(toly_core::MAX_REMAINING_PERCENT);
    format!(
        "[{}{}]",
        QUOTA_TRACK_FILLED.repeat(filled),
        QUOTA_TRACK_EMPTY.repeat(QUOTA_TRACK_WIDTH - filled)
    )
}

/// Trustworthiness of a measured quota reading.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[allow(dead_code)]
pub(super) enum QuotaFreshness {
    Fresh,
    Stale,
    ProbeFailed,
}

/// Standardized presentation of one quota bucket or window reading.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[allow(dead_code)]
pub(super) enum QuotaReading {
    Measured {
        remaining: RemainingPercent,
        freshness: QuotaFreshness,
        checked_age: Option<TimeDelta>,
    },
    ResetExpected,
    Unlimited,
    Unknown {
        probe_failed: bool,
    },
}

impl QuotaReading {
    /// Derives a [`QuotaReading`] for `bucket` from `status` at `now`.
    #[allow(dead_code)]
    pub(super) fn from_status(
        status: Option<&AccountStatus>,
        bucket: &ModelBucket,
        now: DateTime<Utc>,
    ) -> Self {
        let Some(status) = status else {
            return Self::Unknown {
                probe_failed: false,
            };
        };
        let probe_failed = status.last_probe_error.is_some();
        if let Some(remaining) = status.lowest_remaining_percent(bucket, now) {
            let checked_age = status
                .last_probed_at
                .map(|at| now.signed_duration_since(at).max(TimeDelta::zero()));
            let freshness = if probe_failed {
                QuotaFreshness::ProbeFailed
            } else if status.bucket_state(bucket, now) == Some(WindowState::Fresh) {
                QuotaFreshness::Fresh
            } else {
                QuotaFreshness::Stale
            };
            return Self::Measured {
                remaining,
                freshness,
                checked_age,
            };
        }
        if status.has_unlimited_quota(bucket) {
            return Self::Unlimited;
        }
        if status.bucket_state(bucket, now) == Some(WindowState::Reset) {
            return Self::ResetExpected;
        }
        Self::Unknown { probe_failed }
    }

    /// Derives a [`QuotaReading`] for one `window`.
    #[allow(dead_code)]
    pub(super) fn from_window(
        window: &QuotaWindow,
        probed_at: Option<DateTime<Utc>>,
        probe_failed: bool,
        now: DateTime<Utc>,
    ) -> Self {
        if window.is_unlimited() {
            return Self::Unlimited;
        }
        if window.has_reset_at(now) {
            return Self::ResetExpected;
        }
        let Some(remaining) = window.remaining else {
            return Self::Unknown { probe_failed };
        };
        let checked_age = probed_at.map(|at| now.signed_duration_since(at).max(TimeDelta::zero()));
        let freshness = if probe_failed {
            QuotaFreshness::ProbeFailed
        } else if window.state(probed_at, now) == WindowState::Fresh {
            QuotaFreshness::Fresh
        } else {
            QuotaFreshness::Stale
        };
        Self::Measured {
            remaining,
            freshness,
            checked_age,
        }
    }

    /// Returns the 5-cell ASCII track only when a measured percentage exists.
    #[allow(dead_code)]
    pub(super) fn meter(&self) -> Option<String> {
        match self {
            Self::Measured { remaining, .. } => Some(quota_track(remaining.value())),
            Self::ResetExpected | Self::Unlimited | Self::Unknown { .. } => None,
        }
    }

    /// Plain-language quota reading suitable for monochrome terminals.
    #[allow(dead_code)]
    pub(super) fn text(&self) -> String {
        match self {
            Self::Measured {
                remaining,
                freshness: QuotaFreshness::Fresh,
                ..
            } => format!("{remaining} left"),
            Self::Measured {
                remaining,
                freshness: QuotaFreshness::Stale,
                checked_age,
            } => checked_age.map_or_else(
                || format!("~{remaining} left"),
                |age| format!("~{remaining} left, checked {} ago", span(age)),
            ),
            Self::Measured {
                remaining,
                freshness: QuotaFreshness::ProbeFailed,
                ..
            } => format!("{remaining} left (stale), probe failed"),
            Self::ResetExpected => "reset expected (unverified)".to_owned(),
            Self::Unlimited => "unlimited".to_owned(),
            Self::Unknown {
                probe_failed: false,
            } => "unknown".to_owned(),
            Self::Unknown { probe_failed: true } => "unknown, probe failed".to_owned(),
        }
    }

    /// Formats the 5-cell track plus text when measured, or pure text fallback when unmeasured.
    #[allow(dead_code)]
    pub(super) fn format_with_track(&self) -> String {
        self.meter()
            .map_or_else(|| self.text(), |track| format!("{track} {}", self.text()))
    }

    /// Semantic theme role for this reading.
    #[allow(dead_code)]
    pub(super) const fn role(&self, blocked: bool) -> ThemeRole {
        if blocked {
            return ThemeRole::Failure;
        }
        match self {
            Self::Measured {
                remaining,
                freshness,
                ..
            } => {
                if remaining.value() < QUOTA_CRITICAL_PERCENT {
                    ThemeRole::Failure
                } else if remaining.value() < QUOTA_LOW_PERCENT
                    || !matches!(freshness, QuotaFreshness::Fresh)
                {
                    ThemeRole::Attention
                } else {
                    ThemeRole::Healthy
                }
            }
            Self::ResetExpected => ThemeRole::Attention,
            Self::Unlimited => ThemeRole::Healthy,
            Self::Unknown { probe_failed: true } => ThemeRole::Failure,
            Self::Unknown {
                probe_failed: false,
            } => ThemeRole::Supporting,
        }
    }

    /// Resolved ratatui style for this reading.
    #[allow(dead_code)]
    pub(super) fn style(&self, blocked: bool, theme: &Theme) -> Style {
        theme.role(self.role(blocked))
    }

    /// Renders a labelled quota line using the 5-cell track or unmeasured text fallback.
    #[allow(dead_code)]
    pub(super) fn line(
        &self,
        label: &str,
        blocked: bool,
        label_width: usize,
        theme: &Theme,
    ) -> Line<'static> {
        let style = self.style(blocked, theme);
        let value = Span::styled(self.format_with_track(), style);
        if label.is_empty() {
            Line::from(value)
        } else {
            Line::from(vec![
                Span::styled(format!("{label:<label_width$} "), theme.ink()),
                value,
            ])
        }
    }
}

/// Canonical plain-language state label for [`AccountHealth`].
#[allow(dead_code)]
pub(super) fn health_label(health: AccountHealth) -> String {
    match health {
        AccountHealth::Ready => "Ready".to_owned(),
        AccountHealth::Partial => "Partial".to_owned(),
        AccountHealth::Unknown => "Unknown".to_owned(),
        AccountHealth::Cooling(Some(remaining)) => format!("Cooldown ({})", span(remaining)),
        AccountHealth::Cooling(None) => "Cooldown".to_owned(),
        AccountHealth::Exhausted => "Exhausted".to_owned(),
        AccountHealth::AuthRequired => "Login required".to_owned(),
        AccountHealth::ProbeError => "Error".to_owned(),
        AccountHealth::Disabled => "Disabled".to_owned(),
    }
}

/// Semantic [`ThemeRole`] for [`AccountHealth`].
#[allow(dead_code)]
pub(super) const fn health_role(health: AccountHealth) -> ThemeRole {
    match health {
        AccountHealth::Ready => ThemeRole::Healthy,
        AccountHealth::Partial | AccountHealth::AuthRequired | AccountHealth::Cooling(_) => {
            ThemeRole::Attention
        }
        AccountHealth::ProbeError | AccountHealth::Exhausted => ThemeRole::Failure,
        AccountHealth::Unknown | AccountHealth::Disabled => ThemeRole::Supporting,
    }
}

/// Resolved style for [`AccountHealth`].
#[allow(dead_code)]
pub(super) fn health_style(health: AccountHealth, theme: &Theme) -> Style {
    theme.role(health_role(health))
}

/// Human-readable window label (e.g. `5h`, `week`, `5h gemini`).
#[allow(dead_code)]
pub(super) fn window_label(provider: Option<ProviderKind>, window: &QuotaWindow) -> String {
    window_name(provider, window)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unknown_has_no_meter() {
        let now = Utc::now();
        let default_bucket = ModelBucket::default_bucket();
        let unknown = QuotaReading::from_status(None, &default_bucket, now);
        assert_eq!(unknown.meter(), None);
        assert_eq!(unknown.text(), "unknown");
        assert_eq!(unknown.format_with_track(), "unknown");
        assert!(!unknown.format_with_track().contains('['));
        assert!(!unknown.format_with_track().contains('░'));

        let mut failed_status = AccountStatus::empty("test-acc".parse().expect("id"));
        failed_status.last_probe_error = Some(toly_core::ProbeFailure::other("timeout"));
        let failed = QuotaReading::from_status(Some(&failed_status), &default_bucket, now);
        assert_eq!(failed.meter(), None);
        assert_eq!(failed.text(), "unknown, probe failed");
        assert!(!failed.format_with_track().contains('['));

        let mut reset_status = AccountStatus::empty("test-acc".parse().expect("id"));
        reset_status.windows.push(QuotaWindow {
            window_name: "5h".to_owned(),
            bucket: default_bucket.clone(),
            remaining: RemainingPercent::rounded_up(10.0),
            resets_at: Some(now - TimeDelta::minutes(5)),
            remaining_hundredths: None,
        });
        let reset = QuotaReading::from_status(Some(&reset_status), &default_bucket, now);
        assert_eq!(reset.meter(), None);
        assert_eq!(reset.text(), "reset expected (unverified)");

        let mut measured_status = AccountStatus::empty("test-acc".parse().expect("id"));
        measured_status.last_probed_at = Some(now);
        measured_status.windows.push(QuotaWindow {
            window_name: "5h".to_owned(),
            bucket: default_bucket.clone(),
            remaining: RemainingPercent::rounded_up(62.0),
            resets_at: Some(now + TimeDelta::hours(2)),
            remaining_hundredths: None,
        });
        let measured = QuotaReading::from_status(Some(&measured_status), &default_bucket, now);
        assert_eq!(measured.meter().as_deref(), Some("[###..]"));
        assert_eq!(measured.format_with_track(), "[###..] 62% left");

        measured_status.last_probed_at = Some(now - TimeDelta::minutes(18));
        let stale = QuotaReading::from_status(Some(&measured_status), &default_bucket, now);
        assert_eq!(stale.meter().as_deref(), Some("[###..]"));
        assert_eq!(
            stale.format_with_track(),
            "[###..] ~62% left, checked 18m ago"
        );

        measured_status.last_probe_error = Some(toly_core::ProbeFailure::other("timeout"));
        let failed_cached = QuotaReading::from_status(Some(&measured_status), &default_bucket, now);
        assert_eq!(failed_cached.meter().as_deref(), Some("[###..]"));
        assert_eq!(
            failed_cached.format_with_track(),
            "[###..] 62% left (stale), probe failed"
        );
    }

    #[test]
    fn quota_track_floors_filled_cells_and_health_labels_cover_all_states() {
        assert_eq!(quota_track(0), "[.....]");
        assert_eq!(quota_track(19), "[.....]");
        assert_eq!(quota_track(20), "[#....]");
        assert_eq!(quota_track(62), "[###..]");
        assert_eq!(quota_track(99), "[####.]");
        assert_eq!(quota_track(100), "[#####]");

        assert_eq!(health_label(AccountHealth::Ready), "Ready");
        assert_eq!(health_label(AccountHealth::Partial), "Partial");
        assert_eq!(health_label(AccountHealth::Unknown), "Unknown");
        assert_eq!(
            health_label(AccountHealth::Cooling(Some(TimeDelta::minutes(90)))),
            "Cooldown (1h30m)"
        );
        assert_eq!(health_label(AccountHealth::Exhausted), "Exhausted");
        assert_eq!(health_label(AccountHealth::AuthRequired), "Login required");
        assert_eq!(health_label(AccountHealth::ProbeError), "Error");
        assert_eq!(health_label(AccountHealth::Disabled), "Disabled");
    }

    #[test]
    fn all_buckets_left_shows_all_families_even_when_one_is_zero() {
        let now = Utc::now();
        let future = now + TimeDelta::hours(2);
        let mut status = AccountStatus::empty("lucas-agy".parse().expect("id"));
        status.windows.push(QuotaWindow {
            bucket: "gemini".parse().expect("bucket"),
            window_name: "weekly".to_owned(),
            remaining: RemainingPercent::rounded_up(0.0),
            resets_at: Some(future),
            remaining_hundredths: None,
        });
        status.windows.push(QuotaWindow {
            bucket: "claude".parse().expect("bucket"),
            window_name: "5h".to_owned(),
            remaining: RemainingPercent::rounded_up(30.0),
            resets_at: Some(future),
            remaining_hundredths: None,
        });
        status.windows.push(QuotaWindow {
            bucket: "claude".parse().expect("bucket"),
            window_name: "weekly".to_owned(),
            remaining: RemainingPercent::rounded_up(65.0),
            resets_at: Some(future),
            remaining_hundredths: None,
        });

        let summary = all_buckets_left(&status, now).expect("summary");
        assert_eq!(
            summary,
            "gemini week ───── 0% left | claude 5h ━╸─── 30% left | claude week ━━━── 65% left"
        );
    }
}
