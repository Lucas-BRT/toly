//! Accounts comparison list, filters sheet, and passive wide preview.

use super::modes::{provider_display_name, provider_short_name};
use super::view::{account_counts_summary, fit_with_pad, format_age_short, format_local_reset};
use super::{
    AccountState, AccountsData, AccountsEffect, AccountsFrame, AccountsState, FilterMode, SortMode,
};
use crate::tui::quota::{
    QuotaFreshness, QuotaReading, health_style, quota_track, span, state_style, summarize_buckets,
};
use crate::tui::telemetry::side_panel_lines;
use crate::tui::theme::ThemeRole;
use crate::tui::view::{
    BodyTracks, FooterBehavior, ResponsiveShellSpec, ShellHints, ShellLayout, ShellStatus,
    ShellTier, SpanningBands, TrackOrder, UNSELECTED_PREFIX, action_line, action_prefix,
    display_width, fit_cells, group_gap, plain_account_error, render_backdrop,
    render_clipped_lines, render_passive_track, render_responsive_shell, wrap_cells, wrap_prose,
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
        Some(WindowPeriod::FiveHours) => "5h",
        Some(WindowPeriod::Week) => "Week",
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

fn period_label(window: &QuotaWindow) -> &str {
    match window.period() {
        Some(WindowPeriod::FiveHours) => "5h",
        Some(WindowPeriod::Week) => "Week",
        None => window.window_name.as_str(),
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
    let prefix = period_label(window);
    match reading {
        QuotaReading::Measured {
            remaining,
            freshness,
            ..
        } => {
            let pct = match freshness {
                QuotaFreshness::Fresh => format!("{remaining} left"),
                QuotaFreshness::Stale => format!("~{remaining} left"),
                QuotaFreshness::ProbeFailed => format!("{remaining} left (stale)"),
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
        let Some(probe_regions) = ShellLayout::compute_responsive(
            area,
            BodyTracks::TwoTracks(TrackOrder::WiderFirst),
            SpanningBands::default(),
            FooterBehavior::Responsive { content_rows: 0 },
            false,
        ) else {
            let _ = render_backdrop(frame, self.theme);
            return;
        };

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

        let tier = probe_regions.tier;
        let primary_w = usize::from(probe_regions.primary.width);
        let has_table_header = tier != ShellTier::Compact && !visible.is_empty();
        let items = match tier {
            ShellTier::Compact => self.build_list_items(
                &rows,
                selected_row,
                primary_w,
                usize::from(probe_regions.primary.height),
            ),
            ShellTier::Laptop => self.build_laptop_items(&rows, selected_row, primary_w),
            ShellTier::FullScreen => self.build_full_screen_items(&rows, selected_row, primary_w),
        };
        let left_rows: usize = usize::from(has_table_header)
            + items.iter().map(|item| item.lines.len()).sum::<usize>();
        let supporting = probe_regions.preview.map(|preview| {
            self.build_supporting_track(
                selected_account,
                rows.get(selected_row),
                usize::from(preview.width),
                tier,
            )
        });
        let right_rows = supporting.as_ref().map_or(0, |(_, lines)| 1 + lines.len());
        let content_rows = u16::try_from(left_rows.max(right_rows)).unwrap_or(u16::MAX);

        let spec = ResponsiveShellSpec {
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
            tracks: BodyTracks::TwoTracks(TrackOrder::WiderFirst),
            bands: SpanningBands::default(),
            footer: FooterBehavior::Responsive { content_rows },
        };
        let Some(regions) = render_responsive_shell(frame, area, &spec, self.theme) else {
            return;
        };
        self.paint_list_body(
            frame,
            &regions,
            &items,
            selected_row,
            tier,
            has_table_header,
            supporting,
        );
    }

    #[allow(clippy::too_many_arguments)]
    fn paint_list_body(
        &self,
        frame: &mut Frame<'_>,
        regions: &crate::tui::view::ShellRegions,
        items: &[RenderedItem],
        selected_row: usize,
        tier: ShellTier,
        has_table_header: bool,
        supporting: Option<(String, Vec<Line<'static>>)>,
    ) {
        let primary_w = usize::from(regions.primary.width);
        if has_table_header && regions.primary.height > 0 {
            let header_rect = Rect::new(
                regions.primary.x,
                regions.primary.y,
                regions.primary.width,
                1,
            );
            let header_line = match tier {
                ShellTier::Laptop => self.laptop_header_line(primary_w),
                ShellTier::FullScreen => self.full_screen_header_line(primary_w),
                ShellTier::Compact => unreachable!("compact has no table header"),
            };
            render_clipped_lines(frame, header_rect, &[header_line]);

            let list_rect = Rect::new(
                regions.primary.x,
                regions.primary.y + 1,
                regions.primary.width,
                regions.primary.height.saturating_sub(1),
            );
            let rendered_lines =
                window_list_items(items, selected_row, usize::from(list_rect.height));
            frame.render_widget(Paragraph::new(rendered_lines), list_rect);
        } else {
            let rendered_lines =
                window_list_items(items, selected_row, usize::from(regions.primary.height));
            frame.render_widget(Paragraph::new(rendered_lines), regions.primary);
        }

        if let (Some(preview), Some((heading, lines))) = (regions.preview, supporting) {
            render_passive_track(frame, preview, Some(&heading), &lines, self.theme);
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
        body_height: usize,
    ) -> Vec<RenderedItem> {
        let account_count = rows
            .iter()
            .filter(|r| matches!(r, ListRow::Account(_)))
            .count();
        let action_count = rows.len().saturating_sub(account_count);
        let spaced_rows = account_count * 3 + action_count;
        let compact_dense = body_height > 0 && spaced_rows > body_height && account_count > 4;

        let mut items = Vec::new();
        self.append_empty_notice(&mut items);

        let mut inserted_action_gap = false;
        for (idx, row) in rows.iter().enumerate() {
            let selected = idx == selected_row;
            match row {
                ListRow::Account(account) => {
                    let lines = self.account_row_lines(account, selected, width, compact_dense);
                    items.push(RenderedItem {
                        lines,
                        selectable: true,
                        row_index: Some(idx),
                    });
                    if !compact_dense {
                        items.push(RenderedItem {
                            lines: vec![group_gap()],
                            selectable: false,
                            row_index: None,
                        });
                    }
                }
                ListRow::Action(action) => {
                    if compact_dense
                        && !inserted_action_gap
                        && idx > 0
                        && matches!(rows.get(idx - 1), Some(ListRow::Account(_)))
                    {
                        items.push(RenderedItem {
                            lines: vec![group_gap()],
                            selectable: false,
                            row_index: None,
                        });
                        inserted_action_gap = true;
                    }
                    self.append_action_row(&mut items, *action, idx, selected, width);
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
        compact_dense: bool,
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

        let mut second_raw =
            secondary_line_text(account, status, state, self.probed, self.data.now);
        if compact_dense && display_width(&second_raw) < 48 {
            let mut extra = vec![second_raw];
            if matches!(state, AccountState::Disabled) {
                extra.push("Excluded from routing".to_owned());
            } else if matches!(state, AccountState::Unknown) {
                extra.push("Probe to measure".to_owned());
            }
            if !account.label.as_str().is_empty() && account.label.as_str() != account.id.as_str() {
                extra.push(account.label.to_string());
            }
            extra.push(format!("Priority {}", account.priority));
            second_raw = extra.join(" · ");
        }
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

    fn append_empty_notice(&self, items: &mut Vec<RenderedItem>) {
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
    }

    fn append_action_row(
        &self,
        items: &mut Vec<RenderedItem>,
        action: ListAction,
        idx: usize,
        selected: bool,
        width: usize,
    ) {
        let label = if action == ListAction::Filters && self.state.has_active_filters() {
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

    fn laptop_header_line(&self, width: usize) -> Line<'static> {
        let next_w =
            width.saturating_sub(2 + ID_WIDTH_REGULAR + 1 + PROVIDER_WIDTH + 1 + STATE_WIDTH + 1);
        let text = format!(
            "{UNSELECTED_PREFIX}{} {} {} {}",
            fit_with_pad("Account", ID_WIDTH_REGULAR),
            fit_with_pad("Provider", PROVIDER_WIDTH),
            fit_with_pad("State", STATE_WIDTH),
            fit_cells("Next window", next_w),
        );
        Line::styled(
            text,
            self.theme
                .role(ThemeRole::Heading)
                .add_modifier(Modifier::BOLD),
        )
    }

    fn build_laptop_items(
        &self,
        rows: &[ListRow<'_>],
        selected_row: usize,
        width: usize,
    ) -> Vec<RenderedItem> {
        let mut items = Vec::new();
        self.append_empty_notice(&mut items);

        let mut inserted_action_gap = false;
        let fixed_w = 2 + ID_WIDTH_REGULAR + 1 + PROVIDER_WIDTH + 1 + STATE_WIDTH + 1;
        let next_w = width.saturating_sub(fixed_w);

        for (idx, row) in rows.iter().enumerate() {
            let selected = idx == selected_row;
            match row {
                ListRow::Account(account) => {
                    let line = self.laptop_account_line(account, selected, width, next_w);
                    items.push(RenderedItem {
                        lines: vec![line],
                        selectable: true,
                        row_index: Some(idx),
                    });
                }
                ListRow::Action(action) => {
                    if !inserted_action_gap
                        && idx > 0
                        && matches!(rows.get(idx - 1), Some(ListRow::Account(_)))
                    {
                        items.push(RenderedItem {
                            lines: vec![group_gap()],
                            selectable: false,
                            row_index: None,
                        });
                        inserted_action_gap = true;
                    }
                    self.append_action_row(&mut items, *action, idx, selected, width);
                }
            }
        }
        items
    }

    fn laptop_next_window_text(
        &self,
        account: &AccountConfig,
        status: Option<&AccountStatus>,
        state: AccountState,
        next_w: usize,
    ) -> (String, ThemeRole) {
        let (mut quota_raw, quota_role) =
            primary_quota_summary(account, status, state, self.data.now);
        if self.probed.is_some_and(|done| !done.contains(&account.id)) {
            quota_raw = if let Some(measured) = measured_window_summary(status, self.data.now, true)
            {
                format!("Checking · {measured}")
            } else {
                "Checking…".to_owned()
            };
            return (quota_raw, ThemeRole::Attention);
        }
        let age = format_age_short(status.and_then(|s| s.last_probed_at), self.data.now);
        let compact = match state {
            AccountState::Unknown if quota_raw == "Quota unknown" => {
                Some(format!("unknown · {age}"))
            }
            AccountState::Disabled if quota_raw == "Quota unknown" => {
                Some(format!("disabled · {age}"))
            }
            AccountState::AuthRequired if quota_raw == "Press l to log in" => {
                Some(format!("press l · {age}"))
            }
            _ => {
                let candidate = format!("{quota_raw} · {age}");
                if display_width(&candidate) <= next_w {
                    Some(candidate)
                } else {
                    status.and_then(|s| s.last_probed_at).and_then(|at| {
                        let short = format!(
                            "{quota_raw} ({})",
                            span(
                                self.data
                                    .now
                                    .signed_duration_since(at)
                                    .max(TimeDelta::zero()),
                            )
                        );
                        (display_width(&short) <= next_w).then_some(short)
                    })
                }
            }
        };
        if let Some(with_age) = compact
            && display_width(&with_age) <= next_w
        {
            quota_raw = with_age;
        }
        (quota_raw, quota_role)
    }

    fn laptop_account_line(
        &self,
        account: &AccountConfig,
        selected: bool,
        width: usize,
        next_w: usize,
    ) -> Line<'static> {
        let status = self.data.status(account);
        let state = self.data.state_of(account);
        let health = AccountStatus::classify(
            account,
            status,
            &ModelBucket::default_bucket(),
            self.data.now,
        );
        let prefix = action_prefix(selected);
        let id_cell = fit_with_pad(account.id.as_str(), ID_WIDTH_REGULAR);
        let prov_cell = fit_with_pad(provider_short_name(account.provider), PROVIDER_WIDTH);
        let state_cell = fit_with_pad(state.label(), STATE_WIDTH);
        let (quota_raw, quota_role) = self.laptop_next_window_text(account, status, state, next_w);
        let quota_cell = fit_cells(&quota_raw, next_w);
        let state_style_resolved = if matches!(state, AccountState::Cooling(_)) {
            health_style(health, self.theme)
        } else {
            state_style(state, self.theme)
        };
        if selected {
            let text = format!("{prefix}{id_cell} {prov_cell} {state_cell} {quota_cell}");
            let pad = " ".repeat(width.saturating_sub(display_width(&text)));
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
        }
    }

    fn full_screen_columns(width: usize) -> (usize, usize, usize, usize, usize, usize, usize) {
        let wide = width >= 110;
        let id_w = if wide { 15 } else { 13 };
        let prov_w = if wide { 9 } else { 8 };
        let state_w = STATE_WIDTH - 1; // 14
        let win_w = if wide { 11 } else { 9 };
        let quota_w = if wide { 17 } else { 14 };
        let reset_w = if wide { 20 } else { 13 };
        let fixed = 2 + id_w + 1 + prov_w + 1 + state_w + 1 + win_w + 1 + quota_w + 1 + reset_w + 1;
        let age_w = width.saturating_sub(fixed);
        (id_w, prov_w, state_w, win_w, quota_w, reset_w, age_w)
    }

    fn full_screen_header_line(&self, width: usize) -> Line<'static> {
        let (id_w, prov_w, state_w, win_w, quota_w, reset_w, age_w) =
            Self::full_screen_columns(width);
        let text = format!(
            "{UNSELECTED_PREFIX}{} {} {} {} {} {} {}",
            fit_with_pad("Account", id_w),
            fit_with_pad("Provider", prov_w),
            fit_with_pad("State", state_w),
            fit_with_pad("Window", win_w),
            fit_with_pad("Quota left", quota_w),
            fit_with_pad("Resets (local)", reset_w),
            fit_cells("Last checked", age_w),
        );
        Line::styled(
            text,
            self.theme
                .role(ThemeRole::Heading)
                .add_modifier(Modifier::BOLD),
        )
    }

    fn full_screen_window_row(
        &self,
        account: &AccountConfig,
        st: &AccountStatus,
        win: &QuotaWindow,
        fallback_reset: Option<DateTime<Utc>>,
        reset_w: usize,
    ) -> (String, String, ThemeRole, String) {
        let now = self.data.now;
        let win_label = window_short_label(account.provider, win);
        let reading =
            QuotaReading::from_window(win, st.last_probed_at, st.last_probe_error.is_some(), now);
        let (quota_text, quota_role) = match reading {
            QuotaReading::Measured {
                remaining,
                freshness,
                ..
            } => {
                let track = quota_track(remaining.value());
                let label = match freshness {
                    QuotaFreshness::Fresh => format!("{track} {remaining:>3} left"),
                    QuotaFreshness::Stale => format!("{track} ~{remaining} left"),
                    QuotaFreshness::ProbeFailed => format!("{track} {remaining} (stale)"),
                };
                (label, reading.role(win.is_exhausted_at(now)))
            }
            QuotaReading::ResetExpected => ("Reset expected".to_owned(), ThemeRole::Attention),
            QuotaReading::Unlimited => ("Unlimited".to_owned(), ThemeRole::Healthy),
            QuotaReading::Unknown { .. } => ("unknown".to_owned(), ThemeRole::Supporting),
        };
        let reset_text = match win.resets_at.or(fallback_reset) {
            Some(at) if at > now => {
                let local = format_local_reset(at, now);
                if reset_w >= 18 {
                    format!("{local} ({})", span(at.signed_duration_since(now)))
                } else {
                    local
                }
            }
            Some(_) => "Reset expected".to_owned(),
            None => "--".to_owned(),
        };
        (win_label, quota_text, quota_role, reset_text)
    }

    fn account_full_screen_rows(
        &self,
        account: &AccountConfig,
        status: Option<&AccountStatus>,
        acct_state: AccountState,
        reset_w: usize,
    ) -> Vec<(String, String, ThemeRole, String)> {
        let now = self.data.now;
        let mut out: Vec<(String, String, ThemeRole, String)> = Vec::new();
        let default_bucket = ModelBucket::default_bucket();
        let default_cd = status.and_then(|st| st.active_cooldown(&default_bucket, now));

        if let Some(st) = status {
            let mut windows: Vec<&QuotaWindow> = st
                .windows
                .iter()
                .filter(|w| {
                    w.remaining.is_some()
                        || w.is_unlimited()
                        || w.has_reset_at(now)
                        || w.resets_at.is_some()
                })
                .collect();
            windows.sort_by_key(|w| {
                let is_non_default = w.bucket != default_bucket;
                let period_rank = match w.period() {
                    Some(WindowPeriod::FiveHours) => 0u8,
                    Some(WindowPeriod::Week) => 1,
                    None => 2,
                };
                (is_non_default, period_rank)
            });

            for (idx, win) in windows.iter().enumerate() {
                let fallback_reset = if idx == 0 {
                    default_cd.map(|c| c.resets_at)
                } else {
                    None
                };
                out.push(self.full_screen_window_row(account, st, win, fallback_reset, reset_w));
            }
            self.append_full_screen_extras(&mut out, st, &windows, reset_w);
        }

        if out.is_empty() {
            let (fallback, role) = match acct_state {
                AccountState::AuthRequired => {
                    ("Press l to log in".to_owned(), ThemeRole::Attention)
                }
                AccountState::Disabled => ("Excluded".to_owned(), ThemeRole::Supporting),
                AccountState::ProbeError => ("Probe failed".to_owned(), ThemeRole::Failure),
                _ => ("unknown".to_owned(), ThemeRole::Supporting),
            };
            out.push(("--".to_owned(), fallback, role, "--".to_owned()));
        }
        out
    }

    fn append_full_screen_extras(
        &self,
        out: &mut Vec<(String, String, ThemeRole, String)>,
        st: &AccountStatus,
        windows: &[&QuotaWindow],
        reset_w: usize,
    ) {
        let now = self.data.now;
        let default_bucket = ModelBucket::default_bucket();
        if let Some(budget) = &st.key_budget {
            let role = if st.last_probe_error.is_some() {
                ThemeRole::Attention
            } else {
                ThemeRole::Healthy
            };
            out.push((
                "Budget".to_owned(),
                format!("${}", budget.remaining_usd),
                role,
                "--".to_owned(),
            ));
        }
        for metric in &st.metrics {
            let is_stale = st.last_probe_error.is_some() || metric.request_quota_expired_at(now);
            out.push((
                "Requests".to_owned(),
                metric.compact_label(is_stale),
                if is_stale {
                    ThemeRole::Attention
                } else {
                    ThemeRole::Ink
                },
                "--".to_owned(),
            ));
        }
        for cd in st.cooldowns.iter().filter(|c| c.is_active(now)) {
            let already_shown = windows
                .iter()
                .any(|w| w.bucket == cd.bucket && w.resets_at.is_some());
            if !already_shown {
                let cd_win = if cd.bucket == default_bucket {
                    "Cooldown".to_owned()
                } else {
                    cd.bucket.to_string()
                };
                let local = format_local_reset(cd.resets_at, now);
                let reset_text = if cd.resets_at > now && reset_w >= 18 {
                    format!(
                        "{local} ({})",
                        span(cd.resets_at.signed_duration_since(now))
                    )
                } else {
                    local
                };
                out.push((
                    cd_win,
                    "Blocked".to_owned(),
                    ThemeRole::Attention,
                    reset_text,
                ));
            }
        }
    }

    fn full_screen_age_text(
        &self,
        account: &AccountConfig,
        status: Option<&AccountStatus>,
        state: AccountState,
        age_w: usize,
    ) -> String {
        if self.probed.is_some_and(|done| !done.contains(&account.id)) {
            return "Checking…".to_owned();
        }
        let base = if let Some(st) = status {
            if let Some(at) = st.last_probed_at {
                let age = self
                    .data
                    .now
                    .signed_duration_since(at)
                    .max(TimeDelta::zero());
                let age_text = format_age_short(Some(at), self.data.now);
                if st.last_probe_error.is_some() || age >= TimeDelta::minutes(FRESH_WINDOW_MINUTES)
                {
                    format!("Stale · {age_text}")
                } else {
                    age_text
                }
            } else if st.last_probe_error.is_some() {
                "Probe failed".to_owned()
            } else {
                "Never checked".to_owned()
            }
        } else {
            "Never checked".to_owned()
        };

        if age_w < 18 {
            return base;
        }
        let candidate = if let Some(failure) = status.and_then(|s| s.last_probe_error.as_ref()) {
            let (summary, _) = plain_account_error(
                &failure.message,
                Some(account.id.as_str()),
                failure.is_authentication(),
            );
            if summary.starts_with(account.id.as_str()) {
                if failure.is_authentication() {
                    format!("{base} · login")
                } else {
                    base.clone()
                }
            } else {
                format!("{base} · {summary}")
            }
        } else if matches!(state, AccountState::Disabled) {
            format!("{base} · off")
        } else if let Some(cd) =
            status.and_then(|s| s.active_cooldown(&ModelBucket::default_bucket(), self.data.now))
        {
            format!("{base} · {}", cd.reason)
        } else {
            let pri = format!("{base} · Priority {}", account.priority);
            if display_width(&pri) <= age_w {
                pri
            } else {
                format!("{base} · Pri {}", account.priority)
            }
        };
        if display_width(&candidate) <= age_w {
            candidate
        } else {
            base
        }
    }

    fn build_full_screen_items(
        &self,
        rows: &[ListRow<'_>],
        selected_row: usize,
        width: usize,
    ) -> Vec<RenderedItem> {
        let mut items = Vec::new();
        self.append_empty_notice(&mut items);

        let mut inserted_action_gap = false;
        for (idx, row) in rows.iter().enumerate() {
            let selected = idx == selected_row;
            match row {
                ListRow::Account(account) => {
                    items.push(RenderedItem {
                        lines: self.full_screen_account_lines(account, selected, width),
                        selectable: true,
                        row_index: Some(idx),
                    });
                }
                ListRow::Action(action) => {
                    if !inserted_action_gap
                        && idx > 0
                        && matches!(rows.get(idx - 1), Some(ListRow::Account(_)))
                    {
                        items.push(RenderedItem {
                            lines: vec![group_gap()],
                            selectable: false,
                            row_index: None,
                        });
                        inserted_action_gap = true;
                    }
                    self.append_action_row(&mut items, *action, idx, selected, width);
                }
            }
        }
        items
    }

    fn full_screen_account_lines(
        &self,
        account: &AccountConfig,
        selected: bool,
        width: usize,
    ) -> Vec<Line<'static>> {
        let (id_w, prov_w, state_w, win_w, quota_w, reset_w, age_w) =
            Self::full_screen_columns(width);
        let status = self.data.status(account);
        let acct_state = self.data.state_of(account);
        let health = AccountStatus::classify(
            account,
            status,
            &ModelBucket::default_bucket(),
            self.data.now,
        );
        let state_style_resolved = if matches!(acct_state, AccountState::Cooling(_)) {
            health_style(health, self.theme)
        } else {
            state_style(acct_state, self.theme)
        };
        let win_rows = self.account_full_screen_rows(account, status, acct_state, reset_w);
        let age_raw = self.full_screen_age_text(account, status, acct_state, age_w);
        let age_cell = fit_cells(&age_raw, age_w);
        let age_role = if age_raw.starts_with("Stale") || age_raw == "Probe failed" {
            ThemeRole::Attention
        } else {
            ThemeRole::Supporting
        };

        let mut account_lines = Vec::with_capacity(win_rows.len());
        for (sub_idx, (win_raw, quota_raw, quota_role, reset_raw)) in
            win_rows.into_iter().enumerate()
        {
            let win_cell = fit_with_pad(&win_raw, win_w);
            let quota_cell = fit_with_pad(&quota_raw, quota_w);
            let reset_cell = fit_with_pad(&reset_raw, reset_w);
            if sub_idx == 0 {
                let prefix = action_prefix(selected);
                let id_cell = fit_with_pad(account.id.as_str(), id_w);
                let prov_cell = fit_with_pad(provider_short_name(account.provider), prov_w);
                let state_cell = fit_with_pad(acct_state.label(), state_w);
                if selected {
                    let text = format!(
                        "{prefix}{id_cell} {prov_cell} {state_cell} {win_cell} {quota_cell} {reset_cell} {age_cell}"
                    );
                    let pad = " ".repeat(width.saturating_sub(display_width(&text)));
                    account_lines.push(Line::styled(
                        format!("{text}{pad}"),
                        self.theme.role(ThemeRole::Selection),
                    ));
                } else {
                    account_lines.push(Line::from(vec![
                        Span::styled(prefix, self.theme.role(ThemeRole::Ink)),
                        Span::styled(id_cell, self.theme.role(ThemeRole::Ink)),
                        Span::raw(" "),
                        Span::styled(prov_cell, self.theme.role(ThemeRole::Supporting)),
                        Span::raw(" "),
                        Span::styled(state_cell, state_style_resolved),
                        Span::raw(" "),
                        Span::styled(win_cell, self.theme.role(ThemeRole::Ink)),
                        Span::raw(" "),
                        Span::styled(quota_cell, self.theme.role(quota_role)),
                        Span::raw(" "),
                        Span::styled(reset_cell, self.theme.role(ThemeRole::Supporting)),
                        Span::raw(" "),
                        Span::styled(age_cell.clone(), self.theme.role(age_role)),
                    ]));
                }
            } else {
                let blank_left = format!(
                    "{UNSELECTED_PREFIX}{} {} {} ",
                    " ".repeat(id_w),
                    " ".repeat(prov_w),
                    " ".repeat(state_w),
                );
                let cont_note = if win_raw.contains("Budget") || win_raw.contains("Requests") {
                    "account metric"
                } else if age_raw.starts_with("Stale") {
                    "stale window"
                } else {
                    "active window"
                };
                account_lines.push(Line::from(vec![
                    Span::styled(blank_left, self.theme.role(ThemeRole::Ink)),
                    Span::styled(win_cell, self.theme.role(ThemeRole::Ink)),
                    Span::raw(" "),
                    Span::styled(quota_cell, self.theme.role(quota_role)),
                    Span::raw(" "),
                    Span::styled(reset_cell, self.theme.role(ThemeRole::Supporting)),
                    Span::raw(" "),
                    Span::styled(
                        fit_cells(cont_note, age_w),
                        self.theme.role(ThemeRole::Supporting),
                    ),
                ]));
            }
        }
        account_lines
    }

    fn account_cause_lines(
        &self,
        account: &AccountConfig,
        status: Option<&AccountStatus>,
        state: AccountState,
        width: usize,
    ) -> Vec<(String, ThemeRole)> {
        let now = self.data.now;
        let wrap = |text: &str, role: ThemeRole| -> Vec<(String, ThemeRole)> {
            wrap_prose(text, width)
                .into_iter()
                .map(|line| (line, role))
                .collect()
        };

        if let Some(failure) = status.and_then(|s| s.last_probe_error.as_ref()) {
            let (summary, fix) = plain_account_error(
                &failure.message,
                Some(account.id.as_str()),
                failure.is_authentication(),
            );
            let msg = match fix {
                Some(hint) => format!("{summary}. Next: {hint}"),
                None => summary,
            };
            let role = if failure.is_authentication() {
                ThemeRole::Attention
            } else {
                ThemeRole::Failure
            };
            return wrap(&msg, role);
        }

        match state {
            AccountState::Cooling(_) => {
                if let Some(cd) =
                    status.and_then(|s| s.active_cooldown(&ModelBucket::default_bucket(), now))
                {
                    let reset = format_local_reset(cd.resets_at, now);
                    let msg = format!("{}. Selection skips this account until {reset}.", cd.reason);
                    return wrap(&msg, ThemeRole::Attention);
                }
                wrap(
                    "Cooldown active; selection skips this account until reset.",
                    ThemeRole::Attention,
                )
            }
            AccountState::Exhausted => wrap(
                "Active quota window is exhausted. Selection skips this account until reset.",
                ThemeRole::Failure,
            ),
            AccountState::Partial => wrap(
                "Default bucket is available; a model-specific bucket has an active cooldown.",
                ThemeRole::Attention,
            ),
            AccountState::Disabled => wrap(
                "Excluded from automatic routing. Press Space to enable.",
                ThemeRole::Supporting,
            ),
            AccountState::Unknown => wrap(
                "No saved quota reading yet. Press r to probe.",
                ThemeRole::Supporting,
            ),
            AccountState::AuthRequired => wrap(
                "Login required before this account can run. Press l to log in.",
                ThemeRole::Attention,
            ),
            AccountState::ProbeError => {
                wrap("Last probe failed. Press r to retry.", ThemeRole::Failure)
            }
            AccountState::Ready => {
                let is_stale = status.and_then(|s| s.last_probed_at).is_some_and(|at| {
                    now.signed_duration_since(at) >= TimeDelta::minutes(FRESH_WINDOW_MINUTES)
                });
                if is_stale {
                    wrap(
                        "Eligible for selection; cached quota reading is stale. Press r to refresh.",
                        ThemeRole::Attention,
                    )
                } else {
                    wrap("Eligible for automatic selection.", ThemeRole::Healthy)
                }
            }
        }
    }

    fn build_supporting_track(
        &self,
        selected: Option<&AccountConfig>,
        focused_row: Option<&ListRow<'_>>,
        preview_w: usize,
        tier: ShellTier,
    ) -> (String, Vec<Line<'static>>) {
        let Some(account) = selected else {
            return self.action_supporting_track(focused_row, preview_w);
        };
        let status = self.data.status(account);
        let acct_state = self.data.state_of(account);
        let mut lines = Vec::new();
        self.append_supporting_identity(&mut lines, account, status, tier);
        lines.push(group_gap());
        self.append_supporting_windows(&mut lines, account, status, preview_w, tier);
        lines.push(group_gap());
        lines.push(Line::styled(
            acct_state.label(),
            self.theme
                .role(ThemeRole::Heading)
                .add_modifier(Modifier::BOLD),
        ));
        for (cause_line, role) in self.account_cause_lines(account, status, acct_state, preview_w) {
            lines.push(Line::styled(cause_line, self.theme.role(role)));
        }
        lines.push(group_gap());
        self.append_profile_facts(&mut lines, account, None, preview_w, tier);
        self.append_supporting_footer_sections(&mut lines, account, preview_w, tier);
        (account.id.to_string(), lines)
    }

    fn action_supporting_track(
        &self,
        focused_row: Option<&ListRow<'_>>,
        preview_w: usize,
    ) -> (String, Vec<Line<'static>>) {
        let (heading, desc) = match focused_row {
            Some(ListRow::Action(ListAction::Filters)) => (
                "Filters and sort",
                "Filter by state or provider and choose list sort order.",
            ),
            Some(ListRow::Action(ListAction::Add)) => (
                "Add account",
                "Create a new isolated account profile and optionally log in.",
            ),
            Some(ListRow::Action(ListAction::Import)) => (
                "Import installed CLIs",
                "Scan installed provider logins and import selected accounts.",
            ),
            Some(ListRow::Action(ListAction::ClearFilters)) => (
                "Clear filters",
                "Reset active state and provider filters to show all accounts.",
            ),
            _ => ("Accounts", "Add an account or import existing CLI logins."),
        };
        let counts = account_counts_summary(self.data);
        let mut lines = Vec::new();
        for wrapped in wrap_prose(desc, preview_w) {
            lines.push(Line::styled(wrapped, self.theme.role(ThemeRole::Ink)));
        }
        if !counts.is_empty() {
            lines.push(group_gap());
            for wrapped in wrap_cells(&counts, preview_w) {
                lines.push(Line::styled(
                    wrapped,
                    self.theme.role(ThemeRole::Supporting),
                ));
            }
        }
        (heading.to_owned(), lines)
    }

    fn append_supporting_identity(
        &self,
        lines: &mut Vec<Line<'static>>,
        account: &AccountConfig,
        status: Option<&AccountStatus>,
        tier: ShellTier,
    ) {
        let now = self.data.now;
        let login = AccountStatus::login_label(status);
        let checked = if self.probed.is_some_and(|done| !done.contains(&account.id)) {
            format!(
                "Checking… · {}",
                format_age_short(status.and_then(|s| s.last_probed_at), now)
            )
        } else {
            status.and_then(|s| s.last_probed_at).map_or_else(
                || "Never checked".to_owned(),
                |at| format!("Checked {}", format_age_short(Some(at), now)),
            )
        };
        let active_sessions = status.map_or(0, |s| s.sessions.count());
        if tier == ShellTier::Laptop {
            lines.push(Line::styled(
                format!(
                    "{}  ·  {}  ·  Priority {}",
                    provider_display_name(account.provider),
                    account.label,
                    account.priority
                ),
                self.theme.role(ThemeRole::Ink),
            ));
            lines.push(Line::styled(
                format!("Login {login}  ·  {checked}  ·  {active_sessions} active"),
                self.theme.role(ThemeRole::Supporting),
            ));
        } else {
            lines.push(Line::styled(
                format!(
                    "{}    {}    Login {login}",
                    provider_display_name(account.provider),
                    account.label
                ),
                self.theme.role(ThemeRole::Ink),
            ));
            lines.push(Line::styled(
                format!(
                    "{checked}  ·  Priority {}  ·  {}  ·  {active_sessions} active sessions",
                    account.priority,
                    if account.enabled {
                        "Enabled"
                    } else {
                        "Disabled"
                    }
                ),
                self.theme.role(ThemeRole::Supporting),
            ));
        }
    }

    fn append_supporting_windows(
        &self,
        lines: &mut Vec<Line<'static>>,
        account: &AccountConfig,
        status: Option<&AccountStatus>,
        preview_w: usize,
        tier: ShellTier,
    ) {
        let now = self.data.now;
        let heading = if tier == ShellTier::Laptop {
            format!(
                "{:<22} {}",
                "Quota left",
                fit_cells("Resets (local)", preview_w.saturating_sub(23))
            )
        } else {
            format!(
                "{:<14} {:<20} {}",
                "Window",
                "Quota left",
                fit_cells("Resets (local)", preview_w.saturating_sub(36))
            )
        };
        let Some(st) = status.filter(|st| {
            !st.windows.is_empty()
                || st.key_budget.is_some()
                || !st.metrics.is_empty()
                || st.cooldowns.iter().any(|c| c.is_active(now))
        }) else {
            for item in summarize_buckets(status, now) {
                lines.push(Line::styled(item, self.theme.role(ThemeRole::Supporting)));
            }
            return;
        };
        lines.push(Line::styled(
            heading,
            self.theme
                .role(ThemeRole::Heading)
                .add_modifier(Modifier::BOLD),
        ));
        for win in &st.windows {
            lines.push(self.supporting_window_line(account, st, win, preview_w, tier));
        }
        if let Some(budget) = &st.key_budget {
            lines.push(Line::styled(
                budget.summary_line(st.last_probe_error.is_some()),
                self.theme.role(ThemeRole::Ink),
            ));
        }
        for metric in &st.metrics {
            let is_stale = st.last_probe_error.is_some() || metric.request_quota_expired_at(now);
            lines.push(Line::styled(
                metric.summary_line(is_stale),
                self.theme.role(ThemeRole::Ink),
            ));
        }
        for cd in st.cooldowns.iter().filter(|c| c.is_active(now)) {
            let rem = cd.remaining(now).map_or_else(String::new, span);
            let local = format_local_reset(cd.resets_at, now);
            lines.push(Line::styled(
                format!("Cooldown ({}): {} · {local} ({rem})", cd.bucket, cd.reason),
                self.theme.role(ThemeRole::Attention),
            ));
        }
    }

    fn supporting_window_line(
        &self,
        account: &AccountConfig,
        st: &AccountStatus,
        win: &QuotaWindow,
        preview_w: usize,
        tier: ShellTier,
    ) -> Line<'static> {
        let now = self.data.now;
        let name = window_short_label(account.provider, win);
        let reading =
            QuotaReading::from_window(win, st.last_probed_at, st.last_probe_error.is_some(), now);
        let quota_part = match reading {
            QuotaReading::Measured {
                remaining,
                freshness,
                ..
            } => {
                let track = quota_track(remaining.value());
                match freshness {
                    QuotaFreshness::Fresh => format!("{track} {remaining:>3} left"),
                    QuotaFreshness::Stale => format!("{track} ~{remaining} left"),
                    QuotaFreshness::ProbeFailed => format!("{track} {remaining} (stale)"),
                }
            }
            QuotaReading::ResetExpected => "Reset expected".to_owned(),
            QuotaReading::Unlimited => "Unlimited".to_owned(),
            QuotaReading::Unknown { .. } => "unknown".to_owned(),
        };
        let reset_part = match win.resets_at {
            Some(at) if at > now => {
                let local = format_local_reset(at, now);
                let with_cd = format!("{local} ({})", span(at.signed_duration_since(now)));
                let left_cols = if tier == ShellTier::Laptop { 22 } else { 35 };
                if left_cols + display_width(&with_cd) <= preview_w {
                    with_cd
                } else {
                    local
                }
            }
            Some(_) => "Reset expected".to_owned(),
            None => "--".to_owned(),
        };
        let line_str = if tier == ShellTier::Laptop {
            format!(
                "{:<5} {:<16} {reset_part}",
                fit_cells(&name, 5),
                fit_cells(&quota_part, 16)
            )
        } else {
            format!(
                "{:<14} {:<20} {reset_part}",
                fit_cells(&name, 14),
                fit_cells(&quota_part, 20)
            )
        };
        Line::styled(
            line_str,
            reading.style(win.is_exhausted_at(now), self.theme),
        )
    }

    fn append_supporting_footer_sections(
        &self,
        lines: &mut Vec<Line<'static>>,
        account: &AccountConfig,
        preview_w: usize,
        tier: ShellTier,
    ) {
        if self.state.show_telemetry || tier == ShellTier::FullScreen {
            lines.push(group_gap());
            let summary = self.telemetry.and_then(|map| map.get(&account.id));
            if summary.is_some() || self.state.show_telemetry {
                lines.extend(side_panel_lines(summary, self.theme));
            } else {
                lines.push(Line::styled(
                    "Session metrics",
                    self.theme
                        .role(ThemeRole::Heading)
                        .add_modifier(Modifier::BOLD),
                ));
                lines.push(Line::styled(
                    "No cached local session metrics yet (open Stats or press T).",
                    self.theme.role(ThemeRole::Supporting),
                ));
            }
        }

        if tier == ShellTier::FullScreen {
            lines.push(group_gap());
            lines.push(Line::styled(
                "Selection & routing",
                self.theme
                    .role(ThemeRole::Heading)
                    .add_modifier(Modifier::BOLD),
            ));
            let routing_note = format!(
                "Priority {} (lower runs first). Readings stay fresh for {FRESH_WINDOW_MINUTES}m; active sort is {}, filter is {}.",
                account.priority,
                self.state.sort.label(),
                self.state.filter.label()
            );
            for wrapped in wrap_prose(&routing_note, preview_w) {
                lines.push(Line::styled(
                    wrapped,
                    self.theme.role(ThemeRole::Supporting),
                ));
            }
        }

        let fleet = account_counts_summary(self.data);
        if !fleet.is_empty() && self.data.accounts.len() > 1 {
            lines.push(group_gap());
            lines.push(Line::styled(
                "Fleet",
                self.theme
                    .role(ThemeRole::Heading)
                    .add_modifier(Modifier::BOLD),
            ));
            for wrapped in wrap_cells(&fleet, preview_w) {
                lines.push(Line::styled(
                    wrapped,
                    self.theme.role(ThemeRole::Supporting),
                ));
            }
        }

        lines.push(group_gap());
        lines.push(Line::styled(
            "Scoped actions",
            self.theme
                .role(ThemeRole::Heading)
                .add_modifier(Modifier::BOLD),
        ));
        let action_rows: &[&str] = if tier == ShellTier::FullScreen {
            &[
                "Enter  Open account details & subviews   f      Filters and sort order",
                "o / e  Options or edit account           a / i  Add account / Import CLIs",
                "l / r  Log in or probe all accounts      s / p  Cycle sort / provider",
                "Space  Enable or disable in routing      / / ?  Menu search or Help",
            ]
        } else {
            &[
                "Enter  Open detail & subviews",
                "o / e  Options or edit metadata",
                "l / r  Log in or probe accounts",
                "Space  Enable or disable routing",
            ]
        };
        for action_row in action_rows {
            lines.push(Line::styled(
                fit_cells(action_row, preview_w),
                self.theme.role(ThemeRole::Supporting),
            ));
        }
    }

    fn render_filters(&self, frame: &mut Frame<'_>, area: Rect, draft: &FiltersDraft) {
        let Some(probe_regions) = ShellLayout::compute_responsive(
            area,
            BodyTracks::SingleColumn,
            SpanningBands::default(),
            FooterBehavior::Responsive { content_rows: 0 },
            false,
        ) else {
            let _ = render_backdrop(frame, self.theme);
            return;
        };

        let visible_count = self.state.visible(self.data).len();
        let total = self.data.accounts.len();
        let title_right = format!("{visible_count} of {total} shown");
        let options = FiltersDraft::options(self.state, self.data);
        let cursor = draft.cursor.min(options.len().saturating_sub(1));
        let verb = draft.selected_verb(self.state, self.data);
        let items =
            self.filter_option_items(&options, cursor, usize::from(probe_regions.primary.width));

        let content_rows =
            u16::try_from(items.iter().map(|i| i.lines.len()).sum::<usize>()).unwrap_or(u16::MAX);
        let spec = ResponsiveShellSpec {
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
            tracks: BodyTracks::SingleColumn,
            bands: SpanningBands::default(),
            footer: FooterBehavior::Responsive { content_rows },
        };
        let Some(regions) = render_responsive_shell(frame, area, &spec, self.theme) else {
            return;
        };

        let lines = window_list_items(&items, cursor, usize::from(regions.primary.height));
        frame.render_widget(Paragraph::new(lines), regions.primary);
    }

    fn filter_option_items(
        &self,
        options: &[FilterOption],
        cursor: usize,
        width: usize,
    ) -> Vec<RenderedItem> {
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
            let label = self.filter_option_label(*option);
            items.push(RenderedItem {
                lines: vec![action_line(self.theme, selected, &label, width)],
                selectable: true,
                row_index: Some(idx),
            });
        }
        items
    }

    fn filter_option_label(&self, option: FilterOption) -> String {
        match option {
            FilterOption::Sort(mode) => {
                if mode == self.state.sort {
                    format!("{} (current)", mode.label())
                } else {
                    mode.label().to_owned()
                }
            }
            FilterOption::State(mode) => {
                if mode == self.state.filter {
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
                let name = provider_short_name(kind);
                if self.state.provider_filter == Some(kind) {
                    format!("{name} (current)")
                } else {
                    name.to_owned()
                }
            }
            FilterOption::ClearFilters => "Clear filters".to_owned(),
        }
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
