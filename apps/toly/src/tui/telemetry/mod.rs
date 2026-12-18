//! Usage screen (tab 4): period bar, summary cards with deltas, daily spend sparkline,
//! grouped breakdown table with quota bars, and inline row details.

#[cfg(test)]
mod tests;
mod view;

use crate::ops::sessions::ListedSession;
use chrono::{DateTime, Local, TimeDelta, TimeZone, Utc};
use crossterm::event::{KeyCode, KeyModifiers};
use std::collections::BTreeMap;
use std::time::Instant;
use toly_core::{AccountId, AccountTelemetrySummary, SessionTelemetrySummary};
use toly_providers::SessionState;
use toly_store::{AutocompactSettings, TelemetryAggregateReport, TelemetryGroupBy, TelemetryStore};

pub(in crate::tui) use view::{TelemetryFrame, side_panel_lines};

/// Half-open UTC timestamp interval `[start, end)`.
pub(in crate::tui::telemetry) type TimeRange = (DateTime<Utc>, DateTime<Utc>);

/// Days in the weekly period window.
const DAYS_WEEK: i64 = 7;
/// Days in the monthly period window.
const DAYS_MONTH: i64 = 30;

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
    pub(in crate::tui::telemetry) const fn label(self) -> &'static str {
        match self {
            Self::Today => "Today",
            Self::Days7 => "7d",
            Self::Days30 => "30d",
            Self::All => "All",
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

/// Which control or pane currently holds focus on the Usage screen.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(in crate::tui::telemetry) enum UsageFocus {
    Period,
    Group,
    #[default]
    Table,
    Detail,
}

/// Active lock-to-edit state for the period bar or group selector.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::tui::telemetry) enum LockedControl {
    Period { original: UsagePeriod },
    Group { original: TelemetryGroupBy },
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
    pub(in crate::tui::telemetry) focus: UsageFocus,
    pub(in crate::tui::telemetry) locked: Option<LockedControl>,
    pub(in crate::tui::telemetry) selected_row: usize,
    pub(in crate::tui::telemetry) selected_session: usize,
    pub(in crate::tui::telemetry) updated_at: Option<Instant>,
    pub(in crate::tui::telemetry) refreshing: bool,
    pub(in crate::tui::telemetry) help: bool,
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
            focus: UsageFocus::Table,
            locked: None,
            selected_row: 0,
            selected_session: 0,
            updated_at: None,
            refreshing: false,
            help: false,
        }
    }
}

impl TelemetryState {
    pub(in crate::tui) const fn captures_digits(&self) -> bool {
        self.help || self.locked.is_some()
    }

    pub(in crate::tui) fn set_refreshing(&mut self, refreshing: bool) {
        self.refreshing = refreshing;
    }

    #[cfg(test)]
    pub(in crate::tui) const fn is_refreshing(&self) -> bool {
        self.refreshing
    }

    pub(in crate::tui) fn mark_updated(&mut self, at: Instant) {
        self.updated_at = Some(at);
        self.refreshing = false;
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
        self.autocompact = settings;
    }

    /// Loads persisted telemetry history and merges any live summaries already in memory.
    pub(in crate::tui) fn set_store(&mut self, mut store: TelemetryStore) {
        if !self.summaries.is_empty() {
            store.record_accounts(&self.summaries, Utc::now());
        }
        self.store = store;
        self.clamp_selection(Utc::now());
    }

    /// Replaces the displayed summaries, preserving the selected group/account when possible.
    pub(in crate::tui) fn set_summaries(
        &mut self,
        summaries: Vec<AccountTelemetrySummary>,
        focus: Option<&AccountId>,
    ) {
        let now = Utc::now();
        let prev_key = focus.map(|id| id.as_str().to_owned()).or_else(|| {
            self.report_for(now)
                .groups
                .get(self.selected_row)
                .map(|g| g.key.clone())
        });
        if focus.is_some() {
            self.group_by = TelemetryGroupBy::Account;
            self.period = UsagePeriod::All;
        }
        self.summaries = summaries;
        if !self.summaries.is_empty() {
            self.store.record_accounts(&self.summaries, now);
        }
        let report = self.report_for(now);
        if let Some(key) = prev_key
            && let Some(pos) = report.groups.iter().position(|g| g.key == key)
        {
            self.selected_row = pos;
        } else {
            self.selected_row = self.selected_row.min(report.groups.len().saturating_sub(1));
        }
        self.selected_session = 0;
    }

    /// Aggregated report for the active period and `group_by`.
    #[must_use]
    pub(in crate::tui::telemetry) fn report_for(
        &self,
        now: DateTime<Utc>,
    ) -> TelemetryAggregateReport {
        let (range, _) = self.period.bounds(now);
        self.store
            .summarize_window_local(self.group_by, None, range, &self.autocompact)
    }

    /// Aggregated report for the equal-length period preceding the active one (for deltas).
    #[must_use]
    pub(in crate::tui::telemetry) fn previous_report_for(
        &self,
        now: DateTime<Utc>,
    ) -> Option<TelemetryAggregateReport> {
        let (_, prev) = self.period.bounds(now);
        let range = prev?;
        Some(
            self.store
                .summarize_window_local(self.group_by, None, Some(range), &self.autocompact),
        )
    }

    /// Daily chronological series for the sparkline across the active period (optionally filtered).
    #[must_use]
    pub(in crate::tui::telemetry) fn daily_series_for(
        &self,
        now: DateTime<Utc>,
        filter: Option<(TelemetryGroupBy, &str)>,
    ) -> TelemetryAggregateReport {
        let (range, _) = self.period.bounds(now);
        self.store
            .summarize_window_local(TelemetryGroupBy::Day, filter, range, &self.autocompact)
    }

    /// Live summary matching `key` when viewing by account.
    #[must_use]
    pub(in crate::tui::telemetry) fn summary_for_account(
        &self,
        key: &str,
    ) -> Option<&AccountTelemetrySummary> {
        self.summaries.iter().find(|s| s.account_id.as_str() == key)
    }

    /// Sessions of the currently selected account row in Detail view.
    #[must_use]
    pub(in crate::tui::telemetry) fn detail_sessions(
        &self,
        key: &str,
    ) -> &[SessionTelemetrySummary] {
        self.summary_for_account(key)
            .map_or(&[], |acc| acc.recent_sessions.as_slice())
    }

    fn clamp_selection(&mut self, now: DateTime<Utc>) {
        let len = self.report_for(now).groups.len();
        self.selected_row = self.selected_row.min(len.saturating_sub(1));
        if len == 0 && self.focus == UsageFocus::Detail {
            self.focus = UsageFocus::Table;
        }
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
        self.selected_session = 0;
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
        if let Some(locked) = self.locked {
            return self.handle_locked_key(code, locked);
        }
        match code {
            KeyCode::Char('?') => {
                self.help = true;
                return TelemetryEffect::None;
            }
            KeyCode::Char('q') => return TelemetryEffect::Quit,
            KeyCode::Char('r') => return TelemetryEffect::Refresh,
            KeyCode::Char('p') => {
                self.period = self.period.step(true);
                self.selected_row = 0;
                self.selected_session = 0;
                if self.focus == UsageFocus::Detail {
                    self.focus = UsageFocus::Table;
                }
                return TelemetryEffect::None;
            }
            KeyCode::Char('g') => {
                self.step_group_by(true);
                if self.focus == UsageFocus::Detail {
                    self.focus = UsageFocus::Table;
                }
                return TelemetryEffect::None;
            }
            _ => {}
        }

        match self.focus {
            UsageFocus::Period => self.handle_period_focus(code),
            UsageFocus::Group => self.handle_group_focus(code),
            UsageFocus::Table => self.handle_table_focus(code),
            UsageFocus::Detail => self.handle_detail_focus(code),
        }
    }

    fn handle_locked_key(&mut self, code: KeyCode, locked: LockedControl) -> TelemetryEffect {
        match code {
            KeyCode::Left | KeyCode::Char('h') => match locked {
                LockedControl::Period { .. } => {
                    self.period = self.period.step(false);
                    self.selected_row = 0;
                }
                LockedControl::Group { .. } => self.step_group_by(false),
            },
            KeyCode::Right | KeyCode::Char('l') => match locked {
                LockedControl::Period { .. } => {
                    self.period = self.period.step(true);
                    self.selected_row = 0;
                }
                LockedControl::Group { .. } => self.step_group_by(true),
            },
            KeyCode::Enter | KeyCode::Char(' ') => {
                self.locked = None;
            }
            KeyCode::Esc => {
                match locked {
                    LockedControl::Period { original } => self.period = original,
                    LockedControl::Group { original } => self.group_by = original,
                }
                self.locked = None;
            }
            _ => {}
        }
        TelemetryEffect::None
    }

    fn handle_period_focus(&mut self, code: KeyCode) -> TelemetryEffect {
        match code {
            KeyCode::Enter | KeyCode::Char(' ') => {
                self.locked = Some(LockedControl::Period {
                    original: self.period,
                });
                TelemetryEffect::None
            }
            KeyCode::Right | KeyCode::Char('l') | KeyCode::Tab => {
                self.focus = UsageFocus::Group;
                TelemetryEffect::None
            }
            KeyCode::Down | KeyCode::Char('j') => {
                self.focus = UsageFocus::Table;
                TelemetryEffect::None
            }
            KeyCode::Esc | KeyCode::Left | KeyCode::Char('h') => TelemetryEffect::Back,
            _ => TelemetryEffect::None,
        }
    }

    fn handle_group_focus(&mut self, code: KeyCode) -> TelemetryEffect {
        match code {
            KeyCode::Enter | KeyCode::Char(' ') => {
                self.locked = Some(LockedControl::Group {
                    original: self.group_by,
                });
                TelemetryEffect::None
            }
            KeyCode::Left | KeyCode::Char('h') | KeyCode::BackTab => {
                self.focus = UsageFocus::Period;
                TelemetryEffect::None
            }
            KeyCode::Down | KeyCode::Char('j') | KeyCode::Tab => {
                self.focus = UsageFocus::Table;
                TelemetryEffect::None
            }
            KeyCode::Esc => TelemetryEffect::Back,
            _ => TelemetryEffect::None,
        }
    }

    fn handle_table_focus(&mut self, code: KeyCode) -> TelemetryEffect {
        let len = self.report_for(Utc::now()).groups.len();
        match code {
            KeyCode::Esc | KeyCode::Left | KeyCode::Char('h') => TelemetryEffect::Back,
            KeyCode::Tab => {
                self.focus = UsageFocus::Period;
                TelemetryEffect::None
            }
            KeyCode::BackTab => {
                self.focus = UsageFocus::Group;
                TelemetryEffect::None
            }
            KeyCode::Down | KeyCode::Char('j') if len > 0 => {
                self.selected_row = (self.selected_row + 1).min(len - 1);
                TelemetryEffect::None
            }
            KeyCode::Up | KeyCode::Char('k') => {
                if self.selected_row == 0 {
                    self.focus = UsageFocus::Period;
                } else {
                    self.selected_row -= 1;
                }
                TelemetryEffect::None
            }
            KeyCode::Home => {
                self.selected_row = 0;
                TelemetryEffect::None
            }
            KeyCode::End => {
                self.selected_row = len.saturating_sub(1);
                TelemetryEffect::None
            }
            KeyCode::Enter | KeyCode::Right | KeyCode::Char('l') if len > 0 => {
                self.selected_session = 0;
                self.focus = UsageFocus::Detail;
                TelemetryEffect::None
            }
            _ => TelemetryEffect::None,
        }
    }

    fn handle_detail_focus(&mut self, code: KeyCode) -> TelemetryEffect {
        let now = Utc::now();
        let report = self.report_for(now);
        let session_len = report
            .groups
            .get(self.selected_row)
            .map_or(0, |row| self.detail_sessions(&row.key).len());
        match code {
            KeyCode::Esc | KeyCode::Left | KeyCode::Char('h') => {
                self.focus = UsageFocus::Table;
                TelemetryEffect::None
            }
            KeyCode::Down | KeyCode::Char('j') if session_len > 0 => {
                self.selected_session = (self.selected_session + 1).min(session_len - 1);
                TelemetryEffect::None
            }
            KeyCode::Up | KeyCode::Char('k') => {
                self.selected_session = self.selected_session.saturating_sub(1);
                TelemetryEffect::None
            }
            KeyCode::Home => {
                self.selected_session = 0;
                TelemetryEffect::None
            }
            KeyCode::End => {
                self.selected_session = session_len.saturating_sub(1);
                TelemetryEffect::None
            }
            _ => TelemetryEffect::None,
        }
    }
}
