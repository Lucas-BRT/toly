//! Rendering the Usage screen (tab 4) and the compact telemetry side panel for Accounts.

use super::{LockedControl, TelemetryState, UsageFocus, UsagePeriod};
use crate::tui::theme::Theme;
use crate::tui::view::{
    MainTab, format_updated_ago, locked_selector_text, padded, panel, render_footer, render_keys,
    render_tab_bar, scroll_offset, truncate_end,
};
use chrono::{DateTime, Utc};
use ratatui::Frame;
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, BorderType, Borders, Paragraph, Wrap};
use toly_core::{
    AccountStatus, AccountTelemetrySummary, ContextOccupancy, ModelBucket, StatusLookup, TokenUsage,
};
use toly_providers::SessionState;
use toly_store::{TelemetryAggregateReport, TelemetryGroupBy, TelemetryGroupStats};

/// Rows of the footer rule and key hint bar.
const BOTTOM_ROWS: u16 = 2;
/// Thousands threshold for compact `k` token formatting.
const KILO: u64 = 1_000;
/// Millions threshold for compact `M` token formatting.
const MEGA: u64 = 1_000_000;
/// Width of the inline quota/share bar inside the breakdown table.
const BAR_CELLS: usize = 5;
/// Eighths-block glyphs for the daily API-price spend sparkline.
const SPARK_GLYPHS: [&str; 8] = ["▁", "▂", "▃", "▄", "▅", "▆", "▇", "█"];
/// Minimum height to show the daily spend sparkline row alongside cards and table.
const MIN_SPARKLINE_HEIGHT: u16 = 14;
/// Height of each bordered summary card (top border + title + value + bottom border).
const CARD_ROWS: u16 = 4;

/// Key hints shown in the Usage help overlay.
const KEYS: &[(&str, &str)] = &[
    ("1-6", "jump to a top tab"),
    ("p", "cycle period (Today, 7d, 30d, All)"),
    ("g", "cycle grouping (account, provider, model, day…)"),
    ("↑↓ / j k", "move between table rows or controls"),
    (
        "enter / space",
        "lock period/group selector, or open row details",
    ),
    (
        "←→ / h l",
        "cycle locked selector; ← backs out of details or focuses top tabs",
    ),
    (
        "tab",
        "switch between period bar, group selector, and table",
    ),
    ("r", "refresh local telemetry"),
    ("/", "command palette"),
    ("? / esc", "close help or go back"),
    ("q / ctrl+c", "quit"),
];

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

/// Formats cache hit ratio as `72%` or `-`.
#[must_use]
pub(in crate::tui) fn format_hit(usage: &TokenUsage) -> String {
    usage
        .cache_hit_percent()
        .map_or_else(|| "-".to_owned(), |pct| format!("{pct:.0}%"))
}

/// Formats latest context occupancy as `60k/475k (13%)` or `60k`.
#[must_use]
pub(in crate::tui) fn format_context(ctx: Option<ContextOccupancy>) -> String {
    let Some(ctx) = ctx else {
        return "-".to_owned();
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
            theme.muted(),
        )];
    };
    if summary.turns == 0 {
        return vec![
            Line::styled("No recorded turns in local logs", theme.muted()),
            Line::styled("Open 4 Usage for full history", theme.muted()),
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
        lines.push(Line::styled(extras.join("  "), theme.muted()));
    }
    lines
}

fn hit_style(usage: &TokenUsage, theme: &Theme) -> Style {
    match usage.cache_hit_percent() {
        Some(pct) if pct >= 70.0 => theme.leaf(),
        Some(pct) if pct >= 40.0 => theme.accent(),
        Some(_) => theme.warn(),
        None => theme.muted(),
    }
}

fn total_tokens_of(usage: &TokenUsage) -> u64 {
    usage.cache_read + usage.cache_write_total() + usage.uncached_input + usage.output
}

fn format_pct_delta(current: f64, previous: f64) -> String {
    if previous <= 0.0 {
        return "—".to_owned();
    }
    let pct = ((current - previous) / previous) * 100.0;
    if pct.abs() < 0.5 {
        "0%".to_owned()
    } else if pct > 0.0 {
        format!("+{pct:.0}%")
    } else {
        format!("{pct:.0}%")
    }
}

fn format_pp_delta(current: Option<f64>, previous: Option<f64>) -> String {
    match (current, previous) {
        (Some(c), Some(p)) => {
            let diff = c - p;
            if diff.abs() < 0.5 {
                "0pp".to_owned()
            } else if diff > 0.0 {
                format!("+{diff:.0}pp")
            } else {
                format!("{diff:.0}pp")
            }
        }
        _ => "—".to_owned(),
    }
}

fn format_u64_delta(current: u64, previous: u64) -> String {
    if previous == 0 {
        return "—".to_owned();
    }
    if current >= previous {
        let delta = u128::from(current - previous) * 100 / u128::from(previous);
        if delta == 0 {
            "0%".to_owned()
        } else {
            format!("+{delta}%")
        }
    } else {
        let delta = u128::from(previous - current) * 100 / u128::from(previous);
        if delta == 0 {
            "0%".to_owned()
        } else {
            format!("-{delta}%")
        }
    }
}

fn sparkline_spans(values: &[f64], peak: f64, style: Style) -> Vec<Span<'static>> {
    values
        .iter()
        .map(|&val| {
            let ratio = if peak > 0.0 {
                (val / peak).clamp(0.0, 1.0)
            } else {
                0.0
            };
            let level = (0u8..7)
                .take_while(|&step| ratio >= (f64::from(step) + 0.5) / 7.0)
                .count();
            Span::styled(SPARK_GLYPHS[level.min(7)], style)
        })
        .collect()
}

/// Everything one frame of the Usage screen is drawn from.
pub(in crate::tui) struct TelemetryFrame<'a> {
    pub(in crate::tui) state: &'a TelemetryState,
    pub(in crate::tui) statuses: &'a [AccountStatus],
    pub(in crate::tui) now: DateTime<Utc>,
    pub(in crate::tui) theme: &'a Theme,
}

impl TelemetryFrame<'_> {
    pub(in crate::tui) fn render(&self, frame: &mut Frame<'_>, area: Rect) {
        let block = panel(" Usage ".to_owned(), true, self.theme).border_style(self.theme.line());
        let inner = render_tab_bar(frame, block.inner(area), MainTab::Usage, self.theme);
        frame.render_widget(block, area);

        let [controls_area, body_area, bottom_area] = Layout::vertical([
            Constraint::Length(1),
            Constraint::Min(0),
            Constraint::Length(BOTTOM_ROWS),
        ])
        .areas(inner);

        self.render_controls(frame, padded(controls_area));
        let report = self.state.report_for(self.now);
        let prev_report = self.state.previous_report_for(self.now);

        let mut has_detail_sessions = false;
        if self.state.focus == UsageFocus::Detail
            && let Some(row) = report.groups.get(self.state.selected_row)
        {
            has_detail_sessions = !self.state.detail_sessions(&row.key).is_empty();
            self.render_detail(frame, padded(body_area), row);
        } else {
            self.render_overview(frame, padded(body_area), &report, prev_report.as_ref());
        }

        self.render_footer(frame, bottom_area, has_detail_sessions);
        if self.state.help {
            render_keys(frame, area, KEYS, self.theme);
        }
    }

    fn render_controls(&self, frame: &mut Frame<'_>, area: Rect) {
        let mut spans: Vec<Span<'static>> = Vec::new();
        let period_locked = matches!(self.state.locked, Some(LockedControl::Period { .. }));
        let group_locked = matches!(self.state.locked, Some(LockedControl::Group { .. }));

        if period_locked {
            spans.push(Span::styled(
                locked_selector_text(self.state.period.label()),
                self.theme.accent().add_modifier(Modifier::BOLD),
            ));
        } else {
            for (idx, period) in UsagePeriod::ALL.into_iter().enumerate() {
                if idx > 0 {
                    spans.push(Span::raw(" "));
                }
                let active = period == self.state.period;
                let style = if active && self.state.focus == UsageFocus::Period {
                    self.theme.selected()
                } else if active {
                    self.theme.heading()
                } else {
                    self.theme.muted()
                };
                let label = if active {
                    format!("[{}]", period.label())
                } else {
                    format!(" {} ", period.label())
                };
                spans.push(Span::styled(label, style));
            }
        }

        spans.push(Span::raw("   "));
        spans.push(Span::styled("group ", self.theme.muted()));
        let group_text = if group_locked {
            locked_selector_text(self.state.group_by.as_str())
        } else {
            format!("‹ {} ›", self.state.group_by.as_str())
        };
        let group_style = if group_locked {
            self.theme.accent().add_modifier(Modifier::BOLD)
        } else if self.state.focus == UsageFocus::Group {
            self.theme.selected()
        } else {
            self.theme.ink()
        };
        spans.push(Span::styled(group_text, group_style));

        if let Some(at) = self.state.updated_at {
            spans.push(Span::styled(
                format!("   {}", format_updated_ago(at, self.state.refreshing)),
                self.theme.muted(),
            ));
        } else if self.state.refreshing {
            spans.push(Span::styled("   loading…", self.theme.muted()));
        }

        frame.render_widget(Paragraph::new(Line::from(spans)), area);
    }

    fn render_overview(
        &self,
        frame: &mut Frame<'_>,
        area: Rect,
        report: &TelemetryAggregateReport,
        prev: Option<&TelemetryAggregateReport>,
    ) {
        let show_spark = area.height >= MIN_SPARKLINE_HEIGHT;
        let [cards_area, spark_area, table_area] = if show_spark {
            Layout::vertical([
                Constraint::Length(CARD_ROWS),
                Constraint::Length(3),
                Constraint::Min(4),
            ])
            .areas(area)
        } else {
            Layout::vertical([
                Constraint::Length(CARD_ROWS),
                Constraint::Length(0),
                Constraint::Min(4),
            ])
            .areas(area)
        };

        self.render_cards(frame, cards_area, &report.totals, prev.map(|p| &p.totals));
        if show_spark {
            let daily = self.state.daily_series_for(self.now, None);
            self.render_sparkline(frame, spark_area, &daily, &report.totals);
        }
        self.render_table(frame, table_area, report);
    }

    fn render_cards(
        &self,
        frame: &mut Frame<'_>,
        area: Rect,
        cur: &TelemetryGroupStats,
        prev: Option<&TelemetryGroupStats>,
    ) {
        let [c1, c2, c3, c4] = Layout::horizontal([
            Constraint::Ratio(1, 4),
            Constraint::Ratio(1, 4),
            Constraint::Ratio(1, 4),
            Constraint::Ratio(1, 4),
        ])
        .spacing(1)
        .areas(area);

        let cur_spend = cur.effective_cost_usd();
        let spend_delta = prev.map_or_else(
            || "API prices".to_owned(),
            |p| format_pct_delta(cur_spend, p.effective_cost_usd()),
        );
        let cur_tokens = total_tokens_of(&cur.usage);
        let tok_delta = prev.map_or_else(
            || "—".to_owned(),
            |p| format_u64_delta(cur_tokens, total_tokens_of(&p.usage)),
        );
        let hit_delta = prev.map_or_else(
            || "—".to_owned(),
            |p| format_pp_delta(cur.cache_hit_percent(), p.cache_hit_percent()),
        );
        let ses_delta = prev.map_or_else(
            || "—".to_owned(),
            |p| format_u64_delta(cur.sessions, p.sessions),
        );

        self.render_card(
            frame,
            c1,
            "SPEND",
            &format!("${cur_spend:.2}"),
            &spend_delta,
            self.theme.leaf(),
        );
        self.render_card(
            frame,
            c2,
            "TOKENS",
            &compact_tokens(cur_tokens),
            &tok_delta,
            self.theme.ink(),
        );
        self.render_card(
            frame,
            c3,
            "CACHE HIT",
            &format_hit(&cur.usage),
            &hit_delta,
            hit_style(&cur.usage, self.theme),
        );
        self.render_card(
            frame,
            c4,
            "SESSIONS",
            &cur.sessions.to_string(),
            &ses_delta,
            self.theme.accent(),
        );
    }

    fn render_card(
        &self,
        frame: &mut Frame<'_>,
        area: Rect,
        title: &str,
        value: &str,
        delta: &str,
        value_style: Style,
    ) {
        let block = Block::default()
            .borders(Borders::ALL)
            .border_type(BorderType::Rounded)
            .border_style(self.theme.line());
        let inner = block.inner(area);
        frame.render_widget(block, area);
        let mut value_spans = vec![Span::styled(
            format!(" {value}"),
            value_style.add_modifier(Modifier::BOLD),
        )];
        let fits =
            1 + value.chars().count() + 1 + delta.chars().count() <= usize::from(inner.width);
        if !delta.is_empty() && delta != "—" && fits {
            value_spans.push(Span::styled(format!(" {delta}"), self.theme.muted()));
        }
        let lines = vec![
            Line::styled(format!(" {title}"), self.theme.muted()),
            Line::from(value_spans),
        ];
        frame.render_widget(Paragraph::new(lines), inner);
    }

    fn render_sparkline(
        &self,
        frame: &mut Frame<'_>,
        area: Rect,
        daily: &TelemetryAggregateReport,
        totals: &TelemetryGroupStats,
    ) {
        let peak = daily
            .groups
            .iter()
            .map(TelemetryGroupStats::effective_cost_usd)
            .fold(0.0f64, f64::max);
        let saved = totals.total_saved_usd();
        let header = Line::from(vec![
            Span::styled("DAILY SPEND (API PRICES)  ", self.theme.heading()),
            Span::styled(
                format!("peak ${peak:.2} · cache saved +${saved:.2}"),
                self.theme.muted(),
            ),
        ]);
        let max_cols = usize::from(area.width).saturating_sub(2).max(4);
        let values: Vec<f64> = daily
            .groups
            .iter()
            .rev()
            .take(max_cols)
            .rev()
            .map(TelemetryGroupStats::effective_cost_usd)
            .collect();
        let spark = if values.is_empty() || peak <= 0.0 {
            Line::styled("  (no daily spend in selected period)", self.theme.muted())
        } else {
            let mut spans = vec![Span::raw("  ")];
            spans.extend(sparkline_spans(&values, peak, self.theme.accent()));
            Line::from(spans)
        };
        frame.render_widget(Paragraph::new(vec![header, spark]), area);
    }

    fn render_table(&self, frame: &mut Frame<'_>, area: Rect, report: &TelemetryAggregateReport) {
        let width = usize::from(area.width);
        let key_col = width.saturating_sub(42).clamp(12, 24);
        let group_hdr = self.state.group_by.as_str().to_ascii_uppercase();
        let bar_hdr = if self.state.group_by == TelemetryGroupBy::Account {
            "QUOTA USED"
        } else {
            "SHARE"
        };
        let header = Line::styled(
            format!(
                "  {:<key_col$} {:>4} {:>7} {:>5} {:>7}  {}",
                group_hdr, "SES", "TOKENS", "HIT", "SPEND", bar_hdr,
            ),
            self.theme.heading(),
        );

        let mut lines = vec![header];
        if report.groups.is_empty() {
            let msg = if self.state.period == UsagePeriod::All
                || (self.state.store.sessions.is_empty() && self.state.summaries.is_empty())
            {
                "  No telemetry recorded yet. Run a session or press r to refresh.".to_owned()
            } else {
                format!(
                    "  No sessions in {}. Press p for 7d, 30d, or All.",
                    self.state.period.label()
                )
            };
            lines.push(Line::styled(msg, self.theme.muted()));
            frame.render_widget(Paragraph::new(lines), area);
            return;
        }

        let rows_room = usize::from(area.height).saturating_sub(1).max(1);
        let offset = scroll_offset(self.state.selected_row, rows_room);
        let max_spend = report
            .groups
            .iter()
            .map(TelemetryGroupStats::effective_cost_usd)
            .fold(0.0f64, f64::max);

        for (idx, row) in report
            .groups
            .iter()
            .enumerate()
            .skip(offset)
            .take(rows_room)
        {
            let selected = idx == self.state.selected_row && self.state.focus == UsageFocus::Table;
            let marker = if selected { "> " } else { "  " };
            let name = truncate_end(&row.key, key_col);
            let tokens = compact_tokens(total_tokens_of(&row.usage));
            let hit = format_hit(&row.usage);
            let spend = format!("${:.2}", row.effective_cost_usd());
            let (bar_text, bar_style) = self.quota_or_share_cell(row, max_spend);
            let row_style = if selected {
                self.theme.selected()
            } else {
                self.theme.ink()
            };
            lines.push(Line::from(vec![
                Span::styled(
                    format!(
                        "{marker}{name:<key_col$} {:>4} {:>7} {:>5} {:>7}  ",
                        row.sessions, tokens, hit, spend,
                    ),
                    row_style,
                ),
                Span::styled(bar_text, if selected { row_style } else { bar_style }),
            ]));
        }

        frame.render_widget(Paragraph::new(lines), area);
    }

    fn quota_or_share_cell(&self, row: &TelemetryGroupStats, max_spend: f64) -> (String, Style) {
        if self.state.group_by == TelemetryGroupBy::Account
            && let Ok(account_id) = row.key.parse::<toly_core::AccountId>()
            && let Some(status) = self.statuses.status_for(&account_id)
        {
            if status.needs_login() {
                return ("login!".to_owned(), self.theme.warn());
            }
            let bucket = ModelBucket::default_bucket();
            let remaining = status
                .lowest_remaining_percent(&bucket, self.now)
                .or_else(|| {
                    status
                        .windows
                        .iter()
                        .filter(|window| window.resets_at.is_none_or(|reset| reset > self.now))
                        .filter_map(|window| window.remaining)
                        .min()
                });
            if let Some(remaining) = remaining {
                let used = 100u8.saturating_sub(remaining.value());
                let bar = compact_bar(used);
                let style = if used >= 85 {
                    self.theme.danger()
                } else if used >= 60 {
                    self.theme.warn()
                } else {
                    self.theme.leaf()
                };
                return (format!("{bar} {used:>3}%"), style);
            }
            return ("—".to_owned(), self.theme.muted());
        }
        let share = if max_spend > 0.0 {
            let ratio = (row.effective_cost_usd() / max_spend).clamp(0.0, 1.0);
            (0u8..=100)
                .take_while(|&p| f64::from(p) <= ratio * 100.0 + 0.5)
                .last()
                .unwrap_or(0)
        } else {
            0
        };
        (compact_bar(share), self.theme.accent())
    }

    fn render_detail(&self, frame: &mut Frame<'_>, area: Rect, row: &TelemetryGroupStats) {
        let mut lines = vec![
            Line::from(vec![
                Span::styled(
                    format!("{} · {} ", self.state.group_by.as_str(), row.key),
                    self.theme.heading(),
                ),
                Span::styled(
                    format!("({})", self.state.period.label()),
                    self.theme.muted(),
                ),
            ]),
            Line::from(vec![
                Span::styled("Spend (API prices): ", self.theme.muted()),
                Span::styled(
                    format!("${:.2}  ", row.effective_cost_usd()),
                    self.theme.leaf(),
                ),
                Span::styled("Cache saved: ", self.theme.muted()),
                Span::styled(
                    format!("+${:.2}  ", row.total_saved_usd()),
                    self.theme.accent(),
                ),
                Span::styled("Cache hit: ", self.theme.muted()),
                Span::styled(format_hit(&row.usage), hit_style(&row.usage, self.theme)),
            ]),
            Line::styled(
                format!(
                    "Tokens: {} total (read {}, new {}, write {}, out {}) · {} sessions, {} turns, {} compacts",
                    compact_tokens(total_tokens_of(&row.usage)),
                    compact_tokens(row.usage.cache_read),
                    compact_tokens(row.usage.uncached_input),
                    compact_tokens(row.usage.cache_write_total()),
                    compact_tokens(row.usage.output),
                    row.sessions,
                    row.turns,
                    row.compactions,
                ),
                self.theme.ink(),
            ),
            Line::raw(""),
        ];

        let daily = self
            .state
            .daily_series_for(self.now, Some((self.state.group_by, &row.key)));
        if !daily.groups.is_empty() {
            let vals: Vec<f64> = daily
                .groups
                .iter()
                .map(TelemetryGroupStats::effective_cost_usd)
                .collect();
            let peak = vals.iter().copied().fold(0.0f64, f64::max);
            let mut spans = vec![Span::styled("Daily trend: ", self.theme.muted())];
            spans.extend(sparkline_spans(&vals, peak, self.theme.accent()));
            lines.push(Line::from(spans));
            lines.push(Line::raw(""));
        }

        let sessions = self.state.detail_sessions(&row.key);
        if !sessions.is_empty() {
            lines.push(Line::styled("RECENT SESSIONS", self.theme.heading()));
            let room = usize::from(area.height).saturating_sub(lines.len()).max(1);
            let offset = scroll_offset(self.state.selected_session, room);
            let acc_id = row.key.parse::<toly_core::AccountId>().ok();
            for (idx, ses) in sessions.iter().enumerate().skip(offset).take(room) {
                let selected = idx == self.state.selected_session;
                let marker = if selected { "> " } else { "  " };
                let live = acc_id.as_ref().map_or("", |id| {
                    match self.state.session_state_for(id, &ses.session_id) {
                        SessionState::Active => "● ",
                        SessionState::LikelyActive => "◐ ",
                        SessionState::Saved => "",
                    }
                });
                let model = ses.model.as_deref().unwrap_or("unknown");
                let text = format!(
                    "{marker}{live}{:<20} {:>3}t  hit {:>4}  ctx {}",
                    truncate_end(model, 20),
                    ses.turns,
                    format_hit(&ses.usage),
                    format_context(ses.latest_context),
                );
                let style = if selected {
                    self.theme.selected()
                } else {
                    self.theme.ink()
                };
                lines.push(Line::styled(text, style));
            }
        }

        frame.render_widget(Paragraph::new(lines).wrap(Wrap { trim: false }), area);
    }

    fn render_footer(&self, frame: &mut Frame<'_>, area: Rect, has_detail_sessions: bool) {
        let keys: &[(&str, &str)] = if self.state.locked.is_some() {
            &[("←→", "cycle"), ("enter", "save"), ("esc", "restore")]
        } else if self.state.focus == UsageFocus::Detail {
            if has_detail_sessions {
                &[
                    ("↑↓", "sessions"),
                    ("r", "refresh"),
                    ("←/esc", "table"),
                    ("?", "help"),
                ]
            } else {
                &[("r", "refresh"), ("←/esc", "table"), ("?", "help")]
            }
        } else {
            &[
                ("p", "period"),
                ("g", "group"),
                ("enter", "details / lock"),
                ("r", "refresh"),
                ("?", "help"),
                ("←/esc", "tabs"),
            ]
        };
        render_footer(frame, area, keys, self.theme);
    }
}

fn compact_bar(percent: u8) -> String {
    let filled = (usize::from(percent.min(100)) * BAR_CELLS + 50) / 100;
    let filled = filled.min(BAR_CELLS);
    format!("{}{}", "█".repeat(filled), "░".repeat(BAR_CELLS - filled))
}
