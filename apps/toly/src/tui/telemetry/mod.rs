//! Usage screen (tab 4): period/group/account context, prepared totals with deltas,
//! daily spend values, grouped breakdown list, period/group choice sheet, and detail view.

#[cfg(test)]
mod tests;
mod view;

use crate::ops::sessions::ListedSession;
use chrono::{DateTime, Local, NaiveDate, TimeDelta, TimeZone, Utc};
use crossterm::event::{KeyCode, KeyModifiers};
use std::cell::{Cell, Ref, RefCell};
use std::collections::BTreeMap;
use std::time::Instant;
use toly_core::telemetry::model_profile_key;
use toly_core::{
    AccountId, AccountTelemetrySummary, AutocompactMode, ContextOccupancy, SessionTelemetrySummary,
    TokenUsage,
};
use toly_providers::SessionState;
use toly_store::{
    AutocompactSettings, RecordedSessionTelemetry, TelemetryAggregateReport, TelemetryGroupBy,
    TelemetryGroupStats, TelemetryStore,
};

pub(in crate::tui) use view::{TelemetryFrame, side_panel_lines};

/// Half-open UTC timestamp interval `[start, end)`.
pub(in crate::tui::telemetry) type TimeRange = (DateTime<Utc>, DateTime<Utc>);

/// Days in the weekly period window.
const DAYS_WEEK: i64 = 7;
/// Days in the monthly period window.
const DAYS_MONTH: i64 = 30;
/// Seconds per minute for cache-bucket alignment.
const SECONDS_PER_MINUTE: i64 = 60;
/// Age threshold in seconds after which cached telemetry is marked stale.
pub(in crate::tui::telemetry) const STALE_TELEMETRY_SECS: i64 = 300;
/// Rows moved per `PageUp`/`PageDown` step in lists and detail views.
const PAGE_STEP: usize = 8;

/// What a key on the Usage screen asks the event loop to do.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::tui) enum TelemetryEffect {
    None,
    Back,
    Quit,
    Refresh,
}

/// Time period shown on the Usage screen.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(in crate::tui::telemetry) enum UsagePeriod {
    #[default]
    Today,
    Days7,
    Days30,
    All,
}

impl UsagePeriod {
    pub(in crate::tui::telemetry) const ALL: [Self; 4] =
        [Self::Today, Self::Days7, Self::Days30, Self::All];

    #[must_use]
    pub(in crate::tui::telemetry) const fn context_label(self) -> &'static str {
        match self {
            Self::Today => "Today",
            Self::Days7 => "Last 7 days",
            Self::Days30 => "Last 30 days",
            Self::All => "All time",
        }
    }

    #[must_use]
    pub(in crate::tui::telemetry) fn step(self, forward: bool) -> Self {
        let idx = Self::ALL.iter().position(|p| *p == self).unwrap_or(0);
        let next = if forward {
            (idx + 1) % Self::ALL.len()
        } else {
            (idx + Self::ALL.len() - 1) % Self::ALL.len()
        };
        Self::ALL[next]
    }

    /// Returns `(current_window, previous_equal_window)` in UTC for `now`.
    #[must_use]
    pub(in crate::tui::telemetry) fn bounds(
        self,
        now: DateTime<Utc>,
    ) -> (Option<TimeRange>, Option<TimeRange>) {
        let end = now + TimeDelta::seconds(1);
        match self {
            Self::Today => {
                let local_now = now.with_timezone(&Local);
                let start_local = local_now
                    .date_naive()
                    .and_hms_opt(0, 0, 0)
                    .and_then(|dt| Local.from_local_datetime(&dt).earliest())
                    .map_or_else(|| now - TimeDelta::days(1), |dt| dt.with_timezone(&Utc));
                let prev_start = start_local - TimeDelta::days(1);
                (Some((start_local, end)), Some((prev_start, start_local)))
            }
            Self::Days7 => {
                let start = now - TimeDelta::days(DAYS_WEEK);
                let prev = start - TimeDelta::days(DAYS_WEEK);
                (Some((start, end)), Some((prev, start)))
            }
            Self::Days30 => {
                let start = now - TimeDelta::days(DAYS_MONTH);
                let prev = start - TimeDelta::days(DAYS_MONTH);
                (Some((start, end)), Some((prev, start)))
            }
            Self::All => (None, None),
        }
    }
}

/// Explicit spend classification distinguishing reported cost, API-price estimates, and missing cost.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(in crate::tui::telemetry) enum CostKind {
    Reported(f64),
    Estimate(f64),
    Unavailable,
}

impl CostKind {
    #[must_use]
    pub(in crate::tui::telemetry) fn from_stats(stats: &TelemetryGroupStats) -> Self {
        if stats.reported_cost_usd > 0.0 {
            Self::Reported(stats.reported_cost_usd)
        } else if stats.estimated_cost_usd > 0.0 {
            Self::Estimate(stats.estimated_cost_usd)
        } else {
            Self::Unavailable
        }
    }

    #[must_use]
    pub(in crate::tui::telemetry) const fn usd(self) -> Option<f64> {
        match self {
            Self::Reported(v) | Self::Estimate(v) => Some(v),
            Self::Unavailable => None,
        }
    }
}

/// Active view mode of the Usage screen.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub(in crate::tui::telemetry) enum UsageView {
    #[default]
    Overview,
    Controls {
        cursor: usize,
        original_period: UsagePeriod,
        original_group_by: TelemetryGroupBy,
        original_scope: Option<AccountId>,
    },
    Detail {
        key: String,
        scroll: usize,
    },
}

/// Single selectable option inside the `Period and grouping` sheet.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::tui::telemetry) enum ControlChoice {
    Period(UsagePeriod),
    GroupBy(TelemetryGroupBy),
    Scope(Option<AccountId>),
}

/// Memoization key for overview totals, deltas, daily trend, and grouped rows.
#[derive(Debug, Clone, PartialEq, Eq)]
struct OverviewCacheKey {
    data_revision: u64,
    autocompact_revision: u64,
    period: UsagePeriod,
    group_by: TelemetryGroupBy,
    scoped_account: Option<AccountId>,
    window_bucket: Option<(NaiveDate, i64)>,
}

/// Precomputed overview report and deltas for one set of inputs.
#[derive(Debug, Clone)]
pub(in crate::tui::telemetry) struct PreparedOverview {
    key: OverviewCacheKey,
    pub(in crate::tui::telemetry) report: TelemetryAggregateReport,
    pub(in crate::tui::telemetry) daily_series: TelemetryAggregateReport,
    pub(in crate::tui::telemetry) spend_delta: Option<String>,
    pub(in crate::tui::telemetry) tokens_delta: Option<String>,
    pub(in crate::tui::telemetry) hit_delta: Option<String>,
    pub(in crate::tui::telemetry) sessions_delta: Option<String>,
}

/// Memoization key for a single group's daily series in detail or wide preview.
#[derive(Debug, Clone, PartialEq, Eq)]
struct DetailCacheKey {
    overview: OverviewCacheKey,
    group_key: String,
}

/// Prepared session row belonging to one selected group in the active period and scope.
#[derive(Debug, Clone)]
pub(in crate::tui::telemetry) struct PreparedSessionRow {
    pub(in crate::tui::telemetry) session_id: String,
    pub(in crate::tui::telemetry) model: Option<String>,
    pub(in crate::tui::telemetry) last_activity: Option<DateTime<Utc>>,
    pub(in crate::tui::telemetry) turns: u64,
    pub(in crate::tui::telemetry) usage: TokenUsage,
    pub(in crate::tui::telemetry) latest_context: Option<ContextOccupancy>,
    pub(in crate::tui::telemetry) avg_ttft_ms: Option<u64>,
    pub(in crate::tui::telemetry) live_state: SessionState,
}

/// Precomputed daily trend, metrics, and recent sessions for one selected group row.
#[derive(Debug, Clone)]
pub(in crate::tui::telemetry) struct PreparedDetail {
    key: DetailCacheKey,
    pub(in crate::tui::telemetry) daily_series: TelemetryAggregateReport,
    pub(in crate::tui::telemetry) recent_sessions: Vec<PreparedSessionRow>,
    pub(in crate::tui::telemetry) latest_context: Option<ContextOccupancy>,
    pub(in crate::tui::telemetry) avg_ttft_ms: Option<u64>,
    pub(in crate::tui::telemetry) sessions_scanned: Option<usize>,
}

/// Interactive state of the Usage screen (tab 4).
#[derive(Debug, Clone)]
pub(in crate::tui) struct TelemetryState {
    pub(in crate::tui::telemetry) summaries: Vec<AccountTelemetrySummary>,
    pub(in crate::tui::telemetry) store: TelemetryStore,
    pub(in crate::tui::telemetry) autocompact: AutocompactSettings,
    pub(in crate::tui::telemetry) session_states: BTreeMap<AccountId, Vec<(String, SessionState)>>,
    pub(in crate::tui::telemetry) period: UsagePeriod,
    pub(in crate::tui::telemetry) group_by: TelemetryGroupBy,
    pub(in crate::tui::telemetry) scoped_account: Option<AccountId>,
    pub(in crate::tui::telemetry) view: UsageView,
    pub(in crate::tui::telemetry) selected_row: usize,
    pub(in crate::tui::telemetry) selected_key: Option<String>,
    pub(in crate::tui::telemetry) updated_at: Option<Instant>,
    pub(in crate::tui::telemetry) updated_utc: Option<DateTime<Utc>>,
    pub(in crate::tui::telemetry) refreshing: bool,
    pub(in crate::tui::telemetry) refresh_error: Option<String>,
    pub(in crate::tui::telemetry) partial_scan: bool,
    pub(in crate::tui::telemetry) help: bool,
    data_revision: u64,
    autocompact_revision: u64,
    last_now: Cell<Option<DateTime<Utc>>>,
    overview_cache: RefCell<Option<PreparedOverview>>,
    detail_cache: RefCell<Option<PreparedDetail>>,
    aggregation_count: Cell<usize>,
}

impl Default for TelemetryState {
    fn default() -> Self {
        Self {
            summaries: Vec::new(),
            store: TelemetryStore::default(),
            autocompact: AutocompactSettings::default(),
            session_states: BTreeMap::new(),
            period: UsagePeriod::Today,
            group_by: TelemetryGroupBy::Account,
            scoped_account: None,
            view: UsageView::Overview,
            selected_row: 0,
            selected_key: None,
            updated_at: None,
            updated_utc: None,
            refreshing: false,
            refresh_error: None,
            partial_scan: false,
            help: false,
            data_revision: 0,
            autocompact_revision: 0,
            last_now: Cell::new(None),
            overview_cache: RefCell::new(None),
            detail_cache: RefCell::new(None),
            aggregation_count: Cell::new(0),
        }
    }
}

impl TelemetryState {
    pub(in crate::tui) const fn captures_digits(&self) -> bool {
        self.help || matches!(self.view, UsageView::Controls { .. })
    }

    pub(in crate::tui) const fn in_controls(&self) -> bool {
        matches!(self.view, UsageView::Controls { .. })
    }

    /// Whether the Usage overview is active, where Right enters the selected detail column.
    pub(in crate::tui) const fn in_overview(&self) -> bool {
        matches!(self.view, UsageView::Overview)
    }

    /// Whether the selected Usage row is open in its detail section.
    #[cfg(test)]
    pub(in crate::tui) const fn in_detail(&self) -> bool {
        matches!(self.view, UsageView::Detail { .. })
    }

    pub(in crate::tui) fn set_refreshing(&mut self, refreshing: bool) {
        self.refreshing = refreshing;
    }

    #[cfg(test)]
    pub(in crate::tui) const fn is_refreshing(&self) -> bool {
        self.refreshing
    }

    pub(in crate::tui) fn mark_updated(&mut self, at: Instant) {
        let now = Utc::now();
        self.updated_at = Some(at);
        self.updated_utc = Some(now);
        self.last_now.set(Some(now));
        self.refreshing = false;
        self.refresh_error = None;
    }

    #[cfg(test)]
    pub(in crate::tui::telemetry) fn set_updated_utc(&mut self, at: DateTime<Utc>) {
        self.updated_at = None;
        self.updated_utc = Some(at);
    }

    fn active_now(&self) -> DateTime<Utc> {
        self.last_now.get().unwrap_or_else(Utc::now)
    }

    #[allow(dead_code)]
    pub(in crate::tui) fn mark_refresh_failed(&mut self, error: impl Into<String>) {
        self.refreshing = false;
        self.refresh_error = Some(error.into());
    }

    #[allow(dead_code)]
    pub(in crate::tui) fn set_partial(&mut self, partial: bool) {
        self.partial_scan = partial;
    }

    /// Whether the currently held telemetry scan hit the per-account session cap or was marked partial.
    #[must_use]
    pub(in crate::tui::telemetry) fn is_partial(&self) -> bool {
        self.partial_scan
            || self
                .summaries
                .iter()
                .any(|s| s.sessions_scanned >= toly_usage::DEFAULT_MAX_TELEMETRY_SESSIONS)
    }

    /// Seconds since the last successful telemetry refresh, if known.
    #[must_use]
    pub(in crate::tui::telemetry) fn freshness_age_secs(&self, now: DateTime<Utc>) -> Option<i64> {
        if let Some(utc) = self.updated_utc {
            return Some(now.signed_duration_since(utc).num_seconds().max(0));
        }
        self.updated_at
            .and_then(|inst| i64::try_from(inst.elapsed().as_secs()).ok())
    }

    /// Whether cached telemetry is older than [`STALE_TELEMETRY_SECS`] and not currently refreshing.
    #[must_use]
    pub(in crate::tui::telemetry) fn is_stale(&self, now: DateTime<Utc>) -> bool {
        !self.refreshing
            && self
                .freshness_age_secs(now)
                .is_some_and(|secs| secs >= STALE_TELEMETRY_SECS)
    }

    /// Whether any local telemetry records or summaries exist.
    #[must_use]
    pub(in crate::tui::telemetry) fn has_any_samples(&self) -> bool {
        !self.store.sessions.is_empty()
            || !self.store.compaction_events.is_empty()
            || self.summaries.iter().any(|s| s.turns > 0)
    }

    #[cfg(test)]
    pub(in crate::tui::telemetry) fn aggregation_count(&self) -> usize {
        self.aggregation_count.get()
    }

    /// Updates live session activity states from the background session scanner.
    pub(in crate::tui) fn set_session_states(&mut self, sessions: &[ListedSession]) {
        self.session_states.clear();
        for item in sessions {
            let state = item.state();
            if state == SessionState::Saved {
                continue;
            }
            self.session_states
                .entry(item.account_id.clone())
                .or_default()
                .push((item.session.id.as_str().to_owned(), state));
        }
        self.data_revision = self.data_revision.saturating_add(1);
    }

    /// Resolves live activity state for a telemetry session (`exact` or Codex rollout suffix match).
    #[must_use]
    pub(in crate::tui::telemetry) fn session_state_for(
        &self,
        account_id: &AccountId,
        session_id: &str,
    ) -> SessionState {
        let Some(entries) = self.session_states.get(account_id) else {
            return SessionState::Saved;
        };
        entries
            .iter()
            .find(|(id, _)| session_id == id || session_id.ends_with(id.as_str()))
            .map_or(SessionState::Saved, |(_, state)| *state)
    }

    /// Updates the autocompact settings used for cost estimation and advisory display.
    pub(in crate::tui) fn set_autocompact(&mut self, settings: AutocompactSettings) {
        if self.autocompact != settings {
            self.autocompact = settings;
            self.autocompact_revision = self.autocompact_revision.saturating_add(1);
            self.prepare_for(self.active_now());
        }
    }

    /// Loads persisted telemetry history and merges any live summaries already in memory.
    pub(in crate::tui) fn set_store(&mut self, mut store: TelemetryStore) {
        let now = self.active_now();
        if !self.summaries.is_empty() {
            store.record_accounts(&self.summaries, now);
        }
        self.store = store;
        self.data_revision = self.data_revision.saturating_add(1);
        self.prepare_for(now);
        self.reconcile_selection(now);
    }

    /// Replaces the displayed summaries, preserving active detail and stable row selection.
    pub(in crate::tui) fn set_summaries(
        &mut self,
        summaries: Vec<AccountTelemetrySummary>,
        focus: Option<&AccountId>,
    ) {
        let now = self.active_now();
        let was_on_controls_row = self.selected_key.is_none() && self.selected_row > 0;
        let prev_key = focus
            .map(|id| id.as_str().to_owned())
            .or_else(|| self.selected_key.clone());

        if let Some(account_id) = focus {
            self.scoped_account = Some(account_id.clone());
            self.group_by = TelemetryGroupBy::Account;
            self.period = UsagePeriod::All;
            if let UsageView::Detail { key, .. } = &self.view
                && key != account_id.as_str()
            {
                self.view = UsageView::Overview;
            }
        }

        self.summaries = summaries;
        if !self.summaries.is_empty() {
            self.store.record_accounts(&self.summaries, now);
        }
        self.data_revision = self.data_revision.saturating_add(1);
        self.prepare_for(now);

        if was_on_controls_row && focus.is_none() {
            let group_len = self.prepared_overview(now).report.groups.len();
            self.selected_row = group_len;
            self.selected_key = None;
        } else if let Some(key) = prev_key {
            self.selected_key = Some(key);
            self.reconcile_selection(now);
        } else {
            self.reconcile_selection(now);
        }
    }

    /// Precomputes and memoizes the overview (and active detail) report for `now`.
    pub(in crate::tui::telemetry) fn prepare_for(&self, now: DateTime<Utc>) {
        self.last_now.set(Some(now));
        let _overview = self.prepared_overview(now);
        if let UsageView::Detail { key, .. } = &self.view {
            let _detail = self.prepared_detail(key, now);
        }
    }

    fn overview_key(&self, now: DateTime<Utc>) -> OverviewCacheKey {
        let window_bucket = match self.period {
            UsagePeriod::All => None,
            UsagePeriod::Today | UsagePeriod::Days7 | UsagePeriod::Days30 => {
                let local_date = now.with_timezone(&Local).date_naive();
                let minute = now.timestamp().div_euclid(SECONDS_PER_MINUTE);
                Some((local_date, minute))
            }
        };
        OverviewCacheKey {
            data_revision: self.data_revision,
            autocompact_revision: self.autocompact_revision,
            period: self.period,
            group_by: self.group_by,
            scoped_account: self.scoped_account.clone(),
            window_bucket,
        }
    }

    /// Returns memoized overview report, deltas, and daily series for `now`.
    pub(in crate::tui::telemetry) fn prepared_overview(
        &self,
        now: DateTime<Utc>,
    ) -> Ref<'_, PreparedOverview> {
        self.last_now.set(Some(now));
        let key = self.overview_key(now);
        let cache_hit = self
            .overview_cache
            .borrow()
            .as_ref()
            .is_some_and(|cached| cached.key == key);
        if !cache_hit {
            let computed = self.compute_overview(key, now);
            *self.overview_cache.borrow_mut() = Some(computed);
        }
        Ref::map(self.overview_cache.borrow(), |opt| {
            opt.as_ref().expect("overview cache populated")
        })
    }

    /// Returns memoized daily series for one group row `group_key` at `now`.
    pub(in crate::tui::telemetry) fn prepared_detail(
        &self,
        group_key: &str,
        now: DateTime<Utc>,
    ) -> Ref<'_, PreparedDetail> {
        let overview = self.overview_key(now);
        let key = DetailCacheKey {
            overview,
            group_key: group_key.to_owned(),
        };
        let cache_hit = self
            .detail_cache
            .borrow()
            .as_ref()
            .is_some_and(|cached| cached.key == key);
        if !cache_hit {
            let computed = self.compute_detail(key.clone(), group_key, now);
            *self.detail_cache.borrow_mut() = Some(computed);
        }
        Ref::map(self.detail_cache.borrow(), |opt| {
            opt.as_ref().expect("detail cache populated")
        })
    }

    fn scope_store(&self) -> Option<TelemetryStore> {
        let account_id = self.scoped_account.as_ref()?;
        let mut filtered = TelemetryStore::default();
        for (k, ses) in &self.store.sessions {
            if &ses.account_id == account_id {
                filtered.sessions.insert(k.clone(), ses.clone());
            }
        }
        for ev in &self.store.compaction_events {
            if &ev.account_id == account_id {
                filtered.compaction_events.push(ev.clone());
            }
        }
        Some(filtered)
    }

    fn compute_overview(&self, key: OverviewCacheKey, now: DateTime<Utc>) -> PreparedOverview {
        self.aggregation_count
            .set(self.aggregation_count.get().saturating_add(1));
        let (range, prev_range) = self.period.bounds(now);
        let scoped = self.scope_store();
        let store_ref = scoped.as_ref().unwrap_or(&self.store);

        let report =
            store_ref.summarize_window_local(self.group_by, None, range, &self.autocompact);
        let prev_report = prev_range
            .map(|prev| {
                store_ref.summarize_window_local(self.group_by, None, Some(prev), &self.autocompact)
            })
            .filter(|report| !report.groups.is_empty());
        let daily_series =
            store_ref.summarize_window_local(TelemetryGroupBy::Day, None, range, &self.autocompact);

        let cur = &report.totals;
        let prev = prev_report.as_ref().map(|p| &p.totals);
        let spend_delta = prev.and_then(|p| {
            let cur_cost = CostKind::from_stats(cur).usd()?;
            let prev_cost = CostKind::from_stats(p).usd()?;
            format_pct_delta(cur_cost, prev_cost)
        });
        let tokens_delta =
            prev.and_then(|p| format_u64_delta(cur.usage.total_tokens(), p.usage.total_tokens()));
        let hit_delta =
            prev.and_then(|p| format_pp_delta(cur.cache_hit_percent(), p.cache_hit_percent()));
        let sessions_delta = prev.and_then(|p| format_signed_count_delta(cur.sessions, p.sessions));

        PreparedOverview {
            key,
            report,
            daily_series,
            spend_delta,
            tokens_delta,
            hit_delta,
            sessions_delta,
        }
    }

    fn compute_detail(
        &self,
        key: DetailCacheKey,
        group_key: &str,
        now: DateTime<Utc>,
    ) -> PreparedDetail {
        self.aggregation_count
            .set(self.aggregation_count.get().saturating_add(1));
        let (range, _) = self.period.bounds(now);
        let scoped = self.scope_store();
        let store_ref = scoped.as_ref().unwrap_or(&self.store);
        let daily_series = store_ref.summarize_window_local(
            TelemetryGroupBy::Day,
            Some((self.group_by, group_key)),
            range,
            &self.autocompact,
        );

        let recent_sessions = self.collect_detail_sessions(store_ref, group_key, range);
        let account_summary = (self.group_by == TelemetryGroupBy::Account)
            .then(|| self.summary_for_account(group_key))
            .flatten()
            .filter(|acc| match range {
                Some((start, end)) => acc.last_activity.is_some_and(|ts| ts >= start && ts < end),
                None => true,
            });

        let latest_context = recent_sessions
            .iter()
            .find_map(|s| s.latest_context)
            .or_else(|| account_summary.and_then(|s| s.latest_context));

        let (ttft_sum, ttft_weight) = recent_sessions
            .iter()
            .filter_map(|s| s.avg_ttft_ms.map(|ms| (ms, s.turns.max(1))))
            .fold((0u128, 0u128), |(acc, w), (ms, turns)| {
                (
                    acc + u128::from(ms) * u128::from(turns),
                    w + u128::from(turns),
                )
            });
        let avg_ttft_ms = ttft_sum
            .checked_div(ttft_weight)
            .and_then(|avg| u64::try_from(avg).ok())
            .or_else(|| account_summary.and_then(|s| s.avg_ttft_ms));

        let sessions_scanned = (self.group_by == TelemetryGroupBy::Account)
            .then(|| {
                self.summary_for_account(group_key)
                    .map(|s| s.sessions_scanned)
            })
            .flatten();

        PreparedDetail {
            key,
            daily_series,
            recent_sessions,
            latest_context,
            avg_ttft_ms,
            sessions_scanned,
        }
    }

    fn collect_detail_sessions(
        &self,
        store_ref: &TelemetryStore,
        group_key: &str,
        range: Option<TimeRange>,
    ) -> Vec<PreparedSessionRow> {
        let mut session_modes: BTreeMap<(String, String), AutocompactMode> = BTreeMap::new();
        for ev in &store_ref.compaction_events {
            session_modes.insert(
                (ev.account_id.as_str().to_owned(), ev.session_id.clone()),
                ev.mode,
            );
        }

        let live_sessions: BTreeMap<(&str, &str), &SessionTelemetrySummary> = self
            .summaries
            .iter()
            .flat_map(|acc| {
                let id = acc.account_id.as_str();
                acc.recent_sessions
                    .iter()
                    .map(move |ses| ((id, ses.session_id.as_str()), ses))
            })
            .collect();

        let mut recent_sessions: Vec<PreparedSessionRow> = Vec::new();
        for ses in store_ref.sessions.values() {
            if let Some((start, end)) = range {
                let Some(ts) = ses.last_activity.or(ses.started_at) else {
                    continue;
                };
                if ts < start || ts >= end {
                    continue;
                }
            }
            if session_group_key_local(ses, self.group_by, &session_modes, &self.autocompact)
                != group_key
            {
                continue;
            }
            let live = live_sessions
                .get(&(ses.account_id.as_str(), ses.session_id.as_str()))
                .copied();
            recent_sessions.push(PreparedSessionRow {
                session_id: ses.session_id.clone(),
                model: ses.model.clone(),
                last_activity: ses.last_activity,
                turns: ses.turns,
                usage: ses.usage,
                latest_context: live.and_then(|s| s.latest_context),
                avg_ttft_ms: ses.avg_ttft_ms.or_else(|| live.and_then(|s| s.avg_ttft_ms)),
                live_state: self.session_state_for(&ses.account_id, &ses.session_id),
            });
        }
        recent_sessions.sort_by(|a, b| {
            b.last_activity
                .cmp(&a.last_activity)
                .then_with(|| b.turns.cmp(&a.turns))
                .then_with(|| a.session_id.cmp(&b.session_id))
        });
        recent_sessions
    }

    /// Live summary matching `key` when viewing by account.
    #[must_use]
    pub(in crate::tui::telemetry) fn summary_for_account(
        &self,
        key: &str,
    ) -> Option<&AccountTelemetrySummary> {
        self.summaries.iter().find(|s| s.account_id.as_str() == key)
    }

    /// Ordered choices shown in the `Period and grouping` sheet.
    #[must_use]
    pub(in crate::tui::telemetry) fn control_choices(&self) -> Vec<ControlChoice> {
        let mut choices: Vec<ControlChoice> = UsagePeriod::ALL
            .into_iter()
            .map(ControlChoice::Period)
            .collect();
        choices.extend(
            TelemetryGroupBy::ALL
                .into_iter()
                .map(ControlChoice::GroupBy),
        );
        if let UsageView::Controls {
            original_scope: Some(account_id),
            ..
        } = &self.view
        {
            choices.push(ControlChoice::Scope(None));
            choices.push(ControlChoice::Scope(Some(account_id.clone())));
        } else if let Some(account_id) = &self.scoped_account {
            choices.push(ControlChoice::Scope(None));
            choices.push(ControlChoice::Scope(Some(account_id.clone())));
        }
        choices
    }

    fn reconcile_selection(&mut self, now: DateTime<Utc>) {
        let group_len = self.prepared_overview(now).report.groups.len();
        if let Some(target_key) = self.selected_key.as_deref() {
            let found = self
                .prepared_overview(now)
                .report
                .groups
                .iter()
                .position(|g| g.key == target_key);
            if let Some(pos) = found {
                self.selected_row = pos;
                return;
            }
        }
        self.selected_row = self.selected_row.min(group_len);
        let new_key = self
            .prepared_overview(now)
            .report
            .groups
            .get(self.selected_row)
            .map(|g| g.key.clone());
        self.selected_key = new_key;
    }

    fn sync_selected_key(&mut self, now: DateTime<Utc>) {
        let new_key = self
            .prepared_overview(now)
            .report
            .groups
            .get(self.selected_row)
            .map(|g| g.key.clone());
        self.selected_key = new_key;
    }

    fn open_controls(&mut self) {
        let choices = self.control_choices();
        let initial_cursor = choices
            .iter()
            .position(|c| matches!(c, ControlChoice::Period(p) if *p == self.period))
            .unwrap_or(0);
        self.view = UsageView::Controls {
            cursor: initial_cursor,
            original_period: self.period,
            original_group_by: self.group_by,
            original_scope: self.scoped_account.clone(),
        };
    }

    fn step_group_by(&mut self, forward: bool) {
        let all = TelemetryGroupBy::ALL;
        let idx = all
            .iter()
            .position(|dim| *dim == self.group_by)
            .unwrap_or(0);
        let next = if forward {
            (idx + 1) % all.len()
        } else {
            (idx + all.len() - 1) % all.len()
        };
        self.group_by = all[next];
        self.selected_row = 0;
        self.selected_key = None;
        let now = self.active_now();
        self.prepare_for(now);
        self.reconcile_selection(now);
    }

    pub(in crate::tui) fn handle_key(
        &mut self,
        code: KeyCode,
        modifiers: KeyModifiers,
    ) -> TelemetryEffect {
        if code == KeyCode::Char('c') && modifiers.contains(KeyModifiers::CONTROL) {
            return TelemetryEffect::Quit;
        }
        if self.help {
            if matches!(code, KeyCode::Char('?' | 'q') | KeyCode::Esc) {
                self.help = false;
            }
            return TelemetryEffect::None;
        }

        match self.view.clone() {
            UsageView::Overview => self.handle_overview_key(code),
            UsageView::Controls {
                cursor,
                original_period,
                original_group_by,
                original_scope,
            } => self.handle_controls_key(
                code,
                cursor,
                original_period,
                original_group_by,
                original_scope,
            ),
            UsageView::Detail { key, scroll } => self.handle_detail_key(code, key, scroll),
        }
    }

    fn handle_overview_key(&mut self, code: KeyCode) -> TelemetryEffect {
        let now = self.active_now();
        let group_len = self.prepared_overview(now).report.groups.len();
        // Focus stays on groups; `f` opens period and grouping controls.
        let last_row = group_len.saturating_sub(1);
        match code {
            KeyCode::Char('?') => {
                self.help = true;
            }
            KeyCode::Char('q') => return TelemetryEffect::Quit,
            KeyCode::Esc => return TelemetryEffect::Back,
            KeyCode::Char('r') => return TelemetryEffect::Refresh,
            KeyCode::Char('f') => self.open_controls(),
            KeyCode::Char('p') => {
                self.period = self.period.step(true);
                self.selected_row = 0;
                self.selected_key = None;
                self.prepare_for(now);
                self.reconcile_selection(now);
            }
            KeyCode::Char('g') => {
                self.step_group_by(true);
            }
            KeyCode::Down | KeyCode::Char('j') | KeyCode::Tab => {
                self.selected_row = (self.selected_row + 1).min(last_row);
                self.sync_selected_key(now);
            }
            KeyCode::Up | KeyCode::Char('k') | KeyCode::BackTab => {
                self.selected_row = self.selected_row.saturating_sub(1);
                self.sync_selected_key(now);
            }
            KeyCode::PageDown => {
                self.selected_row = (self.selected_row + PAGE_STEP).min(last_row);
                self.sync_selected_key(now);
            }
            KeyCode::PageUp => {
                self.selected_row = self.selected_row.saturating_sub(PAGE_STEP);
                self.sync_selected_key(now);
            }
            KeyCode::Home => {
                self.selected_row = 0;
                self.sync_selected_key(now);
            }
            KeyCode::End => {
                self.selected_row = last_row;
                self.sync_selected_key(now);
            }
            KeyCode::Enter => {
                let maybe_key = self
                    .prepared_overview(now)
                    .report
                    .groups
                    .get(self.selected_row)
                    .map(|row| row.key.clone());
                if let Some(key) = maybe_key {
                    self.selected_key = Some(key.clone());
                    self.view = UsageView::Detail { key, scroll: 0 };
                    self.prepare_for(now);
                }
            }
            _ => {}
        }
        TelemetryEffect::None
    }

    fn handle_controls_key(
        &mut self,
        code: KeyCode,
        cursor: usize,
        original_period: UsagePeriod,
        original_group_by: TelemetryGroupBy,
        original_scope: Option<AccountId>,
    ) -> TelemetryEffect {
        let choices = self.control_choices();
        let last = choices.len().saturating_sub(1);
        match code {
            KeyCode::Char('?') => {
                self.help = true;
            }
            KeyCode::Esc => {
                self.period = original_period;
                self.group_by = original_group_by;
                self.scoped_account = original_scope;
                self.view = UsageView::Overview;
                let now = self.active_now();
                self.prepare_for(now);
                self.reconcile_selection(now);
            }
            KeyCode::Down | KeyCode::Char('j') | KeyCode::Tab => {
                self.view = UsageView::Controls {
                    cursor: (cursor + 1).min(last),
                    original_period,
                    original_group_by,
                    original_scope,
                };
            }
            KeyCode::Up | KeyCode::Char('k') | KeyCode::BackTab => {
                self.view = UsageView::Controls {
                    cursor: cursor.saturating_sub(1),
                    original_period,
                    original_group_by,
                    original_scope,
                };
            }
            KeyCode::PageDown => {
                self.view = UsageView::Controls {
                    cursor: (cursor + PAGE_STEP).min(last),
                    original_period,
                    original_group_by,
                    original_scope,
                };
            }
            KeyCode::PageUp => {
                self.view = UsageView::Controls {
                    cursor: cursor.saturating_sub(PAGE_STEP),
                    original_period,
                    original_group_by,
                    original_scope,
                };
            }
            KeyCode::Home => {
                self.view = UsageView::Controls {
                    cursor: 0,
                    original_period,
                    original_group_by,
                    original_scope,
                };
            }
            KeyCode::End => {
                self.view = UsageView::Controls {
                    cursor: last,
                    original_period,
                    original_group_by,
                    original_scope,
                };
            }
            KeyCode::Enter => {
                if let Some(choice) = choices.get(cursor) {
                    match choice {
                        ControlChoice::Period(p) => self.period = *p,
                        ControlChoice::GroupBy(g) => self.group_by = *g,
                        ControlChoice::Scope(s) => self.scoped_account.clone_from(s),
                    }
                    self.selected_row = 0;
                    self.selected_key = None;
                }
                self.view = UsageView::Overview;
                let now = self.active_now();
                self.prepare_for(now);
                self.reconcile_selection(now);
            }
            _ => {}
        }
        TelemetryEffect::None
    }

    fn handle_detail_key(&mut self, code: KeyCode, key: String, scroll: usize) -> TelemetryEffect {
        match code {
            KeyCode::Char('?') => {
                self.help = true;
            }
            KeyCode::Char('q') => return TelemetryEffect::Quit,
            KeyCode::Char('r') => return TelemetryEffect::Refresh,
            KeyCode::Esc | KeyCode::Left | KeyCode::Char('h') => {
                self.view = UsageView::Overview;
                let now = self.active_now();
                self.reconcile_selection(now);
            }
            KeyCode::Down | KeyCode::Char('j') => {
                self.view = UsageView::Detail {
                    key,
                    scroll: scroll.saturating_add(1),
                };
            }
            KeyCode::Up | KeyCode::Char('k') => {
                self.view = UsageView::Detail {
                    key,
                    scroll: scroll.saturating_sub(1),
                };
            }
            KeyCode::PageDown => {
                self.view = UsageView::Detail {
                    key,
                    scroll: scroll.saturating_add(PAGE_STEP),
                };
            }
            KeyCode::PageUp => {
                self.view = UsageView::Detail {
                    key,
                    scroll: scroll.saturating_sub(PAGE_STEP),
                };
            }
            KeyCode::Home => {
                self.view = UsageView::Detail { key, scroll: 0 };
            }
            _ => {}
        }
        TelemetryEffect::None
    }
}

fn session_group_key_local(
    ses: &RecordedSessionTelemetry,
    dim: TelemetryGroupBy,
    session_modes: &BTreeMap<(String, String), AutocompactMode>,
    autocompact: &AutocompactSettings,
) -> String {
    match dim {
        TelemetryGroupBy::Provider => ses.provider.as_str().to_owned(),
        TelemetryGroupBy::Account => ses.account_id.as_str().to_owned(),
        TelemetryGroupBy::Model => {
            model_profile_key(ses.provider, ses.model.as_deref().unwrap_or("default"))
        }
        TelemetryGroupBy::Day => ses
            .last_activity
            .unwrap_or(ses.updated_at)
            .with_timezone(&Local)
            .format("%Y-%m-%d")
            .to_string(),
        TelemetryGroupBy::Month => ses
            .last_activity
            .unwrap_or(ses.updated_at)
            .with_timezone(&Local)
            .format("%Y-%m")
            .to_string(),
        TelemetryGroupBy::Mode => session_modes
            .get(&(ses.account_id.as_str().to_owned(), ses.session_id.clone()))
            .copied()
            .unwrap_or_else(|| autocompact.mode_for(ses.provider, &ses.account_id))
            .as_str()
            .to_owned(),
    }
}

fn format_pct_delta(current: f64, previous: f64) -> Option<String> {
    if previous <= 0.0 {
        return None;
    }
    let pct = ((current - previous) / previous) * 100.0;
    if pct.abs() < 0.5 {
        Some("0%".to_owned())
    } else if pct > 0.0 {
        Some(format!("+{pct:.0}%"))
    } else {
        Some(format!("{pct:.0}%"))
    }
}

fn format_pp_delta(current: Option<f64>, previous: Option<f64>) -> Option<String> {
    let (Some(c), Some(p)) = (current, previous) else {
        return None;
    };
    let diff = c - p;
    if diff.abs() < 0.5 {
        Some("0 pp".to_owned())
    } else if diff > 0.0 {
        Some(format!("+{diff:.0} pp"))
    } else {
        Some(format!("{diff:.0} pp"))
    }
}

fn format_u64_delta(current: u64, previous: u64) -> Option<String> {
    if previous == 0 {
        return None;
    }
    if current >= previous {
        let delta = u128::from(current - previous) * 100 / u128::from(previous);
        if delta == 0 {
            Some("0%".to_owned())
        } else {
            Some(format!("+{delta}%"))
        }
    } else {
        let delta = u128::from(previous - current) * 100 / u128::from(previous);
        if delta == 0 {
            Some("0%".to_owned())
        } else {
            Some(format!("-{delta}%"))
        }
    }
}

fn format_signed_count_delta(current: u64, previous: u64) -> Option<String> {
    if current == 0 && previous == 0 {
        return None;
    }
    if current >= previous {
        let diff = current - previous;
        Some(format!("+{diff}"))
    } else {
        let diff = previous - current;
        Some(format!("-{diff}"))
    }
}
