//! Rendering the Usage screen (tab 4) via the responsive shell and the compact
//! telemetry side panel for Account details.

use super::{ControlChoice, CostKind, PreparedDetail, PreparedOverview, TelemetryState, UsageView};
#[cfg(test)]
use crate::tui::testing::RecordedExtents;
use crate::tui::theme::{Theme, ThemeRole};
use crate::tui::view::{
    BodyTracks, FooterBehavior, ResponsiveShellSpec, ShellHints, ShellRegions, ShellSpec,
    ShellSplit, ShellStatus, ShellTier, SpanningBands, TrackOrder, action_line, action_prefix,
    display_width, fit_cells, group_gap, render_clipped_lines, render_keys, render_passive_track,
    render_responsive_shell, render_shell, scroll_offset, wrap_cells,
};
use chrono::{DateTime, NaiveDate, Utc};
use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use toly_core::{
    AccountStatus, AccountTelemetrySummary, ContextOccupancy, ModelBucket, StatusLookup, TokenUsage,
};
use toly_providers::SessionState;
use toly_store::{TelemetryGroupBy, TelemetryGroupStats};

/// Thousands threshold for compact `k` token formatting.
const KILO: u64 = 1_000;
/// Millions threshold for compact `M` token formatting.
const MEGA: u64 = 1_000_000;
/// Left column width for the two summary metric rows in Compact/Laptop.
const METRIC_LEFT_COL_WIDTH: usize = 33;
/// Minimum separator width between left and right summary metrics.
const METRIC_COL_GAP: usize = 3;
/// Percentage width of `Tokens` column in full-screen 4-column totals.
const FULL_TOTAL_COL1_PCT: usize = 24;
/// Percentage width of `Cache hit` column in full-screen 4-column totals.
const FULL_TOTAL_COL2_PCT: usize = 24;
/// Percentage width of `Spend` column in full-screen 4-column totals.
const FULL_TOTAL_COL3_PCT: usize = 30;
/// Minimum width of `Tokens` column in full-screen 4-column totals.
const FULL_TOTAL_MIN_COL1: usize = 16;
/// Minimum width of `Cache hit` column in full-screen 4-column totals.
const FULL_TOTAL_MIN_COL2: usize = 16;
/// Minimum width of `Spend` column in full-screen 4-column totals (`Spend (API-price estimate)`).
const FULL_TOTAL_MIN_COL3: usize = 27;
/// Minimum width of `Sessions` column in full-screen 4-column totals.
const FULL_TOTAL_MIN_COL4: usize = 10;
/// Maximum number of recent daily spend values shown on the overview trend.
const MAX_OVERVIEW_TREND_DAYS: usize = 10;
/// Minimum width of one labelled daily spend column (`Jan 12`).
const MIN_TREND_COL_WIDTH: usize = 6;
/// Minimum gap between labelled daily spend columns.
const MIN_TREND_GAP: usize = 2;
/// Target gap between labelled daily spend columns on Laptop.
const LAPTOP_TREND_GAP: usize = 3;
/// Maximum gap between labelled daily spend columns on full-screen.
const FULL_TREND_MAX_GAP: usize = 7;
/// Seconds per minute for human-readable age formatting.
const SECONDS_PER_MINUTE: i64 = 60;
/// Seconds per hour for human-readable age formatting.
const SECONDS_PER_HOUR: i64 = 3_600;
/// Minimum width of the key column in Compact overview grouped rows.
const GROUP_KEY_MIN_WIDTH: usize = 14;
/// Maximum width of the key column in Compact overview grouped rows.
const GROUP_KEY_MAX_WIDTH: usize = 28;
/// Fixed width consumed by numeric columns in Compact grouped rows.
const GROUP_FIXED_COLS_WIDTH: usize = 34;
/// Minimum width of the group key column in wide overview tables.
const TABLE_KEY_MIN_WIDTH: usize = 12;
/// Gap between columns in Laptop overview tables.
const TABLE_COL_GAP: usize = 3;
/// Gap between columns in full-screen overview tables.
const FULL_TABLE_COL_GAP: usize = 3;
/// Width of `Tokens` column in Laptop group table.
const LAPTOP_TOK_COL_W: usize = 10;
/// Width of `Spend` column in Laptop group table.
const LAPTOP_SPEND_COL_W: usize = 12;
/// Width of `Cache hit` column in Laptop group table.
const LAPTOP_HIT_COL_W: usize = 11;
/// Width of `Tokens` column in full-screen group table.
const FULL_TOK_COL_W: usize = 10;
/// Width of `Spend` column in full-screen group table.
const FULL_SPEND_COL_W: usize = 12;
/// Width of `Cache hit` column in full-screen group table.
const FULL_HIT_COL_W: usize = 11;
/// Width of `Sessions` column in full-screen group table.
const FULL_SESSIONS_COL_W: usize = 10;
/// Width of trailing (`Quota left` / `Turns`) column in full-screen group table.
const FULL_TAIL_COL_W: usize = 12;
/// Left column offset for Laptop two-column selected metrics.
const LAPTOP_METRIC_COL_W: usize = 19;
/// Left column offset for full-screen token breakdown + context header.
const FULL_TOKEN_BLOCK_W: usize = 34;
/// Second token column offset inside full-screen token breakdown.
const FULL_TOKEN_INNER_COL_W: usize = 16;
/// Width of `Turns` column in full-screen recent sessions table.
const FULL_SESSION_TURNS_W: usize = 6;
/// Width of `Cache hit` column in full-screen recent sessions table.
const FULL_SESSION_HIT_W: usize = 9;
/// Width of `Latest context` column in full-screen recent sessions table.
const FULL_SESSION_CTX_W: usize = 18;
/// Minimum width of `Model` column in full-screen recent sessions table.
const FULL_SESSION_MODEL_MIN_W: usize = 16;
/// Minimum remaining rows required in wide preview before showing extra daily spend tail.
const PREVIEW_DAILY_MIN_TAIL_ROWS: usize = 3;
/// Column widths for detail-view daily spend table (`Date`, `Tokens`, `Spend`, `Hit`, `Sess`).
const DETAIL_DAY_COL_W: usize = 10;
const DETAIL_DAY_TOK_W: usize = 10;
const DETAIL_DAY_SPEND_W: usize = 14;
const DETAIL_DAY_HIT_W: usize = 9;
const DETAIL_DAY_SESS_W: usize = 8;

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

/// Formats latest context occupancy as `60.0k/200.0k (30%)`, `60.0k`, or `unknown`.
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

/// Formats latest context occupancy without the trailing percentage for compact table cells.
fn format_context_compact(ctx: Option<ContextOccupancy>) -> String {
    let Some(ctx) = ctx else {
        return "unknown".to_owned();
    };
    let used = compact_tokens(ctx.context_tokens);
    match ctx.context_window {
        Some(win) => format!("{used}/{}", compact_tokens(win)),
        None => used,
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

fn group_column_heading(group_by: TelemetryGroupBy) -> &'static str {
    match group_by {
        TelemetryGroupBy::Provider => "Provider",
        TelemetryGroupBy::Account => "Account",
        TelemetryGroupBy::Model => "Model",
        TelemetryGroupBy::Day => "Day",
        TelemetryGroupBy::Month => "Month",
        TelemetryGroupBy::Mode => "Mode",
    }
}

fn format_short_day(key: &str) -> String {
    NaiveDate::parse_from_str(key, "%Y-%m-%d")
        .map_or_else(|_| key.to_owned(), |d| d.format("%b %-d").to_string())
}

fn format_spend_compact(stats: &TelemetryGroupStats) -> String {
    match CostKind::from_stats(stats) {
        CostKind::Reported(usd) => format!("${usd:.2}"),
        CostKind::Estimate(usd) => format!("~${usd:.2}"),
        CostKind::Unavailable => "unavail".to_owned(),
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum TableSpendMode {
    EstimatedOnly,
    ReportedOnly,
    Mixed,
    Unavailable,
}

impl TableSpendMode {
    fn from_groups(groups: &[TelemetryGroupStats]) -> Self {
        let mut any_reported = false;
        let mut any_estimate = false;
        for row in groups {
            match CostKind::from_stats(row) {
                CostKind::Reported(_) => any_reported = true,
                CostKind::Estimate(_) => any_estimate = true,
                CostKind::Unavailable => {}
            }
        }
        match (any_reported, any_estimate) {
            (true, true) => Self::Mixed,
            (false, true) => Self::EstimatedOnly,
            (true, false) => Self::ReportedOnly,
            (false, false) => Self::Unavailable,
        }
    }

    const fn header(self) -> &'static str {
        match self {
            Self::EstimatedOnly => "Est. spend",
            Self::ReportedOnly | Self::Mixed | Self::Unavailable => "Spend",
        }
    }

    fn format_cell(self, stats: &TelemetryGroupStats) -> String {
        match (self, CostKind::from_stats(stats)) {
            (_, CostKind::Unavailable) => "unavail".to_owned(),
            (Self::Mixed, CostKind::Estimate(usd)) => format!("~${usd:.2}"),
            (_, CostKind::Reported(usd) | CostKind::Estimate(usd)) => format!("${usd:.2}"),
        }
    }
}

fn format_spend_detail(stats: &TelemetryGroupStats) -> String {
    match CostKind::from_stats(stats) {
        CostKind::Reported(usd) => format!("Spend (reported): ${usd:.2}"),
        CostKind::Estimate(usd) => format!("Spend (API-price estimate): ${usd:.2}"),
        CostKind::Unavailable => "Spend: unavailable".to_owned(),
    }
}

fn session_live_prefix(state: SessionState) -> &'static str {
    match state {
        SessionState::Active => "● ",
        SessionState::LikelyActive => "◐ ",
        SessionState::Saved => "",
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
    tracks: BodyTracks,
}

#[cfg(test)]
struct ExtentRecorder<'a>(&'a mut RecordedExtents);

#[cfg(test)]
impl ExtentRecorder<'_> {
    fn record_lines(&mut self, rect: Rect, lines: &[Line<'_>]) {
        for (idx, line) in lines.iter().enumerate() {
            let Ok(offset) = u16::try_from(idx) else {
                break;
            };
            if offset >= rect.height {
                break;
            }
            let plain: String = line.spans.iter().map(|s| s.content.as_ref()).collect();
            let used = display_width(plain.trim_end());
            if used > 0 {
                let w = u16::try_from(used).unwrap_or(rect.width).min(rect.width);
                self.0.record_span(rect.x, rect.y + offset, w);
            }
        }
    }
}

impl TelemetryFrame<'_> {
    pub(in crate::tui) fn render(&self, frame: &mut Frame<'_>, area: Rect) {
        let _ = self.render_internal(
            frame,
            area,
            #[cfg(test)]
            None,
        );
    }

    #[cfg(test)]
    pub(in crate::tui::telemetry) fn render_with_extents(
        &self,
        frame: &mut Frame<'_>,
        area: Rect,
        extents: &mut RecordedExtents,
    ) -> Option<ShellRegions> {
        self.render_internal(frame, area, Some(extents))
    }

    fn render_internal(
        &self,
        frame: &mut Frame<'_>,
        area: Rect,
        #[cfg(test)] extents: Option<&mut RecordedExtents>,
    ) -> Option<ShellRegions> {
        let overview = self.state.prepared_overview(self.now);
        let status_owned = self.build_status(&overview);
        let status = status_owned
            .as_ref()
            .map(|(text, role)| ShellStatus { text, role: *role });

        let Some(tier) = ShellTier::for_area(area) else {
            // Let the common shell render the below-minimum notice consistently.
            let spec = ShellSpec {
                title: "Toly / Usage",
                title_right: None,
                context: "",
                selected_action: None,
                hints: ShellHints::default(),
                status: None,
                split: ShellSplit::SingleColumn,
            };
            let _ = render_shell(frame, area, &spec, self.theme);
            return None;
        };

        let chrome = self.build_chrome(&overview, tier);
        let tracks = if matches!(tier, ShellTier::Compact) {
            BodyTracks::SingleColumn
        } else {
            chrome.tracks
        };
        let content_rows = self.compute_responsive_content_rows(&overview, tier);
        let spec = ResponsiveShellSpec {
            title: &chrome.title,
            title_right: chrome.title_right,
            context: &chrome.context,
            selected_action: chrome.selected_action,
            hints: chrome.hints,
            status,
            tracks,
            bands: SpanningBands::default(),
            footer: FooterBehavior::Responsive { content_rows },
        };
        let regions = render_responsive_shell(frame, area, &spec, self.theme)?;

        if matches!(tier, ShellTier::Compact) {
            self.render_compact_body(
                frame,
                regions.primary,
                &overview,
                #[cfg(test)]
                extents,
            );
        } else {
            self.render_wide_body(
                frame,
                &regions,
                &overview,
                #[cfg(test)]
                extents,
            );
        }

        if self.state.help {
            render_keys(frame, area, KEYS, self.theme);
        }
        Some(regions)
    }

    fn render_compact_body(
        &self,
        frame: &mut Frame<'_>,
        primary: Rect,
        overview: &PreparedOverview,
        #[cfg(test)] extents: Option<&mut RecordedExtents>,
    ) {
        let width = usize::from(primary.width);
        let height = usize::from(primary.height);
        let lines = match &self.state.view {
            UsageView::Overview => self.build_compact_overview_lines(overview, width, height),
            UsageView::Controls { cursor, .. } => self.build_controls_lines(width, height, *cursor),
            UsageView::Detail { key, scroll } => {
                self.build_compact_detail_lines(key, *scroll, width, height, overview)
            }
        };
        render_clipped_lines(frame, primary, &lines);
        #[cfg(test)]
        if let Some(rec) = extents {
            ExtentRecorder(rec).record_lines(primary, &lines);
        }
    }

    fn render_wide_body(
        &self,
        frame: &mut Frame<'_>,
        regions: &ShellRegions,
        overview: &PreparedOverview,
        #[cfg(test)] mut extents: Option<&mut RecordedExtents>,
    ) {
        let pair = regions.tracks;
        let primary = pair.map_or(regions.primary, |t| t.left);
        let supporting = pair.map(|t| t.right);
        let tier = regions.tier;

        let (left_lines, right_heading, right_lines) = match &self.state.view {
            UsageView::Overview => {
                let left = self.build_wide_overview_left_lines(
                    overview,
                    tier,
                    usize::from(primary.width),
                    usize::from(primary.height),
                );
                let (heading, right) = supporting.map_or((None, Vec::new()), |rect| {
                    self.build_wide_overview_right_lines(
                        overview,
                        tier,
                        usize::from(rect.width),
                        usize::from(rect.height),
                    )
                });
                (left, heading, right)
            }
            UsageView::Controls { cursor, .. } => {
                let left = self.build_controls_lines(
                    usize::from(primary.width),
                    usize::from(primary.height),
                    *cursor,
                );
                let right = supporting.map_or_else(Vec::new, |rect| {
                    self.build_controls_explanation_lines(*cursor, usize::from(rect.width))
                });
                (left, Some("Period and grouping".to_owned()), right)
            }
            UsageView::Detail { key, scroll } => {
                let (left, right) = self
                    .build_wide_detail_tracks(key, *scroll, tier, primary, supporting, overview);
                (
                    left,
                    (!right.is_empty()).then(|| "Recent sessions".to_owned()),
                    right,
                )
            }
        };

        render_clipped_lines(frame, primary, &left_lines);
        #[cfg(test)]
        if let Some(ref mut rec) = extents {
            ExtentRecorder(rec).record_lines(primary, &left_lines);
        }
        if let Some(right_rect) = supporting
            && (!right_lines.is_empty() || right_heading.is_some())
        {
            render_passive_track(
                frame,
                right_rect,
                right_heading.as_deref(),
                &right_lines,
                self.theme,
            );
            #[cfg(test)]
            if let Some(ref mut rec) = extents {
                let mut combined = Vec::new();
                if let Some(h) = right_heading {
                    combined.push(Line::raw(h));
                }
                combined.extend(right_lines);
                ExtentRecorder(rec).record_lines(right_rect, &combined);
            }
        }
    }

    fn build_chrome(&self, overview: &PreparedOverview, tier: ShellTier) -> FrameChrome<'_> {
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
                    context: self.build_context(tier),
                    selected_action,
                    hints: ShellHints {
                        esc_label: Some("Back"),
                        menu: true,
                        help: true,
                        secondary,
                        override_mode: self.state.help.then_some(HELP_OVERRIDE_HINTS),
                    },
                    tracks: BodyTracks::TwoTracks(TrackOrder::WiderFirst),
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
                    tracks: BodyTracks::TwoTracks(TrackOrder::NarrowerFirst),
                }
            }
            UsageView::Detail { key, .. } => FrameChrome {
                title: format!("Toly / Usage / {key}"),
                title_right: self.state.refreshing.then_some("Refreshing…"),
                context: self.build_context(tier),
                selected_action: None,
                hints: ShellHints {
                    esc_label: Some("Back"),
                    menu: true,
                    help: true,
                    secondary: DETAIL_SECONDARY_HINTS,
                    override_mode: self.state.help.then_some(HELP_OVERRIDE_HINTS),
                },
                tracks: BodyTracks::TwoTracks(TrackOrder::WiderFirst),
            },
        }
    }

    fn build_context(&self, tier: ShellTier) -> String {
        let mut parts = vec![
            self.state.period.context_label().to_owned(),
            format_group_label(self.state.group_by),
        ];
        if let Some(account) = &self.state.scoped_account {
            parts.push(format!("Account {account}"));
        } else if !matches!(tier, ShellTier::Compact) {
            parts.push("All accounts".to_owned());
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

    fn compute_responsive_content_rows(&self, overview: &PreparedOverview, tier: ShellTier) -> u16 {
        let rows = match &self.state.view {
            UsageView::Overview => {
                if matches!(tier, ShellTier::Compact) {
                    let daily_rows = 1usize;
                    let groups_rows = overview.report.groups.len().max(1);
                    return u16::try_from(2 + 1 + daily_rows + 1 + groups_rows + 2)
                        .unwrap_or(u16::MAX);
                }
                let daily_rows = if overview.daily_series.groups.is_empty() {
                    2usize
                } else {
                    3usize
                };
                let groups_rows = if overview.report.groups.is_empty() {
                    1usize
                } else {
                    1 + overview.report.groups.len()
                };
                // 2 totals + 1 gap + daily + 1 gap + groups + 1 gap + 1 controls row
                let left_natural = 2 + 1 + daily_rows + 1 + groups_rows + 2;
                let right_natural =
                    if let Some(row) = overview.report.groups.get(self.state.selected_row) {
                        let detail = self.state.prepared_detail(&row.key, self.now);
                        let extra_reasoning = usize::from(row.usage.reasoning_output > 0);
                        let extra_autocompact = usize::from(
                            row.brt_triggered_count > 0
                                || row.brt_advised_count > 0
                                || row.brt_defer_count > 0,
                        );
                        match tier {
                            ShellTier::Compact => 0,
                            ShellTier::Laptop => {
                                let quota_row =
                                    usize::from(self.state.group_by == TelemetryGroupBy::Account);
                                9 + extra_reasoning + extra_autocompact + quota_row
                            }
                            ShellTier::FullScreen => {
                                let sessions_block = if detail.recent_sessions.is_empty() {
                                    2
                                } else {
                                    2 + detail.recent_sessions.len()
                                };
                                // 1 heading + 3 token/ctx + 1 gap + 2 turns/saved + 1 gap + sessions
                                8 + extra_reasoning + extra_autocompact + sessions_block
                            }
                        }
                    } else {
                        8
                    };
                left_natural.max(right_natural)
            }
            UsageView::Controls { .. } => self.control_entries_count(),
            UsageView::Detail { key, .. } => {
                if matches!(tier, ShellTier::Compact) {
                    return 1;
                }
                if let Some(row) = overview.report.groups.iter().find(|g| g.key == *key) {
                    let detail = self.state.prepared_detail(&row.key, self.now);
                    let left = self.detail_left_natural_rows(row, &detail);
                    let right = 1 + detail.recent_sessions.len().max(1) + 1;
                    left.max(right)
                } else {
                    2
                }
            }
        };
        u16::try_from(rows).unwrap_or(u16::MAX)
    }

    fn control_entries_count(&self) -> usize {
        let choices = self.state.control_choices();
        let has_scope = choices.iter().any(|c| matches!(c, ControlChoice::Scope(_)));
        // "Period" + choices + gap + "Group by" + optional (gap + "Account scope")
        1 + choices.len() + 2 + usize::from(has_scope) * 2
    }

    fn detail_left_natural_rows(
        &self,
        row: &TelemetryGroupStats,
        detail: &PreparedDetail,
    ) -> usize {
        let mut count = 1 + 5; // heading + spend + cache + tokens + sessions/turns + peak/latest
        if row.usage.reasoning_output > 0 {
            count += 1;
        }
        if row.peak_context_tokens > 0 {
            count += 1;
        }
        if row.brt_triggered_count > 0 || row.brt_advised_count > 0 || row.brt_defer_count > 0 {
            count += 1;
        }
        if detail.avg_ttft_ms.is_some() {
            count += 1;
        }
        if detail.sessions_scanned.is_some() {
            count += 1;
        }
        if self.state.group_by == TelemetryGroupBy::Account
            && self.account_quota_label(&row.key).is_some()
        {
            count += 1;
        }
        if !detail.daily_series.groups.is_empty() {
            count += 3 + detail.daily_series.groups.len();
        }
        count
    }

    // ---------------------------------------------------------------------
    // Compact (80x24) overview
    // ---------------------------------------------------------------------

    fn build_compact_overview_lines(
        &self,
        overview: &PreparedOverview,
        width: usize,
        height: usize,
    ) -> Vec<Line<'static>> {
        if height == 0 || width == 0 {
            return Vec::new();
        }
        let mut lines: Vec<Line<'static>> = Vec::with_capacity(height);
        lines.extend(self.summary_metric_lines(overview, width));
        lines.push(group_gap());
        lines.push(self.compact_daily_trend_line(overview, width));
        lines.push(group_gap());

        let list_room = height.saturating_sub(lines.len());
        if list_room > 0 {
            lines.extend(self.compact_overview_list_lines(overview, width, list_room));
        }
        lines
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

    fn compact_daily_trend_line(&self, overview: &PreparedOverview, width: usize) -> Line<'static> {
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

    fn compact_overview_list_lines(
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
            lines.push(self.compact_group_row_line(row, selected, width));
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

    fn compact_group_row_line(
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

    // ---------------------------------------------------------------------
    // Laptop (120x40) and FullScreen (200x55) overview: wider left track
    // ---------------------------------------------------------------------

    fn build_wide_overview_left_lines(
        &self,
        overview: &PreparedOverview,
        tier: ShellTier,
        width: usize,
        height: usize,
    ) -> Vec<Line<'static>> {
        if width == 0 || height == 0 {
            return Vec::new();
        }
        let mut lines: Vec<Line<'static>> = Vec::with_capacity(height);

        // 1. Four totals with deltas.
        if matches!(tier, ShellTier::FullScreen) {
            lines.extend(self.full_screen_totals_lines(overview, width));
        } else {
            lines.extend(self.summary_metric_lines(overview, width));
        }
        lines.push(group_gap());

        // 2. Labelled daily values.
        lines.extend(self.labelled_daily_trend_lines(overview, tier, width));
        lines.push(group_gap());

        // 3. Aligned comparison groups + `Period and grouping` row.
        let list_room = height.saturating_sub(lines.len());
        if list_room > 0 {
            lines.extend(self.wide_overview_table_lines(overview, tier, width, list_room));
        }
        lines
    }

    fn full_screen_totals_lines(
        &self,
        overview: &PreparedOverview,
        width: usize,
    ) -> [Line<'static>; 2] {
        let totals = &overview.report.totals;
        let c1 = (width * FULL_TOTAL_COL1_PCT / 100).max(FULL_TOTAL_MIN_COL1);
        let c2 = (width * FULL_TOTAL_COL2_PCT / 100).max(FULL_TOTAL_MIN_COL2);
        let c3 = (width * FULL_TOTAL_COL3_PCT / 100).max(FULL_TOTAL_MIN_COL3);
        let c4 = width.saturating_sub(c1 + c2 + c3).max(FULL_TOTAL_MIN_COL4);

        let (spend_label, spend_val, spend_style) = match CostKind::from_stats(totals) {
            CostKind::Reported(usd) => (
                "Spend (reported)",
                format!("${usd:.2}"),
                self.theme.role(ThemeRole::Healthy),
            ),
            CostKind::Estimate(usd) => (
                "Spend (API-price estimate)",
                format!("${usd:.2}"),
                self.theme.role(ThemeRole::Healthy),
            ),
            CostKind::Unavailable => (
                "Spend",
                "unavailable".to_owned(),
                self.theme.role(ThemeRole::Supporting),
            ),
        };

        let supporting = self.theme.role(ThemeRole::Supporting);
        let h1 = pad_cell_span("Tokens", c1, supporting);
        let h2 = pad_cell_span("Cache hit", c2, supporting);
        let h3 = pad_cell_span(spend_label, c3, supporting);
        let h4 = Span::styled(fit_cells("Sessions", c4), supporting);
        let header = Line::from(vec![h1.0, h1.1, h2.0, h2.1, h3.0, h3.1, h4]);

        let tokens_val = compact_tokens(totals.usage.total_tokens());
        let hit_val = format_hit(&totals.usage);
        let sessions_val = totals.sessions.to_string();

        let v1 = format_value_delta_col(
            &tokens_val,
            overview.tokens_delta.as_deref(),
            c1,
            self.theme.role(ThemeRole::Ink),
            supporting,
            true,
        );
        let v2 = format_value_delta_col(
            &hit_val,
            overview.hit_delta.as_deref(),
            c2,
            hit_style(&totals.usage, self.theme),
            supporting,
            true,
        );
        let v3 = format_value_delta_col(
            &spend_val,
            overview.spend_delta.as_deref(),
            c3,
            spend_style,
            supporting,
            true,
        );
        let v4 = format_value_delta_col(
            &sessions_val,
            overview.sessions_delta.as_deref(),
            c4,
            self.theme.role(ThemeRole::Action),
            supporting,
            false,
        );

        let mut val_spans = Vec::new();
        val_spans.extend(v1);
        val_spans.extend(v2);
        val_spans.extend(v3);
        val_spans.extend(v4);

        [header, Line::from(val_spans)]
    }

    fn labelled_daily_trend_lines(
        &self,
        overview: &PreparedOverview,
        tier: ShellTier,
        width: usize,
    ) -> Vec<Line<'static>> {
        let is_est = CostKind::from_stats(&overview.report.totals).is_estimate();
        let heading = if is_est {
            "Daily spend (USD, est.)"
        } else {
            "Daily spend (USD)"
        };
        let heading_line = Line::styled(
            fit_cells(heading, width),
            self.theme.role(ThemeRole::Ink).add_modifier(Modifier::BOLD),
        );

        let days = &overview.daily_series.groups;
        if days.is_empty() {
            let empty_text = if self.state.has_any_samples() {
                "no samples in period"
            } else {
                "no samples"
            };
            return vec![
                heading_line,
                Line::styled(
                    fit_cells(empty_text, width),
                    self.theme.role(ThemeRole::Supporting),
                ),
            ];
        }

        let entries: Vec<(String, String, bool)> = days
            .iter()
            .map(|day| {
                let label = format_short_day(&day.key);
                let (val, missing) = match CostKind::from_stats(day) {
                    CostKind::Reported(v) | CostKind::Estimate(v) => (format!("{v:.2}"), false),
                    CostKind::Unavailable => ("n/a".to_owned(), true),
                };
                (label, val, missing)
            })
            .collect();

        let mut kept: Vec<(String, String, bool, usize)> = Vec::new();
        let mut used = 0usize;
        for (label, val, missing) in entries.into_iter().rev().take(MAX_OVERVIEW_TREND_DAYS) {
            let col_w = display_width(&label)
                .max(display_width(&val))
                .max(MIN_TREND_COL_WIDTH);
            let sep = if kept.is_empty() { 0 } else { MIN_TREND_GAP };
            if used + sep + col_w > width {
                break;
            }
            kept.push((label, val, missing, col_w));
            used += sep + col_w;
        }
        kept.reverse();

        if kept.is_empty() {
            return vec![heading_line, self.compact_daily_trend_line(overview, width)];
        }

        let sum_cols: usize = kept.iter().map(|(_, _, _, w)| *w).sum();
        let gap = if kept.len() <= 1 {
            0
        } else {
            let max_gap = if matches!(tier, ShellTier::FullScreen) {
                FULL_TREND_MAX_GAP
            } else {
                LAPTOP_TREND_GAP
            };
            (width.saturating_sub(sum_cols) / (kept.len() - 1)).clamp(MIN_TREND_GAP, max_gap)
        };
        let sep_str = " ".repeat(gap);

        let mut label_spans = Vec::with_capacity(kept.len() * 2);
        let mut val_spans = Vec::with_capacity(kept.len() * 2);
        let supporting = self.theme.role(ThemeRole::Supporting);
        let ink = self.theme.role(ThemeRole::Ink);

        for (idx, (label, val, missing, col_w)) in kept.iter().enumerate() {
            if idx > 0 {
                label_spans.push(Span::raw(sep_str.clone()));
                val_spans.push(Span::raw(sep_str.clone()));
            }
            let lbl_fit = fit_cells(label, *col_w);
            let lbl_pad = " ".repeat(col_w.saturating_sub(display_width(&lbl_fit)));
            label_spans.push(Span::styled(format!("{lbl_fit}{lbl_pad}"), supporting));

            let val_fit = fit_cells(val, *col_w);
            let val_pad = " ".repeat(col_w.saturating_sub(display_width(&val_fit)));
            let style = if *missing { supporting } else { ink };
            val_spans.push(Span::styled(format!("{val_pad}{val_fit}"), style));
        }

        vec![heading_line, Line::from(label_spans), Line::from(val_spans)]
    }

    fn wide_overview_table_lines(
        &self,
        overview: &PreparedOverview,
        tier: ShellTier,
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

        let spend_mode = TableSpendMode::from_groups(groups);
        let has_header = room >= 2;
        let reserve_controls = usize::from(room >= 4) * 2;
        let group_room = room
            .saturating_sub(usize::from(has_header) + reserve_controls)
            .max(1);

        if has_header {
            lines.push(self.wide_group_header_line(tier, spend_mode, width));
        }

        let focus_idx = if on_controls_row {
            groups.len().saturating_sub(1)
        } else {
            self.state.selected_row.min(groups.len() - 1)
        };
        let offset = scroll_offset(focus_idx, group_room);

        for (idx, row) in groups.iter().enumerate().skip(offset).take(group_room) {
            let selected = !on_controls_row && idx == self.state.selected_row;
            lines.push(self.wide_group_row_line(row, selected, tier, spend_mode, width));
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

    fn wide_group_header_line(
        &self,
        tier: ShellTier,
        spend_mode: TableSpendMode,
        width: usize,
    ) -> Line<'static> {
        let prefix = action_prefix(false);
        let body_budget = width.saturating_sub(display_width(prefix));
        let col_name = group_column_heading(self.state.group_by);
        let text = match tier {
            ShellTier::FullScreen => {
                let fixed = FULL_TABLE_COL_GAP * 5
                    + FULL_TOK_COL_W
                    + FULL_SPEND_COL_W
                    + FULL_HIT_COL_W
                    + FULL_SESSIONS_COL_W
                    + FULL_TAIL_COL_W;
                let key_w = body_budget.saturating_sub(fixed).max(TABLE_KEY_MIN_WIDTH);
                let tail_hdr = if self.state.group_by == TelemetryGroupBy::Account {
                    "Quota left"
                } else {
                    "Turns"
                };
                let gap = " ".repeat(FULL_TABLE_COL_GAP);
                format!(
                    "{col_name:<key_w$}{gap}{tok:>FULL_TOK_COL_W$}{gap}{spend:>FULL_SPEND_COL_W$}{gap}{hit:>FULL_HIT_COL_W$}{gap}{sess:>FULL_SESSIONS_COL_W$}{gap}{tail_hdr:>FULL_TAIL_COL_W$}",
                    tok = "Tokens",
                    spend = spend_mode.header(),
                    hit = "Cache hit",
                    sess = "Sessions",
                )
            }
            ShellTier::Laptop | ShellTier::Compact => {
                let fixed =
                    TABLE_COL_GAP * 3 + LAPTOP_TOK_COL_W + LAPTOP_SPEND_COL_W + LAPTOP_HIT_COL_W;
                let key_w = body_budget.saturating_sub(fixed).max(TABLE_KEY_MIN_WIDTH);
                let gap = " ".repeat(TABLE_COL_GAP);
                format!(
                    "{col_name:<key_w$}{gap}{tok:>LAPTOP_TOK_COL_W$}{gap}{spend:>LAPTOP_SPEND_COL_W$}{gap}{hit:>LAPTOP_HIT_COL_W$}",
                    tok = "Tokens",
                    spend = spend_mode.header(),
                    hit = "Cache hit",
                )
            }
        };
        let fitted = fit_cells(&text, body_budget);
        Line::styled(
            format!("{prefix}{fitted}"),
            self.theme.role(ThemeRole::Supporting),
        )
    }

    fn wide_group_row_line(
        &self,
        row: &TelemetryGroupStats,
        selected: bool,
        tier: ShellTier,
        spend_mode: TableSpendMode,
        width: usize,
    ) -> Line<'static> {
        let prefix = action_prefix(selected);
        let body_budget = width.saturating_sub(display_width(prefix));
        let tokens = compact_tokens(row.usage.total_tokens());
        let spend = spend_mode.format_cell(row);
        let hit = format_hit(&row.usage);

        let text = match tier {
            ShellTier::FullScreen => {
                let fixed = FULL_TABLE_COL_GAP * 5
                    + FULL_TOK_COL_W
                    + FULL_SPEND_COL_W
                    + FULL_HIT_COL_W
                    + FULL_SESSIONS_COL_W
                    + FULL_TAIL_COL_W;
                let key_w = body_budget.saturating_sub(fixed).max(TABLE_KEY_MIN_WIDTH);
                let key = fit_cells(&row.key, key_w);
                let key_pad = " ".repeat(key_w.saturating_sub(display_width(&key)));
                let tail = if self.state.group_by == TelemetryGroupBy::Account {
                    self.account_quota_table_cell(&row.key)
                } else {
                    row.turns.to_string()
                };
                let gap = " ".repeat(FULL_TABLE_COL_GAP);
                format!(
                    "{key}{key_pad}{gap}{tokens:>FULL_TOK_COL_W$}{gap}{spend:>FULL_SPEND_COL_W$}{gap}{hit:>FULL_HIT_COL_W$}{gap}{sess:>FULL_SESSIONS_COL_W$}{gap}{tail:>FULL_TAIL_COL_W$}",
                    sess = row.sessions,
                )
            }
            ShellTier::Laptop | ShellTier::Compact => {
                let fixed =
                    TABLE_COL_GAP * 3 + LAPTOP_TOK_COL_W + LAPTOP_SPEND_COL_W + LAPTOP_HIT_COL_W;
                let key_w = body_budget.saturating_sub(fixed).max(TABLE_KEY_MIN_WIDTH);
                let key = fit_cells(&row.key, key_w);
                let key_pad = " ".repeat(key_w.saturating_sub(display_width(&key)));
                let gap = " ".repeat(TABLE_COL_GAP);
                format!(
                    "{key}{key_pad}{gap}{tokens:>LAPTOP_TOK_COL_W$}{gap}{spend:>LAPTOP_SPEND_COL_W$}{gap}{hit:>LAPTOP_HIT_COL_W$}"
                )
            }
        };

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

    fn account_quota_table_cell(&self, key: &str) -> String {
        let Ok(account_id) = key.parse::<toly_core::AccountId>() else {
            return "Unknown".to_owned();
        };
        let Some(status) = self.statuses.status_for(&account_id) else {
            return "Unknown".to_owned();
        };
        if status.needs_login() {
            return "login!".to_owned();
        }
        let bucket = ModelBucket::default_bucket();
        if let Some(remaining) = status.lowest_remaining_percent(&bucket, self.now) {
            return format!("{}%", remaining.value());
        }
        "Unknown".to_owned()
    }

    // ---------------------------------------------------------------------
    // Laptop and FullScreen overview: narrower right track (selected metrics)
    // ---------------------------------------------------------------------

    fn build_wide_overview_right_lines(
        &self,
        overview: &PreparedOverview,
        tier: ShellTier,
        width: usize,
        height: usize,
    ) -> (Option<String>, Vec<Line<'static>>) {
        let Some(row) = overview.report.groups.get(self.state.selected_row) else {
            return (
                Some("Period and grouping".to_owned()),
                self.controls_summary_lines(),
            );
        };
        let detail = self.state.prepared_detail(&row.key, self.now);
        let heading = Some(row.key.clone());
        let body_budget = height.saturating_sub(1);
        let lines = match tier {
            ShellTier::FullScreen => {
                self.build_full_screen_selected_lines(row, &detail, width, body_budget)
            }
            ShellTier::Laptop | ShellTier::Compact => {
                self.build_laptop_selected_lines(row, &detail, width, body_budget)
            }
        };
        (heading, lines)
    }

    fn controls_summary_lines(&self) -> Vec<Line<'static>> {
        let supporting = self.theme.role(ThemeRole::Supporting);
        let ink = self.theme.role(ThemeRole::Ink);
        let mut lines = vec![
            Line::from(vec![
                Span::styled("Period: ", supporting),
                Span::styled(self.state.period.context_label().to_owned(), ink),
            ]),
            Line::from(vec![
                Span::styled("Group:  ", supporting),
                Span::styled(format_group_label(self.state.group_by), ink),
            ]),
            Line::from(vec![
                Span::styled("Scope:  ", supporting),
                Span::styled(
                    self.state
                        .scoped_account
                        .as_ref()
                        .map_or("All accounts", toly_core::AccountId::as_str)
                        .to_owned(),
                    ink,
                ),
            ]),
            group_gap(),
            Line::styled("Periods: Today, 7d, 30d, All", supporting),
            Line::styled(
                "Groupings: provider, account, model, day, month, mode",
                supporting,
            ),
            group_gap(),
            Line::styled("Press Enter or f to change.", supporting),
        ];
        if self.state.refresh_error.is_some() {
            lines.push(Line::styled(
                "Cached view retained after failed refresh.",
                self.theme.role(ThemeRole::Failure),
            ));
        }
        lines
    }

    fn build_laptop_selected_lines(
        &self,
        row: &TelemetryGroupStats,
        detail: &PreparedDetail,
        width: usize,
        room: usize,
    ) -> Vec<Line<'static>> {
        let supporting = self.theme.role(ThemeRole::Supporting);
        let ink = self.theme.role(ThemeRole::Ink);
        let peak_str = if row.peak_context_tokens > 0 {
            compact_tokens(row.peak_context_tokens)
        } else {
            "unknown".to_owned()
        };
        let ttft_str = detail
            .avg_ttft_ms
            .map_or_else(|| "unknown".to_owned(), |ms| format!("{ms}ms"));

        let mut lines = vec![
            Line::styled("Token breakdown", supporting),
            format_kv_pair_line(
                "Read",
                &compact_tokens(row.usage.cache_read),
                "New",
                &compact_tokens(row.usage.uncached_input),
                LAPTOP_METRIC_COL_W,
                supporting,
                ink,
            ),
            format_kv_pair_line(
                "Write",
                &compact_tokens(row.usage.cache_write_total()),
                "Out",
                &compact_tokens(row.usage.output),
                LAPTOP_METRIC_COL_W,
                supporting,
                ink,
            ),
        ];
        if row.usage.reasoning_output > 0 {
            lines.push(Line::from(vec![
                Span::styled("Reasoning ", supporting),
                Span::styled(compact_tokens(row.usage.reasoning_output), ink),
            ]));
        }
        lines.push(group_gap());
        lines.push(format_kv_pair_line(
            "Sessions",
            &row.sessions.to_string(),
            "Turns",
            &row.turns.to_string(),
            LAPTOP_METRIC_COL_W,
            supporting,
            ink,
        ));
        lines.push(format_kv_pair_line(
            "Compactions",
            &row.compactions.to_string(),
            "Peak",
            &peak_str,
            LAPTOP_METRIC_COL_W,
            supporting,
            ink,
        ));
        lines.push(Line::from(vec![
            Span::styled("Latest context  ", supporting),
            Span::styled(format_context(detail.latest_context), ink),
        ]));
        lines.push(Line::from(vec![
            Span::styled("Average TTFT    ", supporting),
            Span::styled(ttft_str, ink),
        ]));
        if row.brt_triggered_count > 0 || row.brt_advised_count > 0 || row.brt_defer_count > 0 {
            lines.push(Line::styled(
                format!(
                    "Autocompact  {} trig, {} adv, {} def",
                    row.brt_triggered_count, row.brt_advised_count, row.brt_defer_count
                ),
                supporting,
            ));
        }
        if self.state.group_by == TelemetryGroupBy::Account
            && let Some(quota) = self.account_quota_label(&row.key)
        {
            lines.push(Line::from(vec![
                Span::styled("Quota           ", supporting),
                Span::styled(quota, ink),
            ]));
        }

        // Use additional height (when the left table expands `track.height`) for real sessions and daily spend.
        self.append_laptop_sessions_and_daily(detail, room, width, &mut lines);
        lines
    }

    fn append_laptop_sessions_and_daily(
        &self,
        detail: &PreparedDetail,
        room: usize,
        width: usize,
        lines: &mut Vec<Line<'static>>,
    ) {
        let ink = self.theme.role(ThemeRole::Ink);
        let remaining = room.saturating_sub(lines.len());
        if remaining >= 3 && !detail.recent_sessions.is_empty() {
            lines.push(group_gap());
            lines.push(Line::styled(
                "Recent sessions",
                ink.add_modifier(Modifier::BOLD),
            ));
            let take_sessions = remaining.saturating_sub(2);
            for ses in detail.recent_sessions.iter().take(take_sessions) {
                let live = session_live_prefix(ses.live_state);
                let model = ses.model.as_deref().unwrap_or("unknown");
                let text = format!(
                    "{live}{model}  {}t  {}  {}",
                    ses.turns,
                    format_hit(&ses.usage),
                    format_context_compact(ses.latest_context)
                );
                lines.push(Line::styled(fit_cells(&text, width), ink));
            }
        }
        let remaining_after_sessions = room.saturating_sub(lines.len());
        if remaining_after_sessions >= PREVIEW_DAILY_MIN_TAIL_ROWS
            && !detail.daily_series.groups.is_empty()
        {
            self.append_compact_daily_tail(detail, remaining_after_sessions, width, lines);
        }
    }

    fn build_full_screen_selected_lines(
        &self,
        row: &TelemetryGroupStats,
        detail: &PreparedDetail,
        width: usize,
        room: usize,
    ) -> Vec<Line<'static>> {
        let supporting = self.theme.role(ThemeRole::Supporting);
        let ink = self.theme.role(ThemeRole::Ink);
        let peak_str = if row.peak_context_tokens > 0 {
            compact_tokens(row.peak_context_tokens)
        } else {
            "unknown".to_owned()
        };
        let ttft_str = detail
            .avg_ttft_ms
            .map_or_else(|| "unknown".to_owned(), |ms| format!("{ms}ms"));

        let hdr_pad = " ".repeat(FULL_TOKEN_BLOCK_W.saturating_sub("Token breakdown".len()));
        let mut lines = vec![Line::styled(
            format!("Token breakdown{hdr_pad}Context"),
            supporting,
        )];

        let row1_left = format_kv_pair_text(
            "Read",
            &compact_tokens(row.usage.cache_read),
            "New",
            &compact_tokens(row.usage.uncached_input),
            FULL_TOKEN_INNER_COL_W,
        );
        let row1_pad = " ".repeat(FULL_TOKEN_BLOCK_W.saturating_sub(display_width(&row1_left)));
        lines.push(Line::styled(
            format!("{row1_left}{row1_pad}Peak     {peak_str}"),
            ink,
        ));

        let row2_left = format_kv_pair_text(
            "Write",
            &compact_tokens(row.usage.cache_write_total()),
            "Out",
            &compact_tokens(row.usage.output),
            FULL_TOKEN_INNER_COL_W,
        );
        let row2_pad = " ".repeat(FULL_TOKEN_BLOCK_W.saturating_sub(display_width(&row2_left)));
        lines.push(Line::styled(
            format!(
                "{row2_left}{row2_pad}Latest   {}",
                format_context(detail.latest_context)
            ),
            ink,
        ));

        if row.usage.reasoning_output > 0 {
            lines.push(Line::from(vec![
                Span::styled("Reasoning ", supporting),
                Span::styled(compact_tokens(row.usage.reasoning_output), ink),
            ]));
        }

        lines.push(group_gap());
        lines.push(Line::from(vec![
            Span::styled("Turns ", supporting),
            Span::styled(format!("{}    ", row.turns), ink),
            Span::styled("Compactions ", supporting),
            Span::styled(format!("{}    ", row.compactions), ink),
            Span::styled("Average TTFT ", supporting),
            Span::styled(ttft_str, ink),
        ]));

        self.append_full_screen_savings_and_autocompact(row, &mut lines);
        lines.push(group_gap());
        lines.push(Line::styled(
            "Recent sessions",
            ink.add_modifier(Modifier::BOLD),
        ));
        let take_sessions = room.saturating_sub(lines.len().saturating_add(1));
        lines.extend(self.build_full_screen_session_table_lines(detail, width, 0, take_sessions));

        let remaining_after = room.saturating_sub(lines.len());
        if remaining_after >= PREVIEW_DAILY_MIN_TAIL_ROWS && !detail.daily_series.groups.is_empty()
        {
            self.append_compact_daily_tail(detail, remaining_after, width, &mut lines);
        }
        lines
    }

    fn append_full_screen_savings_and_autocompact(
        &self,
        row: &TelemetryGroupStats,
        lines: &mut Vec<Line<'static>>,
    ) {
        let supporting = self.theme.role(ThemeRole::Supporting);
        let ink = self.theme.role(ThemeRole::Ink);
        if row.total_saved_usd() > 0.0 || CostKind::from_stats(row) != CostKind::Unavailable {
            let mut spans = vec![
                Span::styled("Cache saved (estimate) ", supporting),
                Span::styled(
                    format!("${:.2}", row.total_saved_usd()),
                    self.theme.role(ThemeRole::Healthy),
                ),
            ];
            if let CostKind::Reported(usd) = CostKind::from_stats(row) {
                spans.push(Span::styled("    Reported ", supporting));
                spans.push(Span::styled(format!("${usd:.2}"), ink));
            }
            lines.push(Line::from(spans));
        }

        if row.brt_triggered_count > 0 || row.brt_advised_count > 0 || row.brt_defer_count > 0 {
            lines.push(Line::styled(
                format!(
                    "Autocompact: {} triggered, {} advised, {} deferred (+${:.2} potential)",
                    row.brt_triggered_count,
                    row.brt_advised_count,
                    row.brt_defer_count,
                    row.total_potential_saved_usd(),
                ),
                supporting,
            ));
        }
    }

    fn build_full_screen_session_table_lines(
        &self,
        detail: &PreparedDetail,
        width: usize,
        scroll: usize,
        max_rows: usize,
    ) -> Vec<Line<'static>> {
        let supporting = self.theme.role(ThemeRole::Supporting);
        let ink = self.theme.role(ThemeRole::Ink);
        if detail.recent_sessions.is_empty() {
            return vec![Line::styled(
                "No sessions recorded in this period.",
                supporting,
            )];
        }
        let fixed = FULL_SESSION_TURNS_W + FULL_SESSION_HIT_W + FULL_SESSION_CTX_W + 7;
        let model_w = width.saturating_sub(fixed).max(FULL_SESSION_MODEL_MIN_W);
        let mut out = vec![Line::styled(
            format!(
                "{:<model_w$}  {:>FULL_SESSION_TURNS_W$}  {:>FULL_SESSION_HIT_W$}   {:<FULL_SESSION_CTX_W$}",
                "Model", "Turns", "Cache hit", "Latest context",
            ),
            supporting,
        )];
        let max_scroll = detail.recent_sessions.len().saturating_sub(max_rows.max(1));
        let offset = scroll.min(max_scroll);
        for ses in detail.recent_sessions.iter().skip(offset).take(max_rows) {
            let live = session_live_prefix(ses.live_state);
            let raw_model = format!("{live}{}", ses.model.as_deref().unwrap_or("unknown"));
            let model = fit_cells(&raw_model, model_w);
            let model_pad = " ".repeat(model_w.saturating_sub(display_width(&model)));
            let hit = format_hit(&ses.usage);
            let ctx = format_context_compact(ses.latest_context);
            out.push(Line::styled(
                format!(
                    "{model}{model_pad}  {:>FULL_SESSION_TURNS_W$}  {:>FULL_SESSION_HIT_W$}   {ctx}",
                    ses.turns, hit,
                ),
                ink,
            ));
        }
        out
    }

    fn append_compact_daily_tail(
        &self,
        detail: &PreparedDetail,
        room: usize,
        width: usize,
        lines: &mut Vec<Line<'static>>,
    ) {
        let take_days = room.saturating_sub(2);
        if take_days == 0 {
            return;
        }
        lines.push(group_gap());
        lines.push(Line::styled(
            "Daily spend (USD)",
            self.theme.role(ThemeRole::Ink).add_modifier(Modifier::BOLD),
        ));
        let start = detail.daily_series.groups.len().saturating_sub(take_days);
        for day in &detail.daily_series.groups[start..] {
            let cost = match CostKind::from_stats(day) {
                CostKind::Reported(v) => format!("${v:.2}"),
                CostKind::Estimate(v) => format!("${v:.2} (est.)"),
                CostKind::Unavailable => "unavailable".to_owned(),
            };
            let text = format!("{} · {cost}", day.key);
            lines.push(Line::styled(
                fit_cells(&text, width),
                self.theme.role(ThemeRole::Supporting),
            ));
        }
    }

    // ---------------------------------------------------------------------
    // Controls sheet (`f`)
    // ---------------------------------------------------------------------

    fn build_controls_lines(
        &self,
        width: usize,
        height: usize,
        cursor: usize,
    ) -> Vec<Line<'static>> {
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
        let room = height.max(1);
        let offset = scroll_offset(selected_entry, room);
        entries
            .into_iter()
            .skip(offset)
            .take(room)
            .map(|(_, line)| line)
            .collect()
    }

    fn build_controls_explanation_lines(&self, cursor: usize, width: usize) -> Vec<Line<'static>> {
        let choices = self.state.control_choices();
        let supporting = self.theme.role(ThemeRole::Supporting);
        let ink = self.theme.role(ThemeRole::Ink);
        let highlighted = choices.get(cursor).map_or_else(
            || "Select an option.".to_owned(),
            |choice| match choice {
                ControlChoice::Period(p) => format!(
                    "Period: {} — compares totals and deltas against the preceding equal window.",
                    p.context_label()
                ),
                ControlChoice::GroupBy(g) => format!(
                    "Group by: {} — aligns spend, tokens, cache hit, and sessions per {}.",
                    g.as_str(),
                    g.as_str()
                ),
                ControlChoice::Scope(None) => {
                    "Scope: All accounts — aggregates across every configured account.".to_owned()
                }
                ControlChoice::Scope(Some(id)) => {
                    format!(
                        "Scope: Account {id} — restricts totals, daily trend, and groups to {id}."
                    )
                }
            },
        );
        let mut lines = Vec::new();
        for chunk in wrap_cells(&highlighted, width.min(72)) {
            lines.push(Line::styled(chunk, ink));
        }
        lines.push(group_gap());
        lines.push(Line::styled(
            "Enter applies the highlighted choice.",
            supporting,
        ));
        lines.push(Line::styled(
            "Esc cancels and restores previous filters.",
            supporting,
        ));
        lines
    }

    // ---------------------------------------------------------------------
    // Detail view (`Enter` on a group row)
    // ---------------------------------------------------------------------

    fn build_compact_detail_lines(
        &self,
        key: &str,
        scroll: usize,
        width: usize,
        room: usize,
        overview: &PreparedOverview,
    ) -> Vec<Line<'static>> {
        let raw_lines = if let Some(row) = overview.report.groups.iter().find(|g| g.key == key) {
            let detail = self.state.prepared_detail(&row.key, self.now);
            let mut out = vec![Line::styled(
                format!("{} · {}", self.state.group_by.as_str(), row.key),
                self.theme
                    .role(ThemeRole::Heading)
                    .add_modifier(Modifier::BOLD),
            )];
            out.extend(self.row_metric_lines(row, &detail, true));
            out
        } else {
            self.missing_detail_lines(key)
        };

        let wrapped = self.wrap_raw_lines(raw_lines, width);
        let max_scroll = wrapped.len().saturating_sub(room.max(1));
        let offset = scroll.min(max_scroll);
        wrapped.into_iter().skip(offset).take(room.max(1)).collect()
    }

    fn build_wide_detail_tracks(
        &self,
        key: &str,
        scroll: usize,
        tier: ShellTier,
        primary: Rect,
        supporting: Option<Rect>,
        overview: &PreparedOverview,
    ) -> (Vec<Line<'static>>, Vec<Line<'static>>) {
        let Some(row) = overview.report.groups.iter().find(|g| g.key == key) else {
            let wrapped = self.wrap_raw_lines(
                self.missing_detail_lines(key),
                usize::from(primary.width).max(1),
            );
            return (wrapped, Vec::new());
        };

        let detail = self.state.prepared_detail(&row.key, self.now);
        let left_w = usize::from(primary.width).max(1);
        let left_h = usize::from(primary.height).max(1);

        let mut raw_left = vec![Line::styled(
            format!("{} · {}", self.state.group_by.as_str(), row.key),
            self.theme
                .role(ThemeRole::Heading)
                .add_modifier(Modifier::BOLD),
        )];
        raw_left.extend(self.row_metric_lines(row, &detail, false));
        if !detail.daily_series.groups.is_empty() {
            raw_left.push(group_gap());
            raw_left.push(Line::styled(
                "Daily spend (USD)",
                self.theme.role(ThemeRole::Ink).add_modifier(Modifier::BOLD),
            ));
            raw_left.push(Line::styled(
                format!(
                    "{:<DETAIL_DAY_COL_W$}  {:>DETAIL_DAY_TOK_W$}  {:>DETAIL_DAY_SPEND_W$}  {:>DETAIL_DAY_HIT_W$}  {:>DETAIL_DAY_SESS_W$}",
                    "Date", "Tokens", "Spend", "Cache hit", "Sessions",
                ),
                self.theme.role(ThemeRole::Supporting),
            ));
            for day in &detail.daily_series.groups {
                let cost = match CostKind::from_stats(day) {
                    CostKind::Reported(v) => format!("${v:.2}"),
                    CostKind::Estimate(v) => format!("${v:.2} (est.)"),
                    CostKind::Unavailable => "unavailable".to_owned(),
                };
                raw_left.push(Line::raw(format!(
                    "{:<DETAIL_DAY_COL_W$}  {:>DETAIL_DAY_TOK_W$}  {:>DETAIL_DAY_SPEND_W$}  {:>DETAIL_DAY_HIT_W$}  {:>DETAIL_DAY_SESS_W$}",
                    day.key,
                    compact_tokens(day.usage.total_tokens()),
                    cost,
                    format_hit(&day.usage),
                    day.sessions,
                )));
            }
        }
        let wrapped_left = self.wrap_raw_lines(raw_left, left_w);
        let left_offset = scroll.min(wrapped_left.len().saturating_sub(left_h));
        let left_visible: Vec<Line<'static>> = wrapped_left
            .into_iter()
            .skip(left_offset)
            .take(left_h)
            .collect();

        let right_lines = supporting.map_or_else(Vec::new, |right_rect| {
            self.build_wide_detail_sessions(&detail, scroll, tier, right_rect)
        });

        (left_visible, right_lines)
    }

    fn build_wide_detail_sessions(
        &self,
        detail: &PreparedDetail,
        scroll: usize,
        tier: ShellTier,
        right_rect: Rect,
    ) -> Vec<Line<'static>> {
        let right_w = usize::from(right_rect.width).max(1);
        let right_h = usize::from(right_rect.height).saturating_sub(1).max(1);
        if detail.recent_sessions.is_empty() {
            return vec![Line::styled(
                "No sessions recorded in this period.",
                self.theme.role(ThemeRole::Supporting),
            )];
        }
        if matches!(tier, ShellTier::FullScreen) {
            return self.build_full_screen_session_table_lines(
                detail,
                right_w,
                scroll,
                right_h.saturating_sub(1),
            );
        }
        let max_ses_scroll = detail.recent_sessions.len().saturating_sub(right_h);
        let ses_offset = scroll.min(max_ses_scroll);
        detail
            .recent_sessions
            .iter()
            .skip(ses_offset)
            .take(right_h)
            .map(|ses| {
                let live = session_live_prefix(ses.live_state);
                let model = ses.model.as_deref().unwrap_or("unknown");
                Line::styled(
                    fit_cells(
                        &format!(
                            "{live}{model} · {}t · hit {} · ctx {}",
                            ses.turns,
                            format_hit(&ses.usage),
                            format_context(ses.latest_context),
                        ),
                        right_w,
                    ),
                    self.theme.role(ThemeRole::Ink),
                )
            })
            .collect()
    }

    fn missing_detail_lines(&self, key: &str) -> Vec<Line<'static>> {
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
    }

    fn wrap_raw_lines(&self, raw_lines: Vec<Line<'static>>, width: usize) -> Vec<Line<'static>> {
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
        wrapped
    }

    fn row_metric_lines(
        &self,
        row: &TelemetryGroupStats,
        detail: &PreparedDetail,
        include_daily_and_sessions: bool,
    ) -> Vec<Line<'static>> {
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
        if detail.latest_context.is_some()
            || detail.avg_ttft_ms.is_some()
            || detail.sessions_scanned.is_some()
        {
            lines.push(Line::raw(format!(
                "Latest context: {}",
                format_context(detail.latest_context)
            )));
            if let Some(ttft) = detail.avg_ttft_ms {
                lines.push(Line::raw(format!("Average TTFT: {ttft}ms")));
            }
            if let Some(scanned) = detail.sessions_scanned {
                lines.push(Line::raw(format!("Sessions scanned: {scanned}")));
            }
        }
        if self.state.group_by == TelemetryGroupBy::Account
            && let Some(quota) = self.account_quota_label(&row.key)
        {
            lines.push(Line::raw(format!("Quota: {quota}")));
        }

        if include_daily_and_sessions {
            if !detail.daily_series.groups.is_empty() {
                lines.push(group_gap());
                lines.push(Line::raw("Daily spend (USD)"));
                for day in &detail.daily_series.groups {
                    let cost = match CostKind::from_stats(day) {
                        CostKind::Reported(v) => format!("${v:.2}"),
                        CostKind::Estimate(v) => format!("${v:.2} (est.)"),
                        CostKind::Unavailable => "unavailable".to_owned(),
                    };
                    lines.push(Line::raw(format!("{} · {cost}", day.key)));
                }
            }

            if !detail.recent_sessions.is_empty() {
                lines.push(group_gap());
                lines.push(Line::raw("Recent sessions"));
                for ses in &detail.recent_sessions {
                    let live = session_live_prefix(ses.live_state);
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
        lines
    }
}

fn pad_cell_span(label: &str, col_width: usize, style: Style) -> (Span<'static>, Span<'static>) {
    let fitted = fit_cells(label, col_width);
    let pad = " ".repeat(col_width.saturating_sub(display_width(&fitted)));
    (Span::styled(fitted, style), Span::raw(pad))
}

fn format_value_delta_col(
    value: &str,
    delta: Option<&str>,
    col_width: usize,
    value_style: Style,
    supporting_style: Style,
    pad_end: bool,
) -> Vec<Span<'static>> {
    let delta_text = delta.map_or_else(String::new, |d| format!(" ({d})"));
    let total_w = display_width(value) + display_width(&delta_text);
    let mut spans = vec![Span::styled(
        value.to_owned(),
        value_style.add_modifier(Modifier::BOLD),
    )];
    if !delta_text.is_empty() {
        spans.push(Span::styled(delta_text, supporting_style));
    }
    if pad_end && col_width > total_w {
        spans.push(Span::raw(" ".repeat(col_width - total_w)));
    }
    spans
}

fn format_kv_pair_text(k1: &str, v1: &str, k2: &str, v2: &str, left_col_w: usize) -> String {
    let left_pad =
        " ".repeat(left_col_w.saturating_sub(display_width(k1) + 1 + display_width(v1) + 2));
    let left = format!("{k1}{left_pad}{v1}");
    let right_pad = " ".repeat(14usize.saturating_sub(display_width(k2) + 1 + display_width(v2)));
    let right = format!("{k2}{right_pad}{v2}");
    format!("{left}   {right}")
}

fn format_kv_pair_line(
    k1: &str,
    v1: &str,
    k2: &str,
    v2: &str,
    left_col_w: usize,
    key_style: Style,
    val_style: Style,
) -> Line<'static> {
    let left_w = display_width(k1) + display_width(v1);
    let left_inner_pad = " ".repeat(left_col_w.saturating_sub(left_w).max(1));
    let right_w = display_width(k2) + display_width(v2);
    let right_inner_pad = " ".repeat(14usize.saturating_sub(right_w).max(1));
    Line::from(vec![
        Span::styled(k1.to_owned(), key_style),
        Span::raw(left_inner_pad),
        Span::styled(v1.to_owned(), val_style),
        Span::raw("    "),
        Span::styled(k2.to_owned(), key_style),
        Span::raw(right_inner_pad),
        Span::styled(v2.to_owned(), val_style),
    ])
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
