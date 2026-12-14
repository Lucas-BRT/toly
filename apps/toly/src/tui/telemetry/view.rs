//! Rendering the Usage screen (tab 4) via the common shell and the compact
//! telemetry side panel for Account details.

use super::{ControlChoice, CostKind, PreparedOverview, TelemetryState, UsageView};
use crate::tui::theme::{Theme, ThemeRole};
use crate::tui::view::{
    ShellHints, ShellSpec, ShellSplit, ShellStatus, action_line, action_prefix, display_width,
    fit_cells, group_gap, render_keys, render_passive_preview, render_shell, scroll_offset,
    wrap_cells,
};
use chrono::{DateTime, Utc};
use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::Paragraph;
use toly_core::{
    AccountStatus, AccountTelemetrySummary, ContextOccupancy, ModelBucket, StatusLookup, TokenUsage,
};
use toly_providers::SessionState;
use toly_store::{TelemetryGroupBy, TelemetryGroupStats};

/// Thousands threshold for compact `k` token formatting.
const KILO: u64 = 1_000;
/// Millions threshold for compact `M` token formatting.
const MEGA: u64 = 1_000_000;
/// Left column width for the two summary metric rows.
const METRIC_LEFT_COL_WIDTH: usize = 33;
/// Minimum separator width between left and right summary metrics.
const METRIC_COL_GAP: usize = 3;
/// Maximum number of recent daily spend values shown on the overview trend line.
const MAX_OVERVIEW_TREND_DAYS: usize = 10;
/// Maximum number of daily spend rows shown in the wide passive preview.
const MAX_PREVIEW_DAYS: usize = 5;
/// Maximum number of recent sessions shown in the wide passive preview.
const MAX_PREVIEW_SESSIONS: usize = 4;
/// Seconds per minute for human-readable age formatting.
const SECONDS_PER_MINUTE: i64 = 60;
/// Seconds per hour for human-readable age formatting.
const SECONDS_PER_HOUR: i64 = 3_600;
/// Width of the key column in overview grouped rows.
const GROUP_KEY_MIN_WIDTH: usize = 14;
const GROUP_KEY_MAX_WIDTH: usize = 28;
/// Fixed width consumed by numeric columns (`tok`, `spend`, `hit`, spacing) in grouped rows.
const GROUP_FIXED_COLS_WIDTH: usize = 34;

/// Key hints shown in the Usage help overlay.
const KEYS: &[(&str, &str)] = &[
    ("Enter", "open row details, or apply control choice"),
    ("f", "open period, grouping, and account scope controls"),
    ("p / g", "cycle period / cycle grouping"),
    ("r", "refresh local telemetry"),
    ("↑↓ / j k", "move selection or scroll details"),
    ("PgUp / PgDn", "page through list or details"),
    ("Home / End", "jump to first or last row"),
    ("Esc", "close controls/details or go back"),
    (
        "1-6",
        "jump to Launch, Accounts, Sessions, Usage, Settings, Doctor",
    ),
    ("/", "open Menu search"),
    ("?", "toggle this help"),
    ("q / Ctrl+C", "quit"),
];

const OVERVIEW_ROW_SECONDARY_HINTS: &[(&str, &str)] = &[("f", "Period/group"), ("r", "Refresh")];
const OVERVIEW_CTRL_SECONDARY_HINTS: &[(&str, &str)] = &[("r", "Refresh")];
const DETAIL_SECONDARY_HINTS: &[(&str, &str)] = &[("Up/Down", "Scroll"), ("r", "Refresh")];
const CONTROLS_OVERRIDE_HINTS: &[(&str, &str)] =
    &[("Up/Down", "Choose"), ("Enter", "Apply"), ("Esc", "Cancel")];
const HELP_OVERRIDE_HINTS: &[(&str, &str)] = &[("Esc/?", "Close"), ("q", "Close")];

/// Formats a token count concisely (`950`, `14.2k`, `1.8M`) using integer math.
#[must_use]
pub(in crate::tui) fn compact_tokens(tokens: u64) -> String {
    if tokens >= MEGA {
        let whole = tokens / MEGA;
        let tenth = (tokens % MEGA) / (MEGA / 10);
        format!("{whole}.{tenth}M")
    } else if tokens >= KILO {
        let whole = tokens / KILO;
        let tenth = (tokens % KILO) / (KILO / 10);
        format!("{whole}.{tenth}k")
    } else {
        tokens.to_string()
    }
}

/// Formats cache hit ratio as `72%`, `0%`, or `unknown` when input tokens are absent.
#[must_use]
pub(in crate::tui) fn format_hit(usage: &TokenUsage) -> String {
    usage
        .cache_hit_percent()
        .map_or_else(|| "unknown".to_owned(), |pct| format!("{pct:.0}%"))
}

/// Formats latest context occupancy as `60k/475k (13%)`, `60k`, or `unknown`.
#[must_use]
pub(in crate::tui) fn format_context(ctx: Option<ContextOccupancy>) -> String {
    let Some(ctx) = ctx else {
        return "unknown".to_owned();
    };
    let used = compact_tokens(ctx.context_tokens);
    match (ctx.context_window, ctx.percent()) {
        (Some(win), Some(pct)) => format!("{used}/{} ({pct}%)", compact_tokens(win)),
        (Some(win), None) => format!("{used}/{}", compact_tokens(win)),
        _ => used,
    }
}

/// Builds compact lines for the optional side-by-side telemetry panel inside Account details.
#[must_use]
pub(in crate::tui) fn side_panel_lines(
    summary: Option<&AccountTelemetrySummary>,
    theme: &Theme,
) -> Vec<Line<'static>> {
    let Some(summary) = summary else {
        return vec![Line::styled(
            "No local telemetry recorded yet.",
            theme.role(ThemeRole::Supporting),
        )];
    };
    if summary.turns == 0 {
        return vec![
            Line::styled(
                "No recorded turns in local logs",
                theme.role(ThemeRole::Supporting),
            ),
            Line::styled(
                "Open 4 Usage for full history",
                theme.role(ThemeRole::Supporting),
            ),
        ];
    }
    let hit = format_hit(&summary.usage);
    let hit_style = hit_style(&summary.usage, theme);
    let mut lines = vec![
        Line::from(vec![
            Span::raw(format!("turns {}  cache ", summary.turns)),
            Span::styled(hit, hit_style),
        ]),
        Line::raw(format!(
            "read {}  new {}  wr {}",
            compact_tokens(summary.usage.cache_read),
            compact_tokens(summary.usage.uncached_input),
            compact_tokens(summary.usage.cache_write_total()),
        )),
        Line::raw(format!(
            "out {}  ctx {}",
            compact_tokens(summary.usage.output),
            format_context(summary.latest_context),
        )),
    ];
    let mut extras = Vec::new();
    if let Some(ttft) = summary.avg_ttft_ms {
        extras.push(format!("ttft {ttft}ms"));
    }
    if let Some(cost) = summary.reported_cost_usd {
        extras.push(format!("reported ${cost:.3}"));
    }
    if !extras.is_empty() {
        lines.push(Line::styled(
            extras.join("  "),
            theme.role(ThemeRole::Supporting),
        ));
    }
    lines
}

fn hit_style(usage: &TokenUsage, theme: &Theme) -> Style {
    match usage.cache_hit_percent() {
        Some(pct) if pct >= 70.0 => theme.role(ThemeRole::Healthy),
        Some(pct) if pct >= 40.0 => theme.role(ThemeRole::Action),
        Some(_) => theme.role(ThemeRole::Attention),
        None => theme.role(ThemeRole::Supporting),
    }
}

fn format_age_short(secs: i64) -> String {
    if secs < SECONDS_PER_MINUTE {
        format!("{secs}s")
    } else if secs < SECONDS_PER_HOUR {
        format!("{}m", secs / SECONDS_PER_MINUTE)
    } else {
        format!("{}h", secs / SECONDS_PER_HOUR)
    }
}

fn format_group_label(group_by: TelemetryGroupBy) -> String {
    format!("By {}", group_by.as_str())
}

fn format_spend_compact(stats: &TelemetryGroupStats) -> String {
    match CostKind::from_stats(stats) {
        CostKind::Reported(usd) => format!("${usd:.2}"),
        CostKind::Estimate(usd) => format!("~${usd:.2}"),
        CostKind::Unavailable => "unavail".to_owned(),
    }
}

fn format_spend_detail(stats: &TelemetryGroupStats) -> String {
    match CostKind::from_stats(stats) {
        CostKind::Reported(usd) => format!("Spend (reported): ${usd:.2}"),
        CostKind::Estimate(usd) => format!("Spend (API-price estimate): ${usd:.2}"),
        CostKind::Unavailable => "Spend: unavailable".to_owned(),
    }
}

/// Everything one frame of the Usage screen is drawn from.
pub(in crate::tui) struct TelemetryFrame<'a> {
    pub(in crate::tui) state: &'a TelemetryState,
    pub(in crate::tui) statuses: &'a [AccountStatus],
    pub(in crate::tui) now: DateTime<Utc>,
    pub(in crate::tui) theme: &'a Theme,
}

struct FrameChrome<'a> {
    title: String,
    title_right: Option<&'a str>,
    context: String,
    selected_action: Option<&'a str>,
    hints: ShellHints<'a>,
    split: ShellSplit,
}

impl TelemetryFrame<'_> {
    pub(in crate::tui) fn render(&self, frame: &mut Frame<'_>, area: Rect) {
        let overview = self.state.prepared_overview(self.now);
        let status_owned = self.build_status(&overview);
        let status = status_owned
            .as_ref()
            .map(|(text, role)| ShellStatus { text, role: *role });
        let chrome = self.build_chrome(&overview);

        let spec = ShellSpec {
            title: &chrome.title,
            title_right: chrome.title_right,
            context: &chrome.context,
            selected_action: chrome.selected_action,
            hints: chrome.hints,
            status,
            split: chrome.split,
        };

        let Some(regions) = render_shell(frame, area, &spec, self.theme) else {
            return;
        };

        match &self.state.view {
            UsageView::Overview => {
                self.render_overview(frame, regions.primary, &overview);
                if let Some(preview) = regions.preview {
                    self.render_wide_preview(frame, preview, &overview);
                }
            }
            UsageView::Controls { cursor, .. } => {
                self.render_controls(frame, regions.primary, *cursor);
            }
            UsageView::Detail { key, scroll } => {
                self.render_detail(frame, regions.primary, key, *scroll, &overview);
            }
        }

        if self.state.help {
            render_keys(frame, area, KEYS, self.theme);
        }
    }

    fn build_chrome(&self, overview: &PreparedOverview) -> FrameChrome<'_> {
        match &self.state.view {
            UsageView::Overview => {
                let on_controls_row = self.state.selected_row >= overview.report.groups.len();
                let (selected_action, secondary) = if on_controls_row {
                    (Some("Period/group"), OVERVIEW_CTRL_SECONDARY_HINTS)
                } else {
                    (Some("Details"), OVERVIEW_ROW_SECONDARY_HINTS)
                };
                FrameChrome {
                    title: "Toly / Usage".to_owned(),
                    title_right: self.state.refreshing.then_some("Refreshing…"),
                    context: self.build_context(),
                    selected_action,
                    hints: ShellHints {
                        esc_label: Some("Back"),
                        menu: true,
                        help: true,
                        secondary,
                        override_mode: self.state.help.then_some(HELP_OVERRIDE_HINTS),
                    },
                    split: ShellSplit::PassivePreview,
                }
            }
            UsageView::Controls { .. } => {
                let mut scope_text = String::new();
                if let Some(acc) = &self.state.scoped_account {
                    scope_text = format!("  ·  Account {acc}");
                }
                let context = format!(
                    "Current: {}  ·  {}{scope_text}",
                    self.state.period.context_label(),
                    format_group_label(self.state.group_by),
                );
                FrameChrome {
                    title: "Toly / Usage / Period and grouping".to_owned(),
                    title_right: None,
                    context,
                    selected_action: None,
                    hints: ShellHints {
                        esc_label: Some("Cancel"),
                        menu: false,
                        help: false,
                        secondary: &[],
                        override_mode: Some(if self.state.help {
                            HELP_OVERRIDE_HINTS
                        } else {
                            CONTROLS_OVERRIDE_HINTS
                        }),
                    },
                    split: ShellSplit::SingleColumn,
                }
            }
            UsageView::Detail { key, .. } => FrameChrome {
                title: format!("Toly / Usage / {key}"),
                title_right: self.state.refreshing.then_some("Refreshing…"),
                context: self.build_context(),
                selected_action: None,
                hints: ShellHints {
                    esc_label: Some("Back"),
                    menu: true,
                    help: true,
                    secondary: DETAIL_SECONDARY_HINTS,
                    override_mode: self.state.help.then_some(HELP_OVERRIDE_HINTS),
                },
                split: ShellSplit::SingleColumn,
            },
        }
    }

    fn build_context(&self) -> String {
        let mut parts = vec![
            self.state.period.context_label().to_owned(),
            format_group_label(self.state.group_by),
        ];
        if let Some(account) = &self.state.scoped_account {
            parts.push(format!("Account {account}"));
        }
        let freshness = if let Some(secs) = self.state.freshness_age_secs(self.now) {
            let age = format_age_short(secs);
            if self.state.refreshing {
                format!("Updated {age} ago · Refreshing…")
            } else {
                format!("Updated {age} ago")
            }
        } else if self.state.refreshing {
            "Checking…".to_owned()
        } else if self.state.has_any_samples() {
            "Local cache".to_owned()
        } else {
            "No samples".to_owned()
        };
        parts.push(freshness);
        parts.join("    ")
    }

    fn build_status(&self, overview: &PreparedOverview) -> Option<(String, ThemeRole)> {
        if let Some(err) = &self.state.refresh_error {
            let text = if self.state.has_any_samples() {
                format!("Refresh failed: {err} · showing cached data")
            } else {
                format!("Refresh failed: {err} · press r to retry")
            };
            return Some((text, ThemeRole::Failure));
        }
        if self.state.is_stale(self.now)
            && let Some(secs) = self.state.freshness_age_secs(self.now)
        {
            return Some((
                format!(
                    "Stale telemetry (updated {} ago) · press r to refresh",
                    format_age_short(secs)
                ),
                ThemeRole::Attention,
            ));
        }
        if self.state.is_partial() {
            return Some((
                format!(
                    "Partial scan · latest {} sessions per account",
                    toly_usage::DEFAULT_MAX_TELEMETRY_SESSIONS
                ),
                ThemeRole::Attention,
            ));
        }
        if !self.state.refreshing && !self.state.has_any_samples() {
            return Some((
                "No telemetry samples recorded yet · run a session or press r".to_owned(),
                ThemeRole::Supporting,
            ));
        }
        if !self.state.refreshing && overview.report.groups.is_empty() {
            return Some((
                format!(
                    "No samples in {} · press f to change period or scope",
                    self.state.period.context_label()
                ),
                ThemeRole::Supporting,
            ));
        }
        None
    }

    fn render_overview(&self, frame: &mut Frame<'_>, area: Rect, overview: &PreparedOverview) {
        if area.height == 0 || area.width == 0 {
            return;
        }
        let width = usize::from(area.width);
        let mut lines: Vec<Line<'static>> = Vec::with_capacity(usize::from(area.height));

        // 1. Compact totals with deltas (2 lines, no boxes).
        lines.extend(self.summary_metric_lines(overview, width));
        lines.push(group_gap());

        // 2. Daily spend trend with textual values.
        lines.push(self.daily_trend_line(overview, width));
        lines.push(group_gap());

        // 3. Grouped rows + Period and grouping action row.
        let list_room = usize::from(area.height).saturating_sub(lines.len());
        if list_room > 0 {
            lines.extend(self.overview_list_lines(overview, width, list_room));
        }

        frame.render_widget(Paragraph::new(lines), area);
    }

    fn summary_metric_lines(
        &self,
        overview: &PreparedOverview,
        width: usize,
    ) -> [Line<'static>; 2] {
        let totals = &overview.report.totals;
        let tokens_val = compact_tokens(totals.usage.total_tokens());
        let tokens_left = format_metric_pair(
            "Tokens",
            &tokens_val,
            overview.tokens_delta.as_deref(),
            self.theme.role(ThemeRole::Ink),
            self.theme.role(ThemeRole::Supporting),
        );

        let hit_val = format_hit(&totals.usage);
        let hit_right = format_metric_pair(
            "Cache hit",
            &hit_val,
            overview.hit_delta.as_deref(),
            hit_style(&totals.usage, self.theme),
            self.theme.role(ThemeRole::Supporting),
        );

        let (spend_label, spend_val, spend_style) = match CostKind::from_stats(totals) {
            CostKind::Reported(usd) => (
                "Spend",
                format!("${usd:.2}"),
                self.theme.role(ThemeRole::Healthy),
            ),
            CostKind::Estimate(usd) => (
                "Spend (estimate)",
                format!("${usd:.2}"),
                self.theme.role(ThemeRole::Healthy),
            ),
            CostKind::Unavailable => (
                "Spend",
                "unavailable".to_owned(),
                self.theme.role(ThemeRole::Supporting),
            ),
        };
        let spend_left = format_metric_pair(
            spend_label,
            &spend_val,
            overview.spend_delta.as_deref(),
            spend_style,
            self.theme.role(ThemeRole::Supporting),
        );

        let sessions_val = totals.sessions.to_string();
        let sessions_right = format_metric_pair(
            "Sessions",
            &sessions_val,
            overview.sessions_delta.as_deref(),
            self.theme.role(ThemeRole::Action),
            self.theme.role(ThemeRole::Supporting),
        );

        [
            join_two_columns(tokens_left, hit_right, METRIC_LEFT_COL_WIDTH, width),
            join_two_columns(spend_left, sessions_right, METRIC_LEFT_COL_WIDTH, width),
        ]
    }

    fn daily_trend_line(&self, overview: &PreparedOverview, width: usize) -> Line<'static> {
        let is_est = CostKind::from_stats(&overview.report.totals).is_estimate();
        let heading = if is_est {
            "Daily spend (USD, est.)"
        } else {
            "Daily spend (USD)"
        };

        let values: Vec<String> = overview
            .daily_series
            .groups
            .iter()
            .map(|day| match CostKind::from_stats(day) {
                CostKind::Reported(v) | CostKind::Estimate(v) => format!("{v:.2}"),
                CostKind::Unavailable => "n/a".to_owned(),
            })
            .collect();

        if values.is_empty() {
            let empty_text = if self.state.has_any_samples() {
                "no samples in period"
            } else {
                "no samples"
            };
            return Line::from(vec![
                Span::styled(
                    fit_cells(&format!("{heading}  "), width),
                    self.theme.role(ThemeRole::Ink).add_modifier(Modifier::BOLD),
                ),
                Span::styled(empty_text, self.theme.role(ThemeRole::Supporting)),
            ]);
        }

        let prefix = format!("{heading}  ");
        let budget = width.saturating_sub(display_width(&prefix));
        let mut kept: Vec<&str> = Vec::new();
        let mut used = 0usize;
        for val in values.iter().rev().take(MAX_OVERVIEW_TREND_DAYS) {
            let val_w = display_width(val);
            let sep = if kept.is_empty() { 0 } else { 2 };
            if used + sep + val_w > budget {
                break;
            }
            kept.push(val.as_str());
            used += sep + val_w;
        }
        kept.reverse();
        let tail = if kept.is_empty() {
            fit_cells(&values.join("  "), budget)
        } else {
            kept.join("  ")
        };

        Line::from(vec![
            Span::styled(
                prefix,
                self.theme.role(ThemeRole::Ink).add_modifier(Modifier::BOLD),
            ),
            Span::styled(tail, self.theme.role(ThemeRole::Supporting)),
        ])
    }

    fn overview_list_lines(
        &self,
        overview: &PreparedOverview,
        width: usize,
        room: usize,
    ) -> Vec<Line<'static>> {
        let groups = &overview.report.groups;
        let on_controls_row = self.state.selected_row >= groups.len();
        let mut lines = Vec::with_capacity(room);

        if groups.is_empty() {
            let empty = if self.state.has_any_samples() {
                "  No grouped rows in this period."
            } else {
                "  No telemetry recorded yet."
            };
            lines.push(Line::styled(
                fit_cells(empty, width),
                self.theme.role(ThemeRole::Supporting),
            ));
            if lines.len() + 1 < room {
                lines.push(group_gap());
            }
            if lines.len() < room {
                lines.push(action_line(self.theme, true, "Period and grouping", width));
            }
            return lines;
        }

        // Reserve room for gap + `Period and grouping` row when there are >= 3 rows.
        let reserve_controls = usize::from(room >= 3) * 2;
        let group_room = room.saturating_sub(reserve_controls).max(1);
        let focus_idx = if on_controls_row {
            groups.len().saturating_sub(1)
        } else {
            self.state.selected_row.min(groups.len() - 1)
        };
        let offset = scroll_offset(focus_idx, group_room);

        for (idx, row) in groups.iter().enumerate().skip(offset).take(group_room) {
            let selected = !on_controls_row && idx == self.state.selected_row;
            lines.push(self.group_row_line(row, selected, width));
        }

        if lines.len() + 1 < room {
            lines.push(group_gap());
        }
        if lines.len() < room {
            lines.push(action_line(
                self.theme,
                on_controls_row,
                "Period and grouping",
                width,
            ));
        }
        lines
    }

    fn group_row_line(
        &self,
        row: &TelemetryGroupStats,
        selected: bool,
        width: usize,
    ) -> Line<'static> {
        let prefix = action_prefix(selected);
        let body_budget = width.saturating_sub(display_width(prefix));
        let key_w = body_budget
            .saturating_sub(GROUP_FIXED_COLS_WIDTH)
            .clamp(GROUP_KEY_MIN_WIDTH, GROUP_KEY_MAX_WIDTH);
        let key = fit_cells(&row.key, key_w);
        let key_pad = " ".repeat(key_w.saturating_sub(display_width(&key)));
        let tokens = format!("{} tok", compact_tokens(row.usage.total_tokens()));
        let spend = format_spend_compact(row);
        let hit = format_hit(&row.usage);

        let mut text = format!("{key}{key_pad} {tokens:>10}  {spend:>8}  {hit:>7}");
        if self.state.group_by == TelemetryGroupBy::Account
            && let Some(quota) = self.account_quota_label(&row.key)
        {
            let with_quota = format!("{text}  {quota}");
            if display_width(&with_quota) <= body_budget {
                text = with_quota;
            }
        }
        let clipped = fit_cells(&text, body_budget);
        let full = format!("{prefix}{clipped}");
        if selected {
            Line::styled(full, self.theme.role(ThemeRole::Selection))
        } else {
            Line::styled(full, self.theme.role(ThemeRole::Ink))
        }
    }

    fn account_quota_label(&self, key: &str) -> Option<String> {
        let account_id = key.parse::<toly_core::AccountId>().ok()?;
        let status = self.statuses.status_for(&account_id)?;
        if status.needs_login() {
            return Some("login!".to_owned());
        }
        let bucket = ModelBucket::default_bucket();
        if let Some(remaining) = status.lowest_remaining_percent(&bucket, self.now) {
            return Some(format!("{}% left", remaining.value()));
        }
        Some("unknown".to_owned())
    }

    fn render_wide_preview(
        &self,
        frame: &mut Frame<'_>,
        preview: Rect,
        overview: &PreparedOverview,
    ) {
        if let Some(row) = overview.report.groups.get(self.state.selected_row) {
            let heading = format!("{} · {}", self.state.group_by.as_str(), row.key);
            let lines = self.row_metric_lines(row, true);
            render_passive_preview(frame, preview, Some(&heading), &lines, self.theme);
            return;
        }

        let mut lines = vec![
            Line::raw(format!("Period: {}", self.state.period.context_label())),
            Line::raw(format!(
                "Group:  {}",
                format_group_label(self.state.group_by)
            )),
            Line::raw(format!(
                "Scope:  {}",
                self.state
                    .scoped_account
                    .as_ref()
                    .map_or("All accounts", toly_core::AccountId::as_str)
            )),
            group_gap(),
            Line::raw("Periods: Today, 7d, 30d, All"),
            Line::raw("Groupings: provider, account, model, day, month, mode"),
            group_gap(),
            Line::raw("Press Enter or f to change."),
        ];
        if self.state.refresh_error.is_some() {
            lines.push(Line::raw("Cached view retained after failed refresh."));
        }
        render_passive_preview(
            frame,
            preview,
            Some("Period and grouping"),
            &lines,
            self.theme,
        );
    }

    fn row_metric_lines(&self, row: &TelemetryGroupStats, compact: bool) -> Vec<Line<'static>> {
        let mut lines = vec![
            Line::raw(format_spend_detail(row)),
            Line::raw(format!(
                "Cache hit: {} · Cache saved: +${:.2}",
                format_hit(&row.usage),
                row.total_saved_usd()
            )),
            Line::raw(format!(
                "Tokens: {} total (read {}, new {}, write {}, out {})",
                compact_tokens(row.usage.total_tokens()),
                compact_tokens(row.usage.cache_read),
                compact_tokens(row.usage.uncached_input),
                compact_tokens(row.usage.cache_write_total()),
                compact_tokens(row.usage.output),
            )),
        ];
        if row.usage.reasoning_output > 0 {
            lines.push(Line::raw(format!(
                "Reasoning output: {}",
                compact_tokens(row.usage.reasoning_output)
            )));
        }
        lines.push(Line::raw(format!(
            "Sessions: {} · Turns: {} · Compactions: {}",
            row.sessions, row.turns, row.compactions
        )));
        if row.peak_context_tokens > 0 {
            lines.push(Line::raw(format!(
                "Peak context: {}",
                compact_tokens(row.peak_context_tokens)
            )));
        }
        if row.brt_triggered_count > 0 || row.brt_advised_count > 0 || row.brt_defer_count > 0 {
            lines.push(Line::raw(format!(
                "Autocompact: {} triggered, {} advised, {} deferred (+${:.2} potential)",
                row.brt_triggered_count,
                row.brt_advised_count,
                row.brt_defer_count,
                row.total_potential_saved_usd(),
            )));
        }
        if let Some(summary) = self.state.summary_for_account(&row.key) {
            lines.push(Line::raw(format!(
                "Latest context: {}",
                format_context(summary.latest_context)
            )));
            if let Some(ttft) = summary.avg_ttft_ms {
                lines.push(Line::raw(format!("Average TTFT: {ttft}ms")));
            }
            lines.push(Line::raw(format!(
                "Sessions scanned: {}",
                summary.sessions_scanned
            )));
        }
        if self.state.group_by == TelemetryGroupBy::Account
            && let Some(quota) = self.account_quota_label(&row.key)
        {
            lines.push(Line::raw(format!("Quota: {quota}")));
        }

        self.append_daily_and_sessions(&row.key, compact, &mut lines);
        lines
    }

    fn append_daily_and_sessions(&self, key: &str, compact: bool, lines: &mut Vec<Line<'static>>) {
        let detail = self.state.prepared_detail(key, self.now);
        if !detail.daily_series.groups.is_empty() {
            lines.push(group_gap());
            lines.push(Line::raw("Daily spend (USD)"));
            let limit = if compact {
                MAX_PREVIEW_DAYS
            } else {
                detail.daily_series.groups.len()
            };
            let start = detail.daily_series.groups.len().saturating_sub(limit);
            for day in &detail.daily_series.groups[start..] {
                let cost = match CostKind::from_stats(day) {
                    CostKind::Reported(v) => format!("${v:.2}"),
                    CostKind::Estimate(v) => format!("${v:.2} (est.)"),
                    CostKind::Unavailable => "unavailable".to_owned(),
                };
                lines.push(Line::raw(format!("{} · {cost}", day.key)));
            }
        }

        let sessions = self.state.detail_sessions(key);
        if !sessions.is_empty() {
            lines.push(group_gap());
            lines.push(Line::raw("Recent sessions"));
            let acc_id = key.parse::<toly_core::AccountId>().ok();
            let limit = if compact {
                MAX_PREVIEW_SESSIONS
            } else {
                sessions.len()
            };
            for ses in sessions.iter().take(limit) {
                let live = acc_id.as_ref().map_or("", |id| {
                    match self.state.session_state_for(id, &ses.session_id) {
                        SessionState::Active => "● ",
                        SessionState::LikelyActive => "◐ ",
                        SessionState::Saved => "",
                    }
                });
                let model = ses.model.as_deref().unwrap_or("unknown");
                lines.push(Line::raw(format!(
                    "{live}{model} · {}t · hit {} · ctx {}",
                    ses.turns,
                    format_hit(&ses.usage),
                    format_context(ses.latest_context),
                )));
            }
        }
    }

    fn render_controls(&self, frame: &mut Frame<'_>, area: Rect, cursor: usize) {
        let width = usize::from(area.width);
        let choices = self.state.control_choices();
        let mut entries: Vec<(Option<usize>, Line<'static>)> = Vec::new();

        entries.push((
            None,
            Line::styled(
                "Period",
                self.theme
                    .role(ThemeRole::Heading)
                    .add_modifier(Modifier::BOLD),
            ),
        ));
        for (idx, choice) in choices.iter().enumerate() {
            if matches!(choice, ControlChoice::GroupBy(_))
                && !matches!(
                    choices.get(idx.wrapping_sub(1)),
                    Some(ControlChoice::GroupBy(_))
                )
            {
                entries.push((None, group_gap()));
                entries.push((
                    None,
                    Line::styled(
                        "Group by",
                        self.theme
                            .role(ThemeRole::Heading)
                            .add_modifier(Modifier::BOLD),
                    ),
                ));
            } else if matches!(choice, ControlChoice::Scope(_))
                && !matches!(
                    choices.get(idx.wrapping_sub(1)),
                    Some(ControlChoice::Scope(_))
                )
            {
                entries.push((None, group_gap()));
                entries.push((
                    None,
                    Line::styled(
                        "Account scope",
                        self.theme
                            .role(ThemeRole::Heading)
                            .add_modifier(Modifier::BOLD),
                    ),
                ));
            }
            let selected = idx == cursor;
            let label = match choice {
                ControlChoice::Period(p) => {
                    if *p == self.state.period {
                        format!("{} (current)", p.context_label())
                    } else {
                        p.context_label().to_owned()
                    }
                }
                ControlChoice::GroupBy(g) => {
                    if *g == self.state.group_by {
                        format!("{} (current)", g.as_str())
                    } else {
                        g.as_str().to_owned()
                    }
                }
                ControlChoice::Scope(None) => {
                    if self.state.scoped_account.is_none() {
                        "All accounts (current)".to_owned()
                    } else {
                        "All accounts".to_owned()
                    }
                }
                ControlChoice::Scope(Some(id)) => {
                    if self.state.scoped_account.as_ref() == Some(id) {
                        format!("Account {id} (current)")
                    } else {
                        format!("Account {id}")
                    }
                }
            };
            entries.push((Some(idx), action_line(self.theme, selected, &label, width)));
        }

        let selected_entry = entries
            .iter()
            .position(|(idx, _)| *idx == Some(cursor))
            .unwrap_or(0);
        let room = usize::from(area.height).max(1);
        let offset = scroll_offset(selected_entry, room);
        let visible: Vec<Line<'static>> = entries
            .into_iter()
            .skip(offset)
            .take(room)
            .map(|(_, line)| line)
            .collect();
        frame.render_widget(Paragraph::new(visible), area);
    }

    fn render_detail(
        &self,
        frame: &mut Frame<'_>,
        area: Rect,
        key: &str,
        scroll: usize,
        overview: &PreparedOverview,
    ) {
        let width = usize::from(area.width).max(1);
        let room = usize::from(area.height).max(1);

        let raw_lines = if let Some(row) = overview.report.groups.iter().find(|g| g.key == key) {
            let mut out = vec![Line::styled(
                format!("{} · {}", self.state.group_by.as_str(), row.key),
                self.theme
                    .role(ThemeRole::Heading)
                    .add_modifier(Modifier::BOLD),
            )];
            out.extend(self.row_metric_lines(row, false));
            out
        } else {
            vec![
                Line::styled(
                    format!(
                        "No telemetry recorded for {key} in {}.",
                        self.state.period.context_label()
                    ),
                    self.theme.role(ThemeRole::Supporting),
                ),
                Line::styled(
                    "Press Esc to return to the breakdown, or f to change period.",
                    self.theme.role(ThemeRole::Supporting),
                ),
            ]
        };

        let mut wrapped: Vec<Line<'static>> = Vec::new();
        for line in raw_lines {
            let plain: String = line.spans.iter().map(|s| s.content.as_ref()).collect();
            let style = line
                .spans
                .first()
                .map(|s| s.style)
                .filter(|s| *s != Style::default())
                .unwrap_or_else(|| self.theme.role(ThemeRole::Ink));
            if plain.is_empty() {
                wrapped.push(group_gap());
            } else {
                for chunk in wrap_cells(&plain, width) {
                    wrapped.push(Line::styled(chunk, style));
                }
            }
        }

        let max_scroll = wrapped.len().saturating_sub(room);
        let offset = scroll.min(max_scroll);
        let visible: Vec<Line<'static>> = wrapped.into_iter().skip(offset).take(room).collect();
        frame.render_widget(Paragraph::new(visible), area);
    }
}

fn format_metric_pair(
    label: &str,
    value: &str,
    delta: Option<&str>,
    value_style: Style,
    label_style: Style,
) -> Vec<Span<'static>> {
    let mut spans = vec![
        Span::styled(format!("{label} "), label_style),
        Span::styled(value.to_owned(), value_style.add_modifier(Modifier::BOLD)),
    ];
    if let Some(d) = delta {
        spans.push(Span::styled(format!(" ({d})"), label_style));
    }
    spans
}

fn join_two_columns(
    left: Vec<Span<'static>>,
    right: Vec<Span<'static>>,
    left_target_width: usize,
    total_width: usize,
) -> Line<'static> {
    let left_text: String = left.iter().map(|s| s.content.as_ref()).collect();
    let left_w = display_width(&left_text);
    let pad = left_target_width.saturating_sub(left_w).max(METRIC_COL_GAP);

    let mut spans = left;
    let right_text: String = right.iter().map(|s| s.content.as_ref()).collect();
    let right_w = display_width(&right_text);
    if left_w + pad + right_w <= total_width {
        spans.push(Span::raw(" ".repeat(pad)));
        spans.extend(right);
    } else if left_w + 2 + right_w <= total_width {
        spans.push(Span::raw("  "));
        spans.extend(right);
    } else {
        let remaining = total_width.saturating_sub(left_w + 2);
        if remaining > 3 {
            spans.push(Span::raw("  "));
            spans.push(Span::raw(fit_cells(&right_text, remaining)));
        }
    }
    Line::from(spans)
}
