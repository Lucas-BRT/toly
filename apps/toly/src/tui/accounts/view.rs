//! Top-level render dispatch, Help view, and shared column helpers for Accounts screens.

use super::{AccountsData, AccountsState};
use crate::tui::quota::span;
use crate::tui::theme::{Theme, ThemeRole};
use crate::tui::view::{
    BodyTracks, FooterBehavior, ResponsiveShellSpec, ShellHints, SpanningBands, UNSELECTED_PREFIX,
    display_width, fit_cells, group_gap, render_responsive_shell, wrap_cells,
};
use chrono::{DateTime, FixedOffset, Local, TimeDelta, Utc};
use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::style::Modifier;
use ratatui::text::{Line, Span};
use ratatui::widgets::Paragraph;
use std::collections::{BTreeMap, HashSet};
use toly_core::{AccountConfig, AccountId, AccountTelemetrySummary};

/// Width of the key binding column in the Help view.
const HELP_KEY_COL_WIDTH: usize = 14;

/// Local shortcuts shown under "Here" when viewing the Accounts list.
const LIST_HERE_KEYS: &[(&str, &str)] = &[
    ("Enter", "Open account details"),
    ("f", "Filters and sort"),
    ("a", "Add account"),
    ("i", "Import installed CLIs"),
    ("l", "Log in to selected account"),
    ("r", "Probe all accounts"),
    ("Space", "Enable or disable selected account"),
    ("s / p", "Cycle sort order / provider filter"),
];

/// Local shortcuts shown under "Here" when viewing Account Detail.
const DETAIL_HERE_KEYS: &[(&str, &str)] = &[
    (
        "Tab / Shift-Tab",
        "Cycle detail tabs (Quota, Sessions, Profile, Stats, Models)",
    ),
    (
        "Left / Right",
        "Move between quota/tabs and Account actions",
    ),
    ("Enter", "Open tab or run selected action"),
    ("o", "Run with options for this account"),
    ("e", "Edit account ID, label, and priority"),
    ("l", "Log in to this account"),
    ("d / Space", "Pause or enable account in routing"),
    ("x", "Remove or purge account"),
    ("r", "Probe accounts"),
    ("T", "Open Usage focused on this account"),
];

/// Local shortcuts shown under "Here" when viewing Probe progress.
const PROGRESS_HERE_KEYS: &[(&str, &str)] = &[
    ("Enter / Esc", "Return while probe continues in background"),
    ("Up / Down", "Scroll or select Retry after a failure"),
];

/// Global shortcuts shown under "Everywhere" in Help.
const EVERYWHERE_KEYS: &[(&str, &str)] = &[
    ("Up / Down", "Move selection or scroll"),
    ("PgUp / PgDn", "Scroll page"),
    ("/", "Open Menu and search"),
    (
        "1-6",
        "Jump to Launch, Accounts, Sessions, Usage, Settings, Doctor",
    ),
    ("Esc", "Go back one level"),
    ("?", "Close this help"),
    ("q / Ctrl+C", "Quit"),
];

/// Everything one frame of the accounts screens is drawn from.
pub(in crate::tui) struct AccountsFrame<'a> {
    pub(in crate::tui) state: &'a AccountsState,
    pub(in crate::tui) data: AccountsData<'a>,
    pub(in crate::tui) theme: &'a Theme,
    /// While a probe runs, the accounts it has already measured.
    pub(in crate::tui) probed: Option<&'a HashSet<AccountId>>,
    /// Where the profile of the account in detail is.
    pub(in crate::tui) profile: &'a dyn Fn(&AccountConfig) -> String,
    /// Progress or result of a probe.
    pub(in crate::tui) status: Option<&'a str>,
    /// Cached per-account telemetry for the optional side-by-side detail panel.
    pub(in crate::tui) telemetry: Option<&'a BTreeMap<AccountId, AccountTelemetrySummary>>,
}

impl AccountsFrame<'_> {
    /// Draws the active Accounts screen, subview, probe progress, help, or legacy form.
    pub(in crate::tui) fn render(&self, frame: &mut Frame<'_>, area: Rect) {
        let detail = self
            .state
            .detail
            .as_ref()
            .and_then(|id| self.data.accounts.iter().find(|a| &a.id == id));

        if self.try_render_form(frame, area, detail) {
            return;
        }
        if self.state.help {
            self.render_help(frame, area, detail);
            return;
        }
        if self.state.progress {
            self.render_progress(frame, area);
            return;
        }
        if let Some(id) = &self.state.detail {
            if let Some(account) = detail {
                self.render_detail(frame, area, account);
            } else {
                self.render_missing_detail(frame, area, id);
            }
            return;
        }
        self.render_list(frame, area);
    }

    fn render_help(&self, frame: &mut Frame<'_>, area: Rect, detail: Option<&AccountConfig>) {
        let (title, context, here_keys) = if self.state.progress {
            (
                "Toly / Accounts / Probe / Help".to_owned(),
                "Probe shortcuts",
                PROGRESS_HERE_KEYS,
            )
        } else if let Some(account) = detail {
            (
                format!("Toly / Accounts / {} / Help", account.id),
                "Account shortcuts",
                DETAIL_HERE_KEYS,
            )
        } else {
            (
                "Toly / Accounts / Help".to_owned(),
                "Accounts list shortcuts",
                LIST_HERE_KEYS,
            )
        };

        let width = usize::from(area.width.saturating_sub(4));
        let desc_w = width.saturating_sub(2 + HELP_KEY_COL_WIDTH + 1).max(8);
        let indent = format!("{UNSELECTED_PREFIX}{}", " ".repeat(HELP_KEY_COL_WIDTH + 1));

        let mut lines: Vec<Line<'static>> = Vec::new();
        for (heading, entries) in [("Here", here_keys), ("Everywhere", EVERYWHERE_KEYS)] {
            if !lines.is_empty() {
                lines.push(group_gap());
            }
            lines.push(Line::styled(
                format!("{UNSELECTED_PREFIX}{heading}"),
                self.theme
                    .role(ThemeRole::Heading)
                    .add_modifier(Modifier::BOLD),
            ));
            for &(key, desc) in entries {
                let wrapped = wrap_cells(desc, desc_w);
                for (idx, chunk) in wrapped.into_iter().enumerate() {
                    if idx == 0 {
                        lines.push(Line::from(vec![
                            Span::styled(UNSELECTED_PREFIX, self.theme.role(ThemeRole::Ink)),
                            Span::styled(
                                fit_with_pad(key, HELP_KEY_COL_WIDTH),
                                self.theme.role(ThemeRole::Heading),
                            ),
                            Span::raw(" "),
                            Span::styled(chunk, self.theme.role(ThemeRole::Ink)),
                        ]));
                    } else {
                        lines.push(Line::styled(
                            format!("{indent}{chunk}"),
                            self.theme.role(ThemeRole::Ink),
                        ));
                    }
                }
            }
        }

        let content_rows = u16::try_from(lines.len()).unwrap_or(u16::MAX);
        let spec = ResponsiveShellSpec {
            title: &title,
            title_right: None,
            context,
            selected_action: None,
            hints: ShellHints {
                esc_label: Some("Close"),
                menu: false,
                help: false,
                secondary: &[],
                override_mode: Some(&[
                    ("Up/Down", "Scroll"),
                    ("Esc", "Close"),
                    ("?", "Close"),
                    ("q", "Close"),
                ]),
            },
            status: None,
            tracks: BodyTracks::SingleColumn,
            bands: SpanningBands::default(),
            footer: FooterBehavior::Responsive { content_rows },
        };
        let Some(regions) = render_responsive_shell(frame, area, &spec, self.theme) else {
            return;
        };

        let height = usize::from(regions.primary.height);
        let max_scroll = lines.len().saturating_sub(height);
        let scroll = self.state.help_scroll.min(max_scroll);
        let visible: Vec<Line<'static>> = lines.into_iter().skip(scroll).take(height).collect();
        frame.render_widget(Paragraph::new(visible), regions.primary);
    }
}

#[cfg(test)]
std::thread_local! {
    static TEST_UTC_OFFSET_SECS: std::cell::Cell<Option<i32>> = const { std::cell::Cell::new(None) };
}

/// Pins local-time formatting in `accounts::view` to a fixed UTC offset for deterministic tests.
#[cfg(test)]
pub(in crate::tui::accounts) struct TestUtcOffsetGuard {
    prev: Option<i32>,
}

#[cfg(test)]
impl TestUtcOffsetGuard {
    pub(in crate::tui::accounts) fn new(offset_secs: i32) -> Self {
        let prev = TEST_UTC_OFFSET_SECS.with(|cell| {
            let old = cell.get();
            cell.set(Some(offset_secs));
            old
        });
        Self { prev }
    }
}

#[cfg(test)]
impl Drop for TestUtcOffsetGuard {
    fn drop(&mut self) {
        TEST_UTC_OFFSET_SECS.with(|cell| cell.set(self.prev));
    }
}

/// Formats `resets_at` concisely for prototype table columns (`12:03`, `Tue 00:12`, or `Jan 25`).
pub(super) fn format_prototype_reset(resets_at: DateTime<Utc>, now: DateTime<Utc>) -> String {
    if resets_at <= now {
        return "Reset expected".to_owned();
    }
    #[cfg(test)]
    if let Some(secs) = TEST_UTC_OFFSET_SECS.with(std::cell::Cell::get)
        && let Some(tz) = FixedOffset::east_opt(secs)
    {
        return format_prototype_reset_in_tz(resets_at, now, &tz);
    }
    let _ = FixedOffset::east_opt(0);
    format_prototype_reset_in_tz(resets_at, now, &Local)
}

fn format_prototype_reset_in_tz<Tz: chrono::TimeZone>(
    resets_at: DateTime<Utc>,
    now: DateTime<Utc>,
    tz: &Tz,
) -> String
where
    Tz::Offset: std::fmt::Display,
{
    let local_reset = resets_at.with_timezone(tz);
    let local_now = now.with_timezone(tz);
    let days_away = (local_reset.date_naive() - local_now.date_naive()).num_days();
    if days_away == 0 {
        local_reset.format("%H:%M").to_string()
    } else if days_away < 7 {
        local_reset.format("%a %H:%M").to_string()
    } else {
        local_reset.format("%b %-d").to_string()
    }
}

/// Renders an eighth-block horizontal meter (`█████▊────`) matching the prototype's `drawMeter`.
pub(super) fn meter_spans(
    width: usize,
    pct: u8,
    fill_role: ThemeRole,
    selected: bool,
    theme: &Theme,
) -> Vec<Span<'static>> {
    const EIGHTHS: [&str; 8] = ["", "▏", "▎", "▍", "▌", "▋", "▊", "▉"];
    let clamped = usize::from(pct.min(100));
    let total_eighths = (clamped * width * 8 + 50) / 100;
    let full = (total_eighths / 8).min(width);
    let rem = total_eighths % 8;
    let mut filled = "█".repeat(full);
    let mut filled_cells = full;
    if rem > 0 && filled_cells < width {
        filled.push_str(EIGHTHS[rem]);
        filled_cells += 1;
    }
    let empty = "─".repeat(width.saturating_sub(filled_cells));
    if selected {
        return vec![Span::styled(
            format!("{filled}{empty}"),
            theme.role(ThemeRole::Selection),
        )];
    }
    let mut spans = Vec::new();
    if !filled.is_empty() {
        spans.push(Span::styled(filled, theme.role(fill_role)));
    }
    if !empty.is_empty() {
        spans.push(Span::styled(empty, theme.role(ThemeRole::Supporting)));
    }
    spans
}

/// Formats `resets_at` as a local wall-clock time (`Today HH:MM`, `Fri 12:00`, or `Jan 25 12:00`).
#[allow(dead_code)]
pub(super) fn format_local_reset(resets_at: DateTime<Utc>, now: DateTime<Utc>) -> String {
    if resets_at <= now {
        return "Reset expected".to_owned();
    }
    #[cfg(test)]
    if let Some(secs) = TEST_UTC_OFFSET_SECS.with(std::cell::Cell::get)
        && let Some(tz) = FixedOffset::east_opt(secs)
    {
        return format_reset_in_tz(resets_at, now, &tz);
    }
    let _ = FixedOffset::east_opt(0);
    format_reset_in_tz(resets_at, now, &Local)
}

fn format_reset_in_tz<Tz: chrono::TimeZone>(
    resets_at: DateTime<Utc>,
    now: DateTime<Utc>,
    tz: &Tz,
) -> String
where
    Tz::Offset: std::fmt::Display,
{
    let local_reset = resets_at.with_timezone(tz);
    let local_now = now.with_timezone(tz);
    let days_away = (local_reset.date_naive() - local_now.date_naive()).num_days();
    if days_away == 0 {
        format!("Today {}", local_reset.format("%H:%M"))
    } else if days_away < 7 {
        local_reset.format("%a %H:%M").to_string()
    } else {
        local_reset.format("%b %d %H:%M").to_string()
    }
}

/// Formats elapsed probe age concisely (`12m ago` or `Never checked`).
pub(super) fn format_age_short(
    last_probed_at: Option<DateTime<Utc>>,
    now: DateTime<Utc>,
) -> String {
    last_probed_at.map_or_else(
        || "Never checked".to_owned(),
        |at| {
            format!(
                "{} ago",
                span(now.signed_duration_since(at).max(TimeDelta::zero()))
            )
        },
    )
}

/// Fits `text` to at most `width` display cells and right-pads with ASCII spaces to `width`.
pub(super) fn fit_with_pad(text: &str, width: usize) -> String {
    let fitted = fit_cells(text, width);
    let pad = width.saturating_sub(display_width(&fitted));
    if pad == 0 {
        fitted
    } else {
        format!("{fitted}{}", " ".repeat(pad))
    }
}

/// Windows `lines` to `height` keeping `focus_line` inside the viewport.
pub(super) fn render_scrollable_lines(
    lines: Vec<Line<'static>>,
    focus_line: usize,
    height: usize,
) -> Vec<Line<'static>> {
    if height == 0 || lines.len() <= height {
        return lines;
    }
    let max_start = lines.len().saturating_sub(height);
    let start = focus_line
        .saturating_sub(height.saturating_sub(1))
        .min(max_start);
    lines.into_iter().skip(start).take(height).collect()
}
