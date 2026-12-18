//! Accounts comparison table and Filters and sort sheet.

use super::modes::{provider_display_name, provider_short_name};
use super::view::{AccountsFrame, fit_with_pad, format_prototype_reset};
use super::{AccountState, AccountsData, AccountsEffect, AccountsState, FilterMode, SortMode};
use crate::tui::quota::{
    QuotaFreshness, QuotaReading, health_style, metric_window_label, span, state_style,
};
use crate::tui::theme::ThemeRole;
use crate::tui::view::{
    AccountTableCols, BodyTracks, FooterBehavior, ResponsiveShellSpec, ShellHints, ShellLayout,
    ShellStatus, SpanningBands, UNSELECTED_PREFIX, action_line, action_prefix, display_width,
    fit_cells, fit_right, group_gap, plain_account_error, render_backdrop, render_clipped_lines,
    render_responsive_shell, thin_meter_spans,
};
use crate::tui::{QUOTA_CRITICAL_PERCENT, QUOTA_LOW_PERCENT};
use chrono::{DateTime, TimeDelta, Utc};
use crossterm::event::KeyCode;
use ratatui::Frame;
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::Paragraph;
use toly_core::{
    AccountConfig, AccountStatus, ModelBucket, ProviderKind, QuotaWindow, WindowPeriod,
};

fn window_row_from_reading(label: String, reading: QuotaReading, reset: String) -> WindowRowData {
    match reading {
        QuotaReading::Measured {
            remaining,
            freshness,
            ..
        } => WindowRowData {
            label,
            percent: Some(remaining.value()),
            stale: !matches!(freshness, QuotaFreshness::Fresh),
            fallback_text: String::new(),
            fallback_role: ThemeRole::Ink,
            reset,
        },
        QuotaReading::ResetExpected => WindowRowData {
            label,
            percent: None,
            stale: false,
            fallback_text: "Reset expected".to_owned(),
            fallback_role: ThemeRole::Attention,
            reset: "Reset expected".to_owned(),
        },
        QuotaReading::Unlimited => WindowRowData {
            label,
            percent: None,
            stale: false,
            fallback_text: "Unlimited".to_owned(),
            fallback_role: ThemeRole::Healthy,
            reset,
        },
        QuotaReading::Unknown { .. } => WindowRowData {
            label,
            percent: None,
            stale: false,
            fallback_text: "Unknown".to_owned(),
            fallback_role: ThemeRole::Supporting,
            reset,
        },
    }
}

fn empty_account_window_row(
    acct_state: AccountState,
    default_cd_reset: Option<DateTime<Utc>>,
    now: DateTime<Utc>,
) -> WindowRowData {
    let (fallback_text, fallback_role, reset) = match acct_state {
        AccountState::Cooling(_) => (
            "Unknown".to_owned(),
            ThemeRole::Supporting,
            default_cd_reset.map_or_else(
                || "Unknown".to_owned(),
                |at| format_prototype_reset(at, now),
            ),
        ),
        AccountState::AuthRequired => (
            "Login required".to_owned(),
            ThemeRole::Attention,
            "Unknown".to_owned(),
        ),
        AccountState::Disabled => (
            "Disabled".to_owned(),
            ThemeRole::Supporting,
            "Unknown".to_owned(),
        ),
        _ => (
            "Unknown".to_owned(),
            ThemeRole::Supporting,
            "Unknown".to_owned(),
        ),
    };
    WindowRowData {
        label: "—".to_owned(),
        percent: None,
        stale: false,
        fallback_text,
        fallback_role,
        reset,
    }
}

/// Non-account action rows shown only in empty or filtered-empty states.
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

struct WindowRowData {
    label: String,
    percent: Option<u8>,
    stale: bool,
    fallback_text: String,
    fallback_role: ThemeRole,
    reset: String,
}

/// Formats a quota window label per prototype rules (`5h`, `Week`, `Gemini 5h`, `Claude+GPT week`).
pub(super) fn prototype_window_label(
    provider: ProviderKind,
    window: &QuotaWindow,
    roomy: bool,
) -> String {
    let default_bucket = ModelBucket::default_bucket();
    let label = if window.bucket == default_bucket {
        match window.period() {
            Some(WindowPeriod::FiveHours) => "5h".to_owned(),
            Some(WindowPeriod::Week) => "Week".to_owned(),
            Some(WindowPeriod::Month) => "Month".to_owned(),
            None => window.window_name.clone(),
        }
    } else {
        let bucket = if provider == ProviderKind::Agy && window.bucket.as_str() == "claude" {
            "Claude+GPT".to_owned()
        } else {
            capitalize_first(window.bucket.as_str())
        };
        let period = match window.period() {
            Some(WindowPeriod::FiveHours) => "5h",
            Some(WindowPeriod::Week) => "week",
            Some(WindowPeriod::Month) => "month",
            None => window.window_name.as_str(),
        };
        format!("{bucket} {period}")
    };
    if roomy {
        label
    } else {
        label.replace(" week", " wk")
    }
}

fn fit_window_label(label: &str, max_width: usize) -> String {
    if display_width(label) <= max_width {
        return label.to_owned();
    }
    if let Some((bucket, raw_period)) = label.rsplit_once(' ') {
        let period = if raw_period == "week" {
            "wk"
        } else {
            raw_period
        };
        let compact = format!("{bucket} {period}");
        if display_width(&compact) <= max_width {
            return compact;
        }
        let period_w = display_width(period);
        if max_width > period_w + 2 {
            let bucket_w = max_width - period_w - 1;
            return format!("{} {period}", fit_cells(bucket, bucket_w));
        }
    }
    fit_cells(label, max_width)
}

fn capitalize_first(text: &str) -> String {
    let mut chars = text.chars();
    match chars.next() {
        Some(first) => format!("{}{}", first.to_uppercase(), chars.as_str()),
        None => String::new(),
    }
}

const fn meter_role_for_percent(pct: u8, stale: bool) -> ThemeRole {
    if stale {
        ThemeRole::Supporting
    } else if pct < QUOTA_CRITICAL_PERCENT {
        ThemeRole::Failure
    } else if pct < QUOTA_LOW_PERCENT {
        ThemeRole::Attention
    } else {
        ThemeRole::Healthy
    }
}

fn compact_age_label(
    probed: Option<&std::collections::HashSet<toly_core::AccountId>>,
    account: &AccountConfig,
    status: Option<&AccountStatus>,
    now: DateTime<Utc>,
) -> String {
    if probed.is_some_and(|done| !done.contains(&account.id)) {
        return "Checking".to_owned();
    }
    match status.and_then(|s| s.last_probed_at) {
        Some(at) => format!(
            "{} ago",
            span(now.signed_duration_since(at).max(TimeDelta::zero()))
        ),
        None => "never".to_owned(),
    }
}

fn short_age_cell(
    probed: Option<&std::collections::HashSet<toly_core::AccountId>>,
    account: &AccountConfig,
    status: Option<&AccountStatus>,
    now: DateTime<Utc>,
) -> String {
    if probed.is_some_and(|done| !done.contains(&account.id)) {
        return "Checking".to_owned();
    }
    match status.and_then(|s| s.last_probed_at) {
        Some(at) => span(now.signed_duration_since(at).max(TimeDelta::zero())),
        None => "Never".to_owned(),
    }
}

impl AccountsFrame<'_> {
    /// Renders either the Filters and sort sheet or the Accounts comparison table.
    pub(super) fn render_list(&self, frame: &mut Frame<'_>, area: Rect) {
        if let Some(draft) = &self.state.filters {
            self.render_filters(frame, area, draft);
            return;
        }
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

        let visible = self.state.visible(self.data);
        self.state.record_order(&visible);
        let selected_row = self.state.resolve_list_row_index(self.data, &visible);
        let rows = AccountsState::list_rows(self.data, &visible);
        let selected_account = match rows.get(selected_row) {
            Some(ListRow::Account(account)) => Some(*account),
            _ => None,
        };
        let selected_action = self.state.list_selected_verb(self.data, &visible);
        let status = self.list_status(selected_account);

        let primary_w = usize::from(probe_regions.primary.width);
        let has_table_header = !visible.is_empty();
        let list_avail = usize::from(
            probe_regions
                .primary
                .height
                .saturating_sub(if has_table_header { 2 } else { 0 }),
        );
        let items = self.build_table_items(&rows, selected_row, primary_w, list_avail);
        let body_rows: usize =
            usize::from(has_table_header) * 2 + items.iter().map(|i| i.lines.len()).sum::<usize>();
        let content_rows = u16::try_from(body_rows).unwrap_or(u16::MAX);

        let spec = ResponsiveShellSpec {
            title: "Toly / Accounts",
            title_right: None,
            context: "",
            selected_action: Some(selected_action),
            hints: ShellHints {
                esc_label: Some("Back"),
                menu: true,
                help: true,
                secondary: &[("f", "Filters"), ("a", "Add")],
                override_mode: None,
            },
            status: status.as_ref().map(|(text, role)| ShellStatus {
                text: text.as_str(),
                role: *role,
            }),
            tracks: BodyTracks::SingleColumn,
            bands: SpanningBands::default(),
            footer: FooterBehavior::Responsive { content_rows },
        };
        let Some(regions) = render_responsive_shell(frame, area, &spec, self.theme) else {
            return;
        };

        if has_table_header && regions.primary.height >= 2 {
            let [header_rect, _gap, list_rect] = Layout::vertical([
                Constraint::Length(1),
                Constraint::Length(1),
                Constraint::Fill(1),
            ])
            .areas(regions.primary);
            let header_line = self.table_header_line(usize::from(header_rect.width));
            render_clipped_lines(frame, header_rect, &[header_line]);

            let rendered_lines =
                window_list_items(&items, selected_row, usize::from(list_rect.height));
            frame.render_widget(Paragraph::new(rendered_lines), list_rect);
        } else {
            let rendered_lines =
                window_list_items(&items, selected_row, usize::from(regions.primary.height));
            frame.render_widget(Paragraph::new(rendered_lines), regions.primary);
        }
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

    fn table_header_line(&self, width: usize) -> Line<'static> {
        let cols = AccountTableCols::compute(u16::try_from(width).unwrap_or(u16::MAX));
        let gap_str = " ".repeat(cols.agent.0.saturating_sub(cols.account.0 + cols.account.1));
        let mut text = format!(
            "{UNSELECTED_PREFIX}{}{gap_str}{}{gap_str}{}{gap_str}{}{gap_str}{}",
            fit_with_pad("Account", cols.account.1),
            fit_with_pad("Agent", cols.agent.1),
            fit_with_pad("State", cols.state.1),
            fit_with_pad("Window", cols.window.1),
            fit_with_pad("Quota left", cols.quota.1),
        );
        if let Some((_, rw)) = cols.reset {
            text.push_str(&gap_str);
            if cols.age.is_none() {
                text.push_str(&fit_right("Reset", rw));
            } else {
                text.push_str(&fit_with_pad("Reset", rw));
            }
        }
        if let Some((_, aw)) = cols.age {
            text.push_str(&gap_str);
            text.push_str(&fit_right("Age", aw));
        }
        Line::styled(text, self.theme.role(ThemeRole::Supporting))
    }

    fn build_table_items(
        &self,
        rows: &[ListRow<'_>],
        selected_row: usize,
        width: usize,
        list_avail: usize,
    ) -> Vec<RenderedItem> {
        let mut items = Vec::new();
        self.append_empty_notice(&mut items);

        let mut account_items: Vec<RenderedItem> = Vec::with_capacity(rows.len());
        let mut content_lines = 0usize;
        let mut account_count = 0usize;
        for (idx, row) in rows.iter().enumerate() {
            let selected = idx == selected_row;
            match row {
                ListRow::Account(account) => {
                    let lines = self.account_table_lines(account, selected, width);
                    content_lines += lines.len();
                    account_count += 1;
                    account_items.push(RenderedItem {
                        lines,
                        selectable: true,
                        row_index: Some(idx),
                    });
                }
                ListRow::Action(action) => {
                    let mut tmp = Vec::new();
                    self.append_action_row(&mut tmp, *action, idx, selected, width);
                    content_lines += tmp.iter().map(|i| i.lines.len()).sum::<usize>();
                    account_items.extend(tmp);
                }
            }
        }

        let gap_between = if account_count <= 1 {
            0
        } else if content_lines + (account_count - 1) * 2 <= list_avail {
            2
        } else if content_lines + (account_count - 1) <= list_avail {
            1
        } else {
            usize::from(content_lines > list_avail)
        };

        let total_items = account_items.len();
        for (pos, item) in account_items.into_iter().enumerate() {
            let is_acct = item.row_index.is_some();
            items.push(item);
            if is_acct && pos + 1 < total_items {
                for _ in 0..gap_between {
                    items.push(RenderedItem {
                        lines: vec![group_gap()],
                        selectable: false,
                        row_index: None,
                    });
                }
            }
        }
        items
    }

    fn account_window_rows(
        &self,
        account: &AccountConfig,
        status: Option<&AccountStatus>,
        acct_state: AccountState,
        roomy: bool,
    ) -> Vec<WindowRowData> {
        let now = self.data.now;
        let default_bucket = ModelBucket::default_bucket();
        let default_cd = status.and_then(|st| st.active_cooldown(&default_bucket, now));
        let mut out = Vec::new();

        if let Some(st) = status {
            self.push_status_window_rows(&mut out, account, st, roomy);
        }

        if out.is_empty() {
            out.push(empty_account_window_row(
                acct_state,
                default_cd.map(|c| c.resets_at),
                now,
            ));
        }
        out
    }

    fn push_status_window_rows(
        &self,
        out: &mut Vec<WindowRowData>,
        account: &AccountConfig,
        st: &AccountStatus,
        roomy: bool,
    ) {
        let now = self.data.now;
        let default_bucket = ModelBucket::default_bucket();
        let default_cd = st.active_cooldown(&default_bucket, now);
        let mut windows: Vec<&QuotaWindow> = st
            .windows
            .iter()
            .filter(|w| {
                !w.is_auth_marker()
                    && (w.remaining.is_some()
                        || w.is_unlimited()
                        || w.has_reset_at(now)
                        || w.resets_at.is_some())
            })
            .collect();
        windows.sort_by_key(|w| {
            let is_non_default = w.bucket != default_bucket;
            let period_rank = match w.period() {
                Some(WindowPeriod::FiveHours) => 0u8,
                Some(WindowPeriod::Week) => 1,
                Some(WindowPeriod::Month) => 2,
                None => 3,
            };
            (is_non_default, period_rank)
        });

        for (idx, win) in windows.iter().enumerate() {
            let reset_at = win.resets_at.or_else(|| {
                (idx == 0)
                    .then_some(default_cd)
                    .flatten()
                    .map(|c| c.resets_at)
            });
            let label = prototype_window_label(account.provider, win, roomy);
            let reading = QuotaReading::from_window(
                win,
                st.last_probed_at,
                st.last_probe_error.is_some(),
                now,
            );
            let reset = reset_at.map_or_else(
                || "Unknown".to_owned(),
                |at| format_prototype_reset(at, now),
            );
            out.push(window_row_from_reading(label, reading, reset));
        }

        if let Some(budget) = &st.key_budget {
            out.push(WindowRowData {
                label: "Budget".to_owned(),
                percent: None,
                stale: st.last_probe_error.is_some(),
                fallback_text: format!("${}", budget.remaining_usd),
                fallback_role: ThemeRole::Healthy,
                reset: "Unknown".to_owned(),
            });
        }
        for metric in &st.metrics {
            let is_stale = st.last_probe_error.is_some() || metric.request_quota_expired_at(now);
            out.push(WindowRowData {
                label: metric_window_label(metric, roomy).to_owned(),
                percent: None,
                stale: is_stale,
                fallback_text: metric.compact_label(is_stale),
                fallback_role: if is_stale {
                    ThemeRole::Attention
                } else {
                    ThemeRole::Ink
                },
                reset: "Unknown".to_owned(),
            });
        }
        for cd in st.cooldowns.iter().filter(|c| c.is_active(now)) {
            let covered = windows
                .iter()
                .any(|w| w.bucket == cd.bucket && w.resets_at.is_some());
            if !covered && cd.bucket != default_bucket {
                let label =
                    if account.provider == ProviderKind::Agy && cd.bucket.as_str() == "claude" {
                        "Claude+GPT".to_owned()
                    } else {
                        capitalize_first(cd.bucket.as_str())
                    };
                out.push(WindowRowData {
                    label,
                    percent: None,
                    stale: false,
                    fallback_text: "Cooldown".to_owned(),
                    fallback_role: ThemeRole::Attention,
                    reset: format_prototype_reset(cd.resets_at, now),
                });
            }
        }
    }

    fn quota_cell_spans(
        &self,
        row: &WindowRowData,
        cols: &AccountTableCols,
        selected: bool,
    ) -> Vec<Span<'static>> {
        let quota_w = cols.quota.1;
        let is_rightmost = cols.reset.is_none();
        if let Some(pct) = row.percent {
            let prefix = if row.stale { "~" } else { "" };
            let pct_text = format!("{prefix}{pct}%");
            let suffix_w = quota_w.saturating_sub(cols.meter_w);
            let pct_padded = if is_rightmost {
                format!("{pct_text:>suffix_w$}")
            } else {
                let right5 = format!("{pct_text:>5}");
                format!(" {right5:<rem$}", rem = suffix_w.saturating_sub(1))
            };
            let fill_role = meter_role_for_percent(pct, row.stale);
            let mut spans = thin_meter_spans(
                cols.meter_w,
                pct,
                fill_role,
                ThemeRole::Supporting,
                selected,
                self.theme,
            );
            let text_style = if selected {
                self.theme.role(ThemeRole::Selection)
            } else {
                self.theme.role(ThemeRole::Ink)
            };
            spans.push(Span::styled(pct_padded, text_style));
            spans
        } else {
            let style = if selected {
                self.theme.role(ThemeRole::Selection)
            } else {
                self.theme.role(row.fallback_role)
            };
            let cell = if is_rightmost {
                fit_right(&row.fallback_text, quota_w)
            } else {
                fit_with_pad(&row.fallback_text, quota_w)
            };
            vec![Span::styled(cell, style)]
        }
    }

    fn account_table_lines(
        &self,
        account: &AccountConfig,
        selected: bool,
        width: usize,
    ) -> Vec<Line<'static>> {
        let cols = AccountTableCols::compute(u16::try_from(width).unwrap_or(u16::MAX));
        let roomy = cols.reset.is_some();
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
        let win_rows = self.account_window_rows(account, status, acct_state, !cols.compact_labels);
        let first_reset = win_rows
            .first()
            .map_or_else(|| "Unknown".to_owned(), |r| r.reset.clone());

        let mut lines = Vec::with_capacity(win_rows.len() + usize::from(!roomy));
        let age_text = short_age_cell(self.probed, account, status, self.data.now);

        for (sub_idx, wrow) in win_rows.into_iter().enumerate() {
            lines.push(self.format_table_row(
                account,
                acct_state,
                state_style_resolved,
                &wrow,
                &cols,
                &age_text,
                selected,
                sub_idx == 0,
            ));
        }

        if !roomy {
            let checked = compact_age_label(self.probed, account, status, self.data.now);
            let meta = if status.is_some_and(|s| !s.windows.is_empty() || !s.cooldowns.is_empty()) {
                format!("Checked {checked}    Next reset {first_reset}")
            } else {
                format!("Checked {checked}")
            };
            lines.push(Line::styled(
                format!(
                    "{UNSELECTED_PREFIX}{}",
                    fit_cells(&meta, width.saturating_sub(2))
                ),
                self.theme.role(ThemeRole::Supporting),
            ));
        }

        lines
    }

    #[expect(clippy::too_many_arguments)]
    fn format_table_row(
        &self,
        account: &AccountConfig,
        acct_state: AccountState,
        state_style_resolved: Style,
        wrow: &WindowRowData,
        cols: &AccountTableCols,
        age_text: &str,
        selected: bool,
        first: bool,
    ) -> Line<'static> {
        let row_sel = selected && first;
        let base_style = if row_sel {
            self.theme.role(ThemeRole::Selection)
        } else {
            self.theme.role(ThemeRole::Ink)
        };
        let muted_style = if row_sel {
            self.theme.role(ThemeRole::Selection)
        } else {
            self.theme.role(ThemeRole::Supporting)
        };
        let gap_str = " ".repeat(cols.agent.0.saturating_sub(cols.account.0 + cols.account.1));

        let mut spans: Vec<Span<'static>> = Vec::new();
        if first {
            let st_style = if row_sel {
                self.theme.role(ThemeRole::Selection)
            } else {
                state_style_resolved
            };
            spans.push(Span::styled(action_prefix(selected), base_style));
            spans.push(Span::styled(
                fit_with_pad(account.id.as_str(), cols.account.1),
                base_style,
            ));
            spans.push(Span::styled(gap_str.clone(), base_style));
            spans.push(Span::styled(
                fit_with_pad(provider_display_name(account.provider), cols.agent.1),
                base_style,
            ));
            spans.push(Span::styled(gap_str.clone(), base_style));
            spans.push(Span::styled(
                fit_with_pad(&acct_state.marked_label(), cols.state.1),
                st_style,
            ));
        } else {
            spans.push(Span::styled(
                format!(
                    "{UNSELECTED_PREFIX}{}{gap_str}{}{gap_str}{}",
                    " ".repeat(cols.account.1),
                    " ".repeat(cols.agent.1),
                    " ".repeat(cols.state.1)
                ),
                Style::default(),
            ));
        }
        spans.push(Span::styled(gap_str.clone(), base_style));
        spans.push(Span::styled(
            fit_with_pad(&fit_window_label(&wrow.label, cols.window.1), cols.window.1),
            muted_style,
        ));
        spans.push(Span::styled(gap_str.clone(), base_style));
        spans.extend(self.quota_cell_spans(wrow, cols, row_sel));

        if let Some((_, rw)) = cols.reset {
            spans.push(Span::styled(gap_str.clone(), base_style));
            if let Some((_, aw)) = cols.age {
                spans.push(Span::styled(fit_with_pad(&wrow.reset, rw), muted_style));
                spans.push(Span::styled(gap_str, base_style));
                let age_cell = if first { age_text } else { "" };
                spans.push(Span::styled(fit_right(age_cell, aw), muted_style));
            } else {
                spans.push(Span::styled(fit_right(&wrow.reset, rw), muted_style));
            }
        }
        Line::from(spans)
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
        if data.accounts.is_empty() {
            return vec![
                ListRow::Action(ListAction::Add),
                ListRow::Action(ListAction::Import),
            ];
        }
        if visible.is_empty() {
            return vec![ListRow::Action(ListAction::ClearFilters)];
        }
        visible.iter().copied().map(ListRow::Account).collect()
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

#[cfg(test)]
mod window_label_tests {
    use super::{fit_window_label, prototype_window_label};
    use toly_core::{ModelBucket, ProviderKind, QuotaWindow};

    #[test]
    fn fit_window_label_preserves_period_suffix_when_narrow() {
        assert_eq!(fit_window_label("Claude+GPT 5h", 15), "Claude+GPT 5h");
        assert_eq!(fit_window_label("Claude+GPT week", 15), "Claude+GPT week");
        assert_eq!(fit_window_label("Claude+GPT week", 13), "Claude+GPT wk");
        assert_eq!(fit_window_label("Claude+GPT 5h", 12), "Claude+G… 5h");
        assert_eq!(fit_window_label("Claude+GPT week", 12), "Claude+G… wk");
        assert_ne!(
            fit_window_label("Claude+GPT 5h", 12),
            fit_window_label("Claude+GPT week", 12)
        );
    }

    #[test]
    fn prototype_window_label_formats_43200m_as_month() {
        let win = QuotaWindow {
            window_name: "43200m".to_owned(),
            bucket: ModelBucket::default_bucket(),
            remaining: None,
            resets_at: None,
            remaining_hundredths: None,
        };
        assert_eq!(
            prototype_window_label(ProviderKind::Codex, &win, true),
            "Month"
        );
        assert_eq!(
            prototype_window_label(ProviderKind::Codex, &win, false),
            "Month"
        );
    }
}
