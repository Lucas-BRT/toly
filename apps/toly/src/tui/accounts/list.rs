//! Accounts comparison list, filters sheet, and passive wide preview.

use super::modes::{provider_display_name, provider_short_name};
use super::view::{account_counts_summary, fit_with_pad};
use super::{
    AccountState, AccountsData, AccountsEffect, AccountsFrame, AccountsState, FilterMode, SortMode,
};
use crate::tui::quota::{
    QuotaReading, all_buckets_left, health_style, quota_track, span, state_style, summarize_buckets,
};
use crate::tui::telemetry::side_panel_lines;
use crate::tui::theme::ThemeRole;
use crate::tui::view::{
    ShellHints, ShellSpec, ShellSplit, ShellStatus, UNSELECTED_PREFIX, action_line, action_prefix,
    display_width, fit_cells, group_gap, plain_account_error, render_passive_preview, render_shell,
    wrap_cells,
};
use chrono::{DateTime, TimeDelta, Utc};
use crossterm::event::KeyCode;
use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::style::Modifier;
use ratatui::text::{Line, Span};
use ratatui::widgets::Paragraph;
use toly_core::{
    AccountConfig, AccountHealth, AccountId, AccountStatus, FRESH_WINDOW_MINUTES, ModelBucket,
    ProviderKind, QuotaWindow, WindowPeriod, WindowState,
};

/// Minimum primary width to use the wider account ID column.
const WIDE_ID_THRESHOLD: usize = 74;
/// Account ID column width at 80-column single-column view.
const ID_WIDTH_REGULAR: usize = 14;
/// Account ID column width inside the 64-cell wide-split primary pane.
const ID_WIDTH_COMPACT: usize = 12;
/// Provider column width (`OpenCode` = 8).
const PROVIDER_WIDTH: usize = 8;
/// State column width (`Login required` = 14, +1 breathing cell).
const STATE_WIDTH: usize = 15;

/// Non-account action rows listed below the configured accounts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::tui) enum ListAction {
    ClearFilters,
    Filters,
    Add,
    Import,
}

impl ListAction {
    const fn label(self) -> &'static str {
        match self {
            Self::ClearFilters => "Clear filters",
            Self::Filters => "Filters and sort",
            Self::Add => "Add account",
            Self::Import => "Import installed CLIs",
        }
    }

    const fn verb(self) -> &'static str {
        match self {
            Self::ClearFilters => "Clear",
            Self::Filters => "Filters",
            Self::Add => "Add",
            Self::Import => "Import",
        }
    }
}

/// One selectable entry inside the Filters and sort sheet.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum FilterOption {
    Sort(SortMode),
    State(FilterMode),
    Provider(Option<ProviderKind>),
    ClearFilters,
}

/// Draft state for the Filters and sort sheet so `Esc` restores prior settings.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::tui) struct FiltersDraft {
    prev_sort: SortMode,
    prev_filter: FilterMode,
    prev_provider: Option<ProviderKind>,
    cursor: usize,
}

impl FiltersDraft {
    fn open(state: &AccountsState) -> Self {
        Self {
            prev_sort: state.sort,
            prev_filter: state.filter,
            prev_provider: state.provider_filter,
            cursor: 0,
        }
    }

    fn options(state: &AccountsState, data: AccountsData<'_>) -> Vec<FilterOption> {
        let mut opts: Vec<FilterOption> = SortMode::ALL
            .into_iter()
            .map(FilterOption::Sort)
            .chain(FilterMode::ALL.into_iter().map(FilterOption::State))
            .collect();
        opts.push(FilterOption::Provider(None));
        let mut providers: Vec<ProviderKind> = data.accounts.iter().map(|a| a.provider).collect();
        if let Some(active) = state.provider_filter {
            providers.push(active);
        }
        providers.sort_unstable_by_key(|kind| kind.as_str());
        providers.dedup();
        opts.extend(
            providers
                .into_iter()
                .map(|p| FilterOption::Provider(Some(p))),
        );
        if state.has_active_filters() {
            opts.push(FilterOption::ClearFilters);
        }
        opts
    }

    pub(super) fn selected_verb(
        &self,
        state: &AccountsState,
        data: AccountsData<'_>,
    ) -> &'static str {
        let opts = Self::options(state, data);
        match opts.get(self.cursor.min(opts.len().saturating_sub(1))) {
            Some(FilterOption::ClearFilters) => "Clear",
            _ => "Apply",
        }
    }
}

enum ListRow<'a> {
    Account(&'a AccountConfig),
    Action(ListAction),
}

struct RenderedItem {
    lines: Vec<Line<'static>>,
    selectable: bool,
    row_index: Option<usize>,
}

/// Picks the limiting window of `period`, preferring the default bucket.
fn limiting(status: &AccountStatus, period: WindowPeriod) -> Option<&QuotaWindow> {
    let default_bucket = ModelBucket::default_bucket();
    status
        .windows
        .iter()
        .filter(|window| window.period() == Some(period) && window.remaining.is_some())
        .min_by_key(|window| (window.bucket != default_bucket, window.remaining))
}

/// Primary comparison summary shown at the right side of an account's first line.
fn primary_quota_summary(
    account: &AccountConfig,
    status: Option<&AccountStatus>,
    state: AccountState,
    now: DateTime<Utc>,
) -> (String, ThemeRole) {
    match state {
        AccountState::Cooling(Some(rem)) => {
            return (format!("Resets in {}", span(rem)), ThemeRole::Attention);
        }
        AccountState::Cooling(None) => {
            return ("Cooldown active".to_owned(), ThemeRole::Attention);
        }
        AccountState::AuthRequired => {
            return ("Press l to log in".to_owned(), ThemeRole::Attention);
        }
        AccountState::Disabled => {
            if let Some(summary) = measured_window_summary(status, now, true) {
                return (summary, ThemeRole::Supporting);
            }
            return ("Quota unknown".to_owned(), ThemeRole::Supporting);
        }
        AccountState::Unknown => {
            return ("Quota unknown".to_owned(), ThemeRole::Supporting);
        }
        _ => {}
    }

    if let Some(summary) = measured_window_summary(status, now, false) {
        let role = if matches!(state, AccountState::Exhausted | AccountState::ProbeError) {
            ThemeRole::Failure
        } else if matches!(state, AccountState::Partial) || summary.contains('~') {
            ThemeRole::Attention
        } else {
            ThemeRole::Healthy
        };
        return (summary, role);
    }

    let Some(st) = status else {
        return ("Quota unknown".to_owned(), ThemeRole::Supporting);
    };
    if st.windows.iter().any(QuotaWindow::is_unlimited) {
        return ("Unlimited".to_owned(), ThemeRole::Healthy);
    }
    if let Some(budget) = st.key_budget.as_ref() {
        return (
            format!("Budget ${}", budget.remaining_usd),
            if st.last_probe_error.is_some() {
                ThemeRole::Attention
            } else {
                ThemeRole::Healthy
            },
        );
    }
    if let Some(metric) = st.metrics.first() {
        return (
            metric.compact_label(
                st.last_probe_error.is_some() || metric.request_quota_expired_at(now),
            ),
            ThemeRole::Ink,
        );
    }
    if let Some(win) = st.windows.iter().find(|w| w.has_reset_at(now)) {
        let label = window_short_label(account.provider, win);
        return (format!("{label} reset expected"), ThemeRole::Attention);
    }
    if st.last_probe_error.is_some() {
        return ("Probe failed".to_owned(), ThemeRole::Failure);
    }
    ("Quota unknown".to_owned(), ThemeRole::Supporting)
}

fn window_short_label(provider: ProviderKind, window: &QuotaWindow) -> String {
    let base = match window.period() {
        Some(period) => period.label(),
        None => window.window_name.as_str(),
    };
    if window.bucket == ModelBucket::default_bucket() {
        base.to_owned()
    } else if provider == ProviderKind::Agy && window.bucket.as_str() == "claude" {
        format!("{base} claude+gpt")
    } else {
        format!("{base} {}", window.bucket)
    }
}

fn measured_window_summary(
    status: Option<&AccountStatus>,
    now: DateTime<Utc>,
    compact_no_track: bool,
) -> Option<String> {
    let status = status?;
    let window = limiting(status, WindowPeriod::FiveHours).or_else(|| {
        status
            .windows
            .iter()
            .filter(|w| w.remaining.is_some())
            .min_by_key(|w| (w.bucket != ModelBucket::default_bucket(), w.remaining))
    })?;
    let reading = QuotaReading::from_window(
        window,
        status.last_probed_at,
        status.last_probe_error.is_some(),
        now,
    );
    let prefix = match window.period() {
        Some(period) => period.label(),
        None => window.window_name.as_str(),
    };
    match reading {
        QuotaReading::Measured {
            remaining,
            freshness,
            ..
        } => {
            let pct = match freshness {
                crate::tui::quota::QuotaFreshness::Fresh => format!("{remaining} left"),
                crate::tui::quota::QuotaFreshness::Stale => format!("~{remaining} left"),
                crate::tui::quota::QuotaFreshness::ProbeFailed => {
                    format!("{remaining} left (stale)")
                }
            };
            if compact_no_track {
                Some(format!("{prefix} {pct}"))
            } else {
                Some(format!("{prefix} {} {pct}", quota_track(remaining.value())))
            }
        }
        QuotaReading::ResetExpected => Some(format!("{prefix} reset expected")),
        QuotaReading::Unlimited => Some("Unlimited".to_owned()),
        QuotaReading::Unknown { .. } => None,
    }
}

/// Freshness, secondary windows, resets, and error detail shown on line 2 of an account row.
fn secondary_line_text(
    account: &AccountConfig,
    status: Option<&AccountStatus>,
    state: AccountState,
    probed: Option<&std::collections::HashSet<AccountId>>,
    now: DateTime<Utc>,
) -> String {
    let mut parts: Vec<String> = Vec::new();

    if let Some(done) = probed {
        if !done.contains(&account.id) {
            parts.push("Checking…".to_owned());
        } else if status.is_some_and(|s| s.last_probe_error.is_some()) {
            parts.push("Probe failed".to_owned());
        } else {
            parts.push("Updated".to_owned());
        }
    }

    if let Some(st) = status {
        if matches!(state, AccountState::Cooling(_)) {
            if let Some(five) =
                limiting(st, WindowPeriod::FiveHours).filter(|w| !w.has_reset_at(now))
                && let Some(rem) = five.remaining
            {
                parts.push(format!("5h {rem} left"));
            }
        } else if let Some(week) = limiting(st, WindowPeriod::Week) {
            if week.has_reset_at(now) {
                parts.push("Week reset expected".to_owned());
            } else if let Some(rem) = week.remaining {
                let is_stale = st.last_probe_error.is_some()
                    || week.state(st.last_probed_at, now) != WindowState::Fresh;
                let pct = if is_stale {
                    format!("~{rem}")
                } else {
                    rem.to_string()
                };
                if let Some(reset) = week.resets_at.filter(|r| *r > now) {
                    parts.push(format!(
                        "Week {pct} left · Resets in {}",
                        span(reset.signed_duration_since(now))
                    ));
                } else {
                    parts.push(format!("Week {pct} left"));
                }
            }
        } else if let Some(five) = limiting(st, WindowPeriod::FiveHours)
            && let Some(reset) = five.resets_at.filter(|r| *r > now)
        {
            parts.push(format!(
                "Resets in {}",
                span(reset.signed_duration_since(now))
            ));
        }

        // Extra buckets/budgets/metrics for multi-bucket accounts (e.g. Agy, OpenCode).
        let primary_bucket = limiting(st, WindowPeriod::FiveHours).map(|w| &w.bucket);
        for item in summarize_buckets(Some(st), now) {
            if item == "unknown" || item.starts_with("default:") {
                continue;
            }
            if let Some(pb) = primary_bucket
                && item.starts_with(&format!("{pb}:"))
            {
                continue;
            }
            parts.push(item);
        }

        if let Some(failure) = &st.last_probe_error {
            let (summary, _) = plain_account_error(
                &failure.message,
                Some(account.id.as_str()),
                failure.is_authentication(),
            );
            parts.push(summary);
        }

        let has_reset = st.windows.iter().any(|w| w.has_reset_at(now));
        let has_measured = st
            .windows
            .iter()
            .any(|w| w.remaining.is_some() && !w.has_reset_at(now));
        if has_reset && !has_measured {
            parts.push("Reset expected · unverified".to_owned());
        }

        if let Some(at) = st.last_probed_at {
            let age = now.signed_duration_since(at).max(TimeDelta::zero());
            let age_text = span(age);
            if matches!(state, AccountState::Cooling(_)) {
                parts.push(format!("Last reading {age_text} ago"));
            } else if st.last_probe_error.is_some() {
                if has_measured {
                    parts.push(format!("Stale · Last reading {age_text} ago"));
                } else {
                    parts.push(format!("Last reading {age_text} ago"));
                }
            } else if age >= TimeDelta::minutes(FRESH_WINDOW_MINUTES) {
                parts.push(format!("Stale · Checked {age_text} ago"));
            } else {
                parts.push(format!("Checked {age_text} ago"));
            }
        } else {
            parts.push("Never checked".to_owned());
        }
    } else {
        parts.push("Never checked".to_owned());
    }

    parts.join(" · ")
}

impl AccountsFrame<'_> {
    /// Renders either the Filters and sort sheet or the Accounts comparison list.
    pub(super) fn render_list(&self, frame: &mut Frame<'_>, area: Rect) {
        if let Some(draft) = &self.state.filters {
            self.render_filters(frame, area, draft);
            return;
        }
        let visible = self.state.visible(self.data);
        self.state.record_order(&visible);
        let selected_row = self.state.resolve_list_row_index(self.data, &visible);
        let rows = AccountsState::list_rows(self.data, &visible);
        let selected_account = match rows.get(selected_row) {
            Some(ListRow::Account(account)) => Some(*account),
            _ => None,
        };
        let total = self.data.accounts.len();
        let title_right = format!("{total} account{}", if total == 1 { "" } else { "s" });
        let context = self.list_context();
        let selected_action = self.state.list_selected_verb(self.data, &visible);
        let status = self.list_status(selected_account);

        let spec = ShellSpec {
            title: "Toly / Accounts",
            title_right: Some(&title_right),
            context: &context,
            selected_action: Some(selected_action),
            hints: ShellHints {
                esc_label: Some("Back"),
                menu: true,
                help: true,
                secondary: &[
                    ("f", "Filters"),
                    ("a", "Add"),
                    ("i", "Import"),
                    ("l", "Log in"),
                    ("r", "Probe"),
                ],
                override_mode: None,
            },
            status: status.as_ref().map(|(text, role)| ShellStatus {
                text: text.as_str(),
                role: *role,
            }),
            split: ShellSplit::PassivePreview,
        };
        let Some(regions) = render_shell(frame, area, &spec, self.theme) else {
            return;
        };

        let items = self.build_list_items(&rows, selected_row, usize::from(regions.primary.width));
        let rendered_lines =
            window_list_items(&items, selected_row, usize::from(regions.primary.height));
        frame.render_widget(Paragraph::new(rendered_lines), regions.primary);

        if let Some(preview) = regions.preview {
            self.render_list_preview(frame, preview, selected_account, rows.get(selected_row));
        }
    }

    fn list_context(&self) -> String {
        let mut parts = vec![self.state.sort.label().to_owned()];
        if self.state.filter != FilterMode::All {
            parts.push(self.state.filter.label().to_owned());
        }
        if let Some(provider) = self.state.provider_filter {
            parts.push(provider_short_name(provider).to_owned());
        }
        let counts = account_counts_summary(self.data);
        if !counts.is_empty() {
            parts.push(counts);
        }
        parts.join("  ·  ")
    }

    fn list_status(&self, selected: Option<&AccountConfig>) -> Option<(String, ThemeRole)> {
        if let Some(notice) = &self.state.notice {
            let role = if notice.starts_with("Could not") {
                ThemeRole::Failure
            } else {
                ThemeRole::Ink
            };
            return Some((notice.clone(), role));
        }
        if let Some(status) = self.status {
            return Some((status.to_owned(), ThemeRole::Supporting));
        }
        let account = selected?;
        let st = self.data.status(account);
        match self.data.state_of(account) {
            AccountState::AuthRequired => Some((
                format!("Sign-in needed for {}. Press l to log in.", account.id),
                ThemeRole::Attention,
            )),
            AccountState::ProbeError => st.and_then(|s| s.last_probe_error.as_ref()).map(|err| {
                let (summary, _) =
                    plain_account_error(&err.message, Some(account.id.as_str()), false);
                (format!("{}: {summary}", account.id), ThemeRole::Failure)
            }),
            AccountState::Disabled => Some((
                format!("{} is disabled. Press Space to enable.", account.id),
                ThemeRole::Supporting,
            )),
            _ => None,
        }
    }

    fn build_list_items(
        &self,
        rows: &[ListRow<'_>],
        selected_row: usize,
        width: usize,
    ) -> Vec<RenderedItem> {
        let mut items = Vec::new();
        if self.data.accounts.is_empty() {
            items.push(RenderedItem {
                lines: vec![Line::styled(
                    format!("{UNSELECTED_PREFIX}No accounts configured."),
                    self.theme.role(ThemeRole::Supporting),
                )],
                selectable: false,
                row_index: None,
            });
            items.push(RenderedItem {
                lines: vec![group_gap()],
                selectable: false,
                row_index: None,
            });
        } else if self.state.visible(self.data).is_empty() {
            items.push(RenderedItem {
                lines: vec![Line::styled(
                    format!("{UNSELECTED_PREFIX}No accounts match the active filters."),
                    self.theme.role(ThemeRole::Supporting),
                )],
                selectable: false,
                row_index: None,
            });
            items.push(RenderedItem {
                lines: vec![group_gap()],
                selectable: false,
                row_index: None,
            });
        }

        let mut inserted_action_gap = false;
        for (idx, row) in rows.iter().enumerate() {
            let selected = idx == selected_row;
            match row {
                ListRow::Account(account) => {
                    let lines = self.account_row_lines(account, selected, width);
                    items.push(RenderedItem {
                        lines,
                        selectable: true,
                        row_index: Some(idx),
                    });
                    items.push(RenderedItem {
                        lines: vec![group_gap()],
                        selectable: false,
                        row_index: None,
                    });
                }
                ListRow::Action(action) => {
                    if !inserted_action_gap
                        && idx > 0
                        && matches!(rows.get(idx - 1), Some(ListRow::Account(_)))
                    {
                        inserted_action_gap = true;
                    }
                    let label = if *action == ListAction::Filters && self.state.has_active_filters()
                    {
                        "Filters and sort (active)"
                    } else {
                        action.label()
                    };
                    items.push(RenderedItem {
                        lines: vec![action_line(self.theme, selected, label, width)],
                        selectable: true,
                        row_index: Some(idx),
                    });
                }
            }
        }
        items
    }

    fn account_row_lines(
        &self,
        account: &AccountConfig,
        selected: bool,
        width: usize,
    ) -> Vec<Line<'static>> {
        let status = self.data.status(account);
        let state = self.data.state_of(account);
        let health = toly_core::AccountStatus::classify(
            account,
            status,
            &ModelBucket::default_bucket(),
            self.data.now,
        );
        let id_w = if width >= WIDE_ID_THRESHOLD {
            ID_WIDTH_REGULAR
        } else {
            ID_WIDTH_COMPACT
        };
        let prefix = action_prefix(selected);
        let fixed_w = 2 + id_w + 1 + PROVIDER_WIDTH + 1 + STATE_WIDTH + 1;
        let quota_w = width.saturating_sub(fixed_w);

        let id_cell = fit_with_pad(account.id.as_str(), id_w);
        let prov_cell = fit_with_pad(provider_short_name(account.provider), PROVIDER_WIDTH);
        let state_cell = fit_with_pad(state.label(), STATE_WIDTH);
        let (quota_raw, quota_role) = primary_quota_summary(account, status, state, self.data.now);
        let quota_cell = fit_cells(&quota_raw, quota_w);

        let state_style_resolved = if matches!(state, AccountState::Cooling(_)) {
            health_style(health, self.theme)
        } else {
            state_style(state, self.theme)
        };
        let line1 = if selected {
            let text = format!("{prefix}{id_cell} {prov_cell} {state_cell} {quota_cell}");
            let used = display_width(&text);
            let pad = " ".repeat(width.saturating_sub(used));
            Line::styled(
                format!("{text}{pad}"),
                self.theme.role(ThemeRole::Selection),
            )
        } else {
            Line::from(vec![
                Span::styled(prefix, self.theme.role(ThemeRole::Ink)),
                Span::styled(id_cell, self.theme.role(ThemeRole::Ink)),
                Span::raw(" "),
                Span::styled(prov_cell, self.theme.role(ThemeRole::Supporting)),
                Span::raw(" "),
                Span::styled(state_cell, state_style_resolved),
                Span::raw(" "),
                Span::styled(quota_cell, self.theme.role(quota_role)),
            ])
        };

        let second_raw = secondary_line_text(account, status, state, self.probed, self.data.now);
        let second_body = fit_cells(&second_raw, width.saturating_sub(2));
        let second_role = if matches!(health, AccountHealth::ProbeError)
            && status.is_some_and(|s| s.last_probed_at.is_none())
        {
            ThemeRole::Failure
        } else {
            ThemeRole::Supporting
        };
        let line2 = Line::styled(
            format!("{UNSELECTED_PREFIX}{second_body}"),
            self.theme.role(second_role),
        );
        vec![line1, line2]
    }

    fn render_list_preview(
        &self,
        frame: &mut Frame<'_>,
        preview: Rect,
        selected: Option<&AccountConfig>,
        focused_row: Option<&ListRow<'_>>,
    ) {
        let preview_w = usize::from(preview.width);
        let Some(account) = selected else {
            let heading = match focused_row {
                Some(ListRow::Action(action)) => action.label(),
                _ => "Accounts",
            };
            let counts = account_counts_summary(self.data);
            let lines = if counts.is_empty() {
                vec![Line::styled(
                    "Add an account or import existing CLI logins.",
                    self.theme.role(ThemeRole::Supporting),
                )]
            } else {
                vec![Line::styled(counts, self.theme.role(ThemeRole::Supporting))]
            };
            render_passive_preview(frame, preview, Some(heading), &lines, self.theme);
            return;
        };

        let status = self.data.status(account);
        let login = AccountStatus::login_label(status);
        let mut lines = vec![
            Line::styled(
                format!(
                    "{}  ·  Priority {}",
                    provider_display_name(account.provider),
                    account.priority
                ),
                self.theme.role(ThemeRole::Ink),
            ),
            Line::styled(
                format!("Label: {}  ·  Login: {login}", account.label),
                self.theme.role(ThemeRole::Supporting),
            ),
            group_gap(),
        ];

        if let Some(buckets) = status.and_then(|s| all_buckets_left(s, self.data.now)) {
            for wrapped in wrap_cells(&buckets, preview_w) {
                lines.push(Line::styled(wrapped, self.theme.role(ThemeRole::Ink)));
            }
        } else {
            for item in summarize_buckets(status, self.data.now) {
                lines.push(Line::styled(item, self.theme.role(ThemeRole::Supporting)));
            }
        }

        if let Some(failure) = status.and_then(|s| s.last_probe_error.as_ref()) {
            lines.push(group_gap());
            let (summary, fix) = plain_account_error(
                &failure.message,
                Some(account.id.as_str()),
                failure.is_authentication(),
            );
            let text = match fix {
                Some(hint) => format!("{summary} ({hint})"),
                None => summary,
            };
            for wrapped in wrap_cells(&text, preview_w) {
                lines.push(Line::styled(wrapped, self.theme.role(ThemeRole::Failure)));
            }
        }

        if self.state.show_telemetry {
            lines.push(group_gap());
            let summary = self.telemetry.and_then(|map| map.get(&account.id));
            lines.extend(side_panel_lines(summary, self.theme));
        }

        render_passive_preview(
            frame,
            preview,
            Some(account.id.as_str()),
            &lines,
            self.theme,
        );
    }

    fn render_filters(&self, frame: &mut Frame<'_>, area: Rect, draft: &FiltersDraft) {
        let visible_count = self.state.visible(self.data).len();
        let total = self.data.accounts.len();
        let title_right = format!("{visible_count} of {total} shown");
        let options = FiltersDraft::options(self.state, self.data);
        let cursor = draft.cursor.min(options.len().saturating_sub(1));
        let verb = draft.selected_verb(self.state, self.data);

        let spec = ShellSpec {
            title: "Toly / Accounts / Filters",
            title_right: Some(&title_right),
            context: "Choose sort order or filter",
            selected_action: Some(verb),
            hints: ShellHints {
                esc_label: Some("Cancel"),
                menu: false,
                help: false,
                secondary: &[],
                override_mode: Some(&[("Up/Down", "Choose"), ("Enter", verb), ("Esc", "Cancel")]),
            },
            status: None,
            split: ShellSplit::SingleColumn,
        };
        let Some(regions) = render_shell(frame, area, &spec, self.theme) else {
            return;
        };

        let width = usize::from(regions.primary.width);
        let mut items: Vec<RenderedItem> = Vec::new();
        let mut prev_section: Option<&str> = None;

        for (idx, option) in options.iter().enumerate() {
            let section = match option {
                FilterOption::Sort(_) => "Sort",
                FilterOption::State(_) => "State",
                FilterOption::Provider(_) => "Provider",
                FilterOption::ClearFilters => "Reset",
            };
            if prev_section != Some(section) {
                if prev_section.is_some() {
                    items.push(RenderedItem {
                        lines: vec![group_gap()],
                        selectable: false,
                        row_index: None,
                    });
                }
                if section != "Reset" {
                    items.push(RenderedItem {
                        lines: vec![Line::styled(
                            format!("{UNSELECTED_PREFIX}{section}"),
                            self.theme
                                .role(ThemeRole::Heading)
                                .add_modifier(Modifier::BOLD),
                        )],
                        selectable: false,
                        row_index: None,
                    });
                }
                prev_section = Some(section);
            }
            let selected = idx == cursor;
            let label = match option {
                FilterOption::Sort(mode) => {
                    if *mode == self.state.sort {
                        format!("{} (current)", mode.label())
                    } else {
                        mode.label().to_owned()
                    }
                }
                FilterOption::State(mode) => {
                    if *mode == self.state.filter {
                        format!("{} (current)", mode.label())
                    } else {
                        mode.label().to_owned()
                    }
                }
                FilterOption::Provider(None) => {
                    if self.state.provider_filter.is_none() {
                        "All providers (current)".to_owned()
                    } else {
                        "All providers".to_owned()
                    }
                }
                FilterOption::Provider(Some(kind)) => {
                    let name = provider_short_name(*kind);
                    if self.state.provider_filter == Some(*kind) {
                        format!("{name} (current)")
                    } else {
                        name.to_owned()
                    }
                }
                FilterOption::ClearFilters => "Clear filters".to_owned(),
            };
            items.push(RenderedItem {
                lines: vec![action_line(self.theme, selected, &label, width)],
                selectable: true,
                row_index: Some(idx),
            });
        }

        let lines = window_list_items(&items, cursor, usize::from(regions.primary.height));
        frame.render_widget(Paragraph::new(lines), regions.primary);
    }
}

/// Windows `items` to `height` lines keeping the whole item containing `selected_row` in view.
fn window_list_items(
    items: &[RenderedItem],
    selected_row: usize,
    height: usize,
) -> Vec<Line<'static>> {
    if height == 0 {
        return Vec::new();
    }
    let mut flat: Vec<Line<'static>> = Vec::new();
    let mut sel_start = 0usize;
    let mut sel_end = 0usize;
    for item in items {
        let start = flat.len();
        flat.extend(item.lines.iter().cloned());
        if item.selectable && item.row_index == Some(selected_row) {
            sel_start = start;
            sel_end = flat.len();
        }
    }
    if flat.len() <= height {
        return flat;
    }
    let mut start = 0usize;
    if sel_end > height {
        start = sel_end.saturating_sub(height);
    }
    if sel_start < start {
        start = sel_start;
    }
    let end = (start + height).min(flat.len());
    flat.into_iter().skip(start).take(end - start).collect()
}

impl AccountsState {
    pub(in crate::tui::accounts) const fn has_active_filters(&self) -> bool {
        !matches!(self.filter, FilterMode::All) || self.provider_filter.is_some()
    }

    fn record_order(&self, visible: &[&AccountConfig]) {
        let mut order = self.last_order.borrow_mut();
        order.clear();
        order.extend(visible.iter().map(|account| account.id.clone()));
    }

    /// The accounts the list shows, in its current sort order.
    pub(in crate::tui) fn visible<'a>(&self, data: AccountsData<'a>) -> Vec<&'a AccountConfig> {
        let mut visible: Vec<&AccountConfig> = data
            .accounts
            .iter()
            .filter(|account| {
                self.provider_filter
                    .is_none_or(|kind| account.provider == kind)
            })
            .filter(|account| self.filter.matches(data.state_of(account)))
            .collect();
        let by_priority = |a: &&AccountConfig, b: &&AccountConfig| {
            a.priority.cmp(&b.priority).then_with(|| a.id.cmp(&b.id))
        };
        match self.sort {
            SortMode::Configured => {}
            SortMode::Priority => visible.sort_by(by_priority),
            SortMode::Provider => visible.sort_by(|a, b| {
                a.provider
                    .as_str()
                    .cmp(b.provider.as_str())
                    .then_with(|| by_priority(a, b))
            }),
            SortMode::State => visible.sort_by(|a, b| {
                data.state_of(a)
                    .severity()
                    .cmp(&data.state_of(b).severity())
                    .then_with(|| by_priority(a, b))
            }),
        }
        visible
    }

    /// Resolves the active account in the list, preserving ID across refresh and picking the
    /// next surviving neighbor after removal.
    pub(in crate::tui::accounts) fn resolve_selected_account<'a>(
        &self,
        visible: &[&'a AccountConfig],
    ) -> Option<&'a AccountConfig> {
        if self.list_action.is_some() || visible.is_empty() {
            return None;
        }
        if let Some(id) = &self.selected
            && let Some(found) = visible.iter().find(|account| &account.id == id)
        {
            return Some(*found);
        }
        if self.selected.is_none()
            && let Some(removed_id) = &self.last_account
            && !visible.iter().any(|account| &account.id == removed_id)
        {
            let order = self.last_order.borrow();
            if let Some(pos) = order.iter().position(|id| id == removed_id) {
                for candidate in order.iter().skip(pos + 1) {
                    if let Some(found) = visible.iter().find(|account| &account.id == candidate) {
                        return Some(*found);
                    }
                }
                for candidate in order[..pos].iter().rev() {
                    if let Some(found) = visible.iter().find(|account| &account.id == candidate) {
                        return Some(*found);
                    }
                }
            }
        }
        if self.selected.is_none()
            && self.last_account.is_none()
            && let Some(pinned) = self.pinned_selected.borrow().as_ref()
            && let Some(found) = visible.iter().find(|account| &account.id == pinned)
        {
            return Some(*found);
        }
        let first = visible.first().copied();
        if self.selected.is_none() && self.last_account.is_none() {
            *self.pinned_selected.borrow_mut() = first.map(|account| account.id.clone());
        }
        first
    }

    fn list_rows<'a>(data: AccountsData<'a>, visible: &[&'a AccountConfig]) -> Vec<ListRow<'a>> {
        let mut rows: Vec<ListRow<'a>> = visible.iter().copied().map(ListRow::Account).collect();
        if !data.accounts.is_empty() && visible.is_empty() {
            rows.push(ListRow::Action(ListAction::ClearFilters));
        }
        if !data.accounts.is_empty() {
            rows.push(ListRow::Action(ListAction::Filters));
        }
        rows.push(ListRow::Action(ListAction::Add));
        rows.push(ListRow::Action(ListAction::Import));
        rows
    }

    fn resolve_list_row_index(&self, data: AccountsData<'_>, visible: &[&AccountConfig]) -> usize {
        let rows = Self::list_rows(data, visible);
        if let Some(action) = self.list_action
            && let Some(idx) = rows
                .iter()
                .position(|row| matches!(row, ListRow::Action(candidate) if *candidate == action))
        {
            return idx;
        }
        if let Some(account) = self.resolve_selected_account(visible)
            && let Some(idx) = rows.iter().position(
                |row| matches!(row, ListRow::Account(candidate) if candidate.id == account.id),
            )
        {
            return idx;
        }
        0
    }

    pub(in crate::tui::accounts) fn list_selected_verb(
        &self,
        data: AccountsData<'_>,
        visible: &[&AccountConfig],
    ) -> &'static str {
        let rows = Self::list_rows(data, visible);
        let idx = self.resolve_list_row_index(data, visible);
        match rows.get(idx) {
            Some(ListRow::Account(_)) => "Details",
            Some(ListRow::Action(action)) => action.verb(),
            None => "Add",
        }
    }

    /// The account keys act on: the one in detail, else the currently selected account row.
    #[cfg(test)]
    pub(in crate::tui::accounts) fn current<'a>(
        &self,
        data: AccountsData<'a>,
    ) -> Option<&'a AccountConfig> {
        if let Some(id) = &self.detail {
            return data.accounts.iter().find(|account| &account.id == id);
        }
        let visible = self.visible(data);
        self.resolve_selected_account(&visible)
    }

    fn set_list_row(&mut self, row: usize, data: AccountsData<'_>) {
        let visible = self.visible(data);
        self.record_order(&visible);
        let rows = Self::list_rows(data, &visible);
        match rows.get(row) {
            Some(ListRow::Account(account)) => {
                self.list_action = None;
                self.selected = Some(account.id.clone());
                self.last_account = Some(account.id.clone());
                *self.pinned_selected.borrow_mut() = Some(account.id.clone());
            }
            Some(ListRow::Action(action)) => {
                self.list_action = Some(*action);
            }
            None => {}
        }
    }

    fn move_list_cursor(&mut self, delta: isize, data: AccountsData<'_>) {
        let visible = self.visible(data);
        self.record_order(&visible);
        let rows = Self::list_rows(data, &visible);
        if rows.is_empty() {
            return;
        }
        let current = self.resolve_list_row_index(data, &visible);
        let max_idx = rows.len().saturating_sub(1);
        let next = if delta < 0 {
            current.saturating_sub(delta.unsigned_abs())
        } else {
            current.saturating_add(delta.unsigned_abs()).min(max_idx)
        };
        self.set_list_row(next, data);
    }

    /// Cycles through all providers and each one that has an account, keeping ID if visible.
    fn next_provider(&mut self, data: AccountsData<'_>) {
        let mut providers: Vec<_> = data
            .accounts
            .iter()
            .map(|account| account.provider)
            .collect();
        providers.sort_unstable_by_key(|kind| kind.as_str());
        providers.dedup();
        let next = providers
            .iter()
            .position(|kind| Some(*kind) == self.provider_filter)
            .map_or(0, |index| index + 1);
        self.provider_filter = providers.get(next).copied();
        self.list_action = None;
        let visible = self.visible(data);
        if let Some(id) = &self.selected
            && !visible.iter().any(|a| &a.id == id)
        {
            self.selected = visible.first().map(|a| a.id.clone());
        }
        (*self.pinned_selected.borrow_mut()).clone_from(&self.selected);
    }

    pub(in crate::tui::accounts) fn handle_list_key(
        &mut self,
        code: KeyCode,
        data: AccountsData<'_>,
    ) -> AccountsEffect {
        let visible = self.visible(data);
        self.record_order(&visible);
        let current_idx = self.resolve_list_row_index(data, &visible);
        let rows = Self::list_rows(data, &visible);
        let selected_account = match rows.get(current_idx) {
            Some(ListRow::Account(account)) => Some(*account),
            _ => None,
        };

        match code {
            KeyCode::Down | KeyCode::Tab | KeyCode::Char('j') => self.move_list_cursor(1, data),
            KeyCode::Up | KeyCode::BackTab | KeyCode::Char('k') => self.move_list_cursor(-1, data),
            KeyCode::PageDown => self.move_list_cursor(4, data),
            KeyCode::PageUp => self.move_list_cursor(-4, data),
            KeyCode::Home => self.set_list_row(0, data),
            KeyCode::End => {
                let last = rows.len().saturating_sub(1);
                self.set_list_row(last, data);
            }
            KeyCode::Char('?') => {
                self.help = true;
                self.help_scroll = 0;
            }
            KeyCode::Char('r') => return AccountsEffect::Probe,
            KeyCode::Char('l') => {
                if let Some(account) = selected_account {
                    return AccountsEffect::Login(account.id.clone());
                }
            }
            KeyCode::Char(' ') => {
                if let Some(account) = selected_account {
                    return Self::toggle(account);
                }
            }
            KeyCode::Char('f') => {
                self.notice = None;
                self.filters = Some(FiltersDraft::open(self));
            }
            KeyCode::Char('s') => {
                self.sort = self.sort.next();
            }
            KeyCode::Char('p') => self.next_provider(data),
            KeyCode::Char('a') => return self.start_add(),
            KeyCode::Char('i') => return self.start_import(),
            KeyCode::Esc => {
                self.notice = None;
                return AccountsEffect::Back;
            }
            KeyCode::Enter => match rows.get(current_idx) {
                Some(ListRow::Account(account)) => {
                    self.notice = None;
                    let id = account.id.clone();
                    self.open_detail(id);
                }
                Some(ListRow::Action(ListAction::ClearFilters)) => {
                    self.filter = FilterMode::All;
                    self.provider_filter = None;
                    self.list_action = None;
                    let restored = self.visible(data);
                    self.selected = restored.first().map(|a| a.id.clone());
                    self.last_account = self.selected.clone();
                }
                Some(ListRow::Action(ListAction::Filters)) => {
                    self.notice = None;
                    self.filters = Some(FiltersDraft::open(self));
                }
                Some(ListRow::Action(ListAction::Add)) => return self.start_add(),
                Some(ListRow::Action(ListAction::Import)) => return self.start_import(),
                None => {}
            },
            _ => {}
        }
        AccountsEffect::None
    }

    pub(in crate::tui::accounts) fn handle_filters_key(
        &mut self,
        code: KeyCode,
        data: AccountsData<'_>,
    ) -> AccountsEffect {
        let Some(mut draft) = self.filters else {
            return AccountsEffect::None;
        };
        let options = FiltersDraft::options(self, data);
        let max_idx = options.len().saturating_sub(1);
        draft.cursor = draft.cursor.min(max_idx);

        match code {
            KeyCode::Esc | KeyCode::Char('f') => {
                self.sort = draft.prev_sort;
                self.filter = draft.prev_filter;
                self.provider_filter = draft.prev_provider;
                self.filters = None;
            }
            KeyCode::Down | KeyCode::Tab | KeyCode::Char('j') => {
                draft.cursor = (draft.cursor + 1).min(max_idx);
                self.filters = Some(draft);
            }
            KeyCode::Up | KeyCode::BackTab | KeyCode::Char('k') => {
                draft.cursor = draft.cursor.saturating_sub(1);
                self.filters = Some(draft);
            }
            KeyCode::Home => {
                draft.cursor = 0;
                self.filters = Some(draft);
            }
            KeyCode::End => {
                draft.cursor = max_idx;
                self.filters = Some(draft);
            }
            KeyCode::Enter => {
                if let Some(option) = options.get(draft.cursor) {
                    match *option {
                        FilterOption::Sort(mode) => self.sort = mode,
                        FilterOption::State(mode) => self.filter = mode,
                        FilterOption::Provider(provider) => self.provider_filter = provider,
                        FilterOption::ClearFilters => {
                            self.filter = FilterMode::All;
                            self.provider_filter = None;
                        }
                    }
                }
                self.filters = None;
                self.list_action = None;
                let visible = self.visible(data);
                if let Some(id) = &self.selected
                    && !visible.iter().any(|a| &a.id == id)
                {
                    self.selected = visible.first().map(|a| a.id.clone());
                }
                if self.selected.is_none() {
                    self.selected = visible.first().map(|a| a.id.clone());
                }
                self.last_account = self.selected.clone();
                (*self.pinned_selected.borrow_mut()).clone_from(&self.selected);
            }
            _ => {}
        }
        AccountsEffect::None
    }
}
