//! The screens of a run: handoff and summary.

use super::{Outcome, SessionEnd, SummaryState};
use crate::tui::quota::span;
use crate::tui::theme::{Theme, ThemeRole};
use crate::tui::view::{
    BodyTracks, FRAMED_ROWS, FooterBehavior, ResponsiveShellSpec, ShellHints, SpanningBands,
    TWO_TRACK_MIN_WIDTH, TrackOrder, action_line, display_width, fit_cells, fit_right, framed,
    group_gap, render_responsive_shell, stage, wrap_cells,
};
use chrono::{DateTime, FixedOffset, Local, TimeDelta, Utc};
use ratatui::Frame;
use ratatui::layout::{Alignment, Constraint, Layout, Rect};
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::Paragraph;
use std::time::Duration;
use toly_core::{AccountId, AccountStatus, ModelBucket, ProviderKind, QuotaWindow};
use toly_mascot::{
    Armadillo, Coat, MAIN_COLUMNS, Mascot, Moment, Posture, SPRITE_ROWS, SpriteSize,
};

/// Time the ball takes to roll one column away during the handoff.
const ROLL_AWAY_COLUMN: Duration = Duration::from_millis(25);
/// Eighth-block characters for sub-cell progress bars.
const EIGHTH_BLOCKS: [char; 8] = [' ', '▏', '▎', '▍', '▌', '▋', '▊', '▉'];

/// Writes one line `row` rows below the top of `area`.
fn put(frame: &mut Frame<'_>, area: Rect, row: u16, line: Line<'_>, align: Alignment) {
    let at = Rect::new(area.x, area.y.saturating_add(row), area.width, 1).intersection(area);
    frame.render_widget(Paragraph::new(line).alignment(align), at);
}

fn centered(frame: &mut Frame<'_>, area: Rect, row: u16, text: String, style: Style) {
    put(
        frame,
        area,
        row,
        Line::styled(text, style),
        Alignment::Center,
    );
}

fn provider_display_name(provider: ProviderKind) -> &'static str {
    match provider {
        ProviderKind::Agy => "Antigravity",
        ProviderKind::Claude => "Claude Code",
        ProviderKind::Codex => "Codex",
        ProviderKind::Copilot => "Copilot",
        ProviderKind::Opencode => "OpenCode",
    }
}

fn main_coat() -> Coat {
    Coat::for_connected(&[toly_core::ProviderKind::Claude])[0]
}

/// The moment before an agent takes the terminal.
pub(in crate::tui) struct HandoffFrame<'a> {
    pub(in crate::tui) theme: &'a Theme,
    pub(in crate::tui) mascot: Mascot,
    pub(in crate::tui) asked: &'a str,
    pub(in crate::tui) account: &'a AccountId,
    pub(in crate::tui) elapsed: Duration,
}

impl HandoffFrame<'_> {
    pub(in crate::tui) fn render(&self, frame: &mut Frame<'_>) {
        let body = stage(framed(frame, "toly", &[], self.theme), FRAMED_ROWS);
        let middle = body.x + body.width.saturating_sub(MAIN_COLUMNS) / 2;
        let travelled = u16::try_from(self.elapsed.as_millis() / ROLL_AWAY_COLUMN.as_millis())
            .unwrap_or(u16::MAX);
        let area = Rect::new(
            middle.saturating_sub(travelled).max(body.x),
            body.y + 5,
            MAIN_COLUMNS,
            SPRITE_ROWS,
        )
        .intersection(frame.area());
        let armadillo = Armadillo::new(SpriteSize::Main, Posture::Rolling);
        frame.render_widget(
            self.mascot
                .widget(&armadillo, main_coat(), self.elapsed)
                .showing(Moment::rolling_left(travelled)),
            area,
        );
        let ink = self.theme.heading();
        centered(
            frame,
            body,
            11,
            format!("Handing over to {}", self.asked),
            ink,
        );
        centered(
            frame,
            body,
            13,
            format!("account {}", self.account),
            self.theme.muted(),
        );
        centered(
            frame,
            body,
            16,
            "toly returns when the agent exits.".to_owned(),
            self.theme.muted(),
        );
    }
}

fn length(took: Duration) -> String {
    let seconds = took.as_secs();
    let (hours, minutes, seconds) = (seconds / 3600, seconds / 60 % 60, seconds % 60);
    if hours > 0 {
        format!("{hours}h {minutes:02}m")
    } else if minutes > 0 {
        format!("{minutes}m {seconds:02}s")
    } else {
        format!("{seconds}s")
    }
}

/// What became of a run.
pub(in crate::tui) struct SummaryFrame<'a> {
    pub(in crate::tui) state: &'a SummaryState,
    pub(in crate::tui) end: &'a SessionEnd,
    pub(in crate::tui) theme: &'a Theme,
    #[allow(dead_code)]
    pub(in crate::tui) mascot: Mascot,
    /// The status of the last account that ran.
    pub(in crate::tui) status: Option<&'a AccountStatus>,
    /// Whether its quota is being read now.
    pub(in crate::tui) checking: bool,
    /// Next eligible automatic route after a rate limit, if known.
    pub(in crate::tui) next_run: Option<(ProviderKind, AccountId)>,
    pub(in crate::tui) now: DateTime<Utc>,
    #[allow(dead_code)]
    pub(in crate::tui) elapsed: Duration,
}

impl SummaryFrame<'_> {
    pub(in crate::tui) fn render(&self, frame: &mut Frame<'_>) {
        let actions = SummaryState::actions(self.end);
        let selected_verb = actions
            .get(self.state.selected())
            .map_or("Back to Launch", |(label, _)| label.as_str());
        let left_lines = self.left_lines(&actions);
        let right_lines = self.right_lines(frame.area().width);
        let content_rows = if frame.area().width < TWO_TRACK_MIN_WIDTH {
            left_lines.len() + 2 + right_lines.len()
        } else {
            left_lines.len().max(right_lines.len())
        };

        let spec = ResponsiveShellSpec {
            title: "Toly / Run result",
            title_right: None,
            context: "After run",
            selected_action: Some(selected_verb),
            hints: ShellHints {
                esc_label: Some("Back"),
                menu: true,
                help: true,
                secondary: &[],
                override_mode: None,
            },
            status: None,
            tracks: BodyTracks::TwoTracks(TrackOrder::NarrowerFirst),
            bands: SpanningBands::default(),
            footer: FooterBehavior::Responsive {
                content_rows: u16::try_from(content_rows).unwrap_or(u16::MAX),
            },
        };
        let Some(regions) = render_responsive_shell(frame, frame.area(), &spec, self.theme) else {
            return;
        };

        if let Some(tracks) = regions.tracks {
            let left = self.build_left_lines(&actions, usize::from(tracks.left.width));
            let right = self.build_right_lines(usize::from(tracks.right.width), true);
            frame.render_widget(Paragraph::new(left), tracks.left);
            frame.render_widget(Paragraph::new(right), tracks.right);
        } else {
            let w = usize::from(regions.primary.width);
            let mut combined = self.build_left_lines(&actions, w);
            combined.push(group_gap());
            combined.extend(self.build_right_lines(w, false));
            let visible = combined
                .into_iter()
                .take(usize::from(regions.primary.height))
                .collect::<Vec<_>>();
            frame.render_widget(Paragraph::new(visible), regions.primary);
        }
    }

    fn left_lines(&self, actions: &[(String, super::SummaryAction); 3]) -> Vec<Line<'static>> {
        self.build_left_lines(actions, 44)
    }

    fn right_lines(&self, area_width: u16) -> Vec<Line<'static>> {
        self.build_right_lines(usize::from(area_width).saturating_sub(4), true)
    }

    fn build_left_lines(
        &self,
        actions: &[(String, super::SummaryAction); 3],
        width: usize,
    ) -> Vec<Line<'static>> {
        let mut lines = Vec::new();
        lines.push(group_gap());

        let (mark, title, title_role) = match self.end.outcome() {
            Outcome::Completed => ("●", "Run completed".to_owned(), ThemeRole::Healthy),
            Outcome::RateLimited => ("◐", "Rate limited".to_owned(), ThemeRole::Attention),
            Outcome::Failed(code) => (
                "×",
                format!("Exited with status {code}"),
                ThemeRole::Failure,
            ),
            Outcome::Error(_) if self.end.record.launch.is_none() => (
                "×",
                format!("{} did not start", self.end.agent()),
                ThemeRole::Failure,
            ),
            Outcome::Error(_) => ("×", "Run failed".to_owned(), ThemeRole::Failure),
        };
        lines.push(Line::styled(
            fit_cells(&format!("{mark}  {title}"), width),
            self.theme.role(title_role).add_modifier(Modifier::BOLD),
        ));
        lines.push(group_gap());

        let who = match &self.end.record.launch {
            Some((id, provider)) => format!("{} on {id}", provider_display_name(*provider)),
            None => self.end.asked.clone(),
        };
        let exit_str = match &self.end.result {
            Ok(exit) => format!("Exit {}", exit.code()),
            Err(_) => "Error".to_owned(),
        };
        let took_str = length(self.end.took);
        lines.push(Line::from(vec![
            Span::styled(
                who,
                self.theme.role(ThemeRole::Ink).add_modifier(Modifier::BOLD),
            ),
            Span::styled(
                format!("    {exit_str}   {took_str}"),
                self.theme.role(ThemeRole::Supporting),
            ),
        ]));

        match self.end.outcome() {
            Outcome::RateLimited => {
                lines.push(group_gap());
                if let Some(limit) = &self.end.record.limit {
                    let until = format_local_hhmm(limit.resets_at);
                    lines.push(Line::styled(
                        format!("Account cooling down until {until}."),
                        self.theme.role(ThemeRole::Ink),
                    ));
                }
                let next_line = match &self.next_run {
                    Some((provider, id)) => {
                        format!(
                            "Next automatic run: {} on {id}",
                            provider_display_name(*provider)
                        )
                    }
                    None => "No eligible account for the next run.".to_owned(),
                };
                lines.push(Line::styled(
                    fit_cells(&next_line, width),
                    self.theme.role(ThemeRole::Supporting),
                ));
            }
            Outcome::Error(err) => {
                lines.push(group_gap());
                for part in wrap_cells(&err, width) {
                    lines.push(Line::styled(part, self.theme.role(ThemeRole::Failure)));
                }
            }
            Outcome::Completed | Outcome::Failed(_) => {}
        }

        lines.push(group_gap());
        lines.push(group_gap());
        for (idx, (label, _)) in actions.iter().enumerate() {
            if idx == 1 {
                lines.push(group_gap());
            }
            lines.push(action_line(
                self.theme,
                idx == self.state.selected(),
                label,
                width,
            ));
        }
        lines
    }

    fn build_right_lines(&self, width: usize, spaced_rows: bool) -> Vec<Line<'static>> {
        let mut lines = Vec::new();
        if spaced_rows {
            lines.push(group_gap());
        }
        let heading_title = "Quota windows";
        let rule_len = width.saturating_sub(display_width(heading_title) + 2);
        let mut h_spans = vec![Span::styled(
            heading_title,
            self.theme.role(ThemeRole::Ink).add_modifier(Modifier::BOLD),
        )];
        if rule_len > 0 {
            h_spans.push(Span::raw("  "));
            h_spans.push(Span::styled(
                "─".repeat(rule_len),
                self.theme.role(ThemeRole::Supporting),
            ));
        }
        lines.push(Line::from(h_spans));
        lines.push(group_gap());

        if self.checking {
            lines.push(Line::styled(
                "Checking...",
                self.theme.role(ThemeRole::Supporting),
            ));
            return lines;
        }
        let Some(status) = self.status else {
            lines.push(Line::styled(
                "No quota reading yet.",
                self.theme.role(ThemeRole::Supporting),
            ));
            return lines;
        };
        if status.windows.is_empty() {
            lines.push(Line::styled(
                "No quota reading yet.",
                self.theme.role(ThemeRole::Supporting),
            ));
            return lines;
        }

        let width_u16 = u16::try_from(width).unwrap_or(u16::MAX);
        let meter_u16 = (width_u16 / 5).clamp(6, 24);
        let left_col_u16 = (meter_u16 + 6).max(15);
        let reset_col_u16 = 16u16;
        let [win_r, left_r, reset_r] = Layout::horizontal([
            Constraint::Fill(1),
            Constraint::Length(left_col_u16),
            Constraint::Length(reset_col_u16),
        ])
        .spacing(2)
        .areas(Rect::new(0, 0, width_u16, 1));
        let win_w = usize::from(win_r.width) + usize::from(left_r.x.saturating_sub(win_r.right()));
        let left_w =
            usize::from(left_r.width) + usize::from(reset_r.x.saturating_sub(left_r.right()));
        let reset_w = usize::from(reset_r.width);
        let meter_w = usize::from(meter_u16);
        let reset_col = win_w + left_w;

        lines.push(Line::styled(
            format!(
                "{:<win_w$}{:<left_w$}{}",
                "Window",
                "Left",
                fit_right("Reset (local)", reset_w),
            ),
            self.theme.role(ThemeRole::Supporting),
        ));
        if spaced_rows {
            lines.push(group_gap());
        }

        let provider = self.end.record.launch.as_ref().map(|(_, p)| *p);
        let stale = status.last_probe_error.is_some();
        for (idx, window) in status.windows.iter().enumerate() {
            if spaced_rows && idx > 0 {
                lines.push(group_gap());
            }
            lines.push(
                self.summary_window_line(
                    provider, window, stale, win_w, meter_w, reset_col, reset_w,
                ),
            );
        }
        if spaced_rows {
            lines.push(group_gap());
        }
        let checked_txt = status.last_probed_at.map_or_else(
            || "Never checked".to_owned(),
            |at| {
                let delta = (self.now - at).max(TimeDelta::zero());
                if delta < TimeDelta::minutes(1) {
                    "Checked just now".to_owned()
                } else {
                    format!("Checked {} ago", span(delta))
                }
            },
        );
        lines.push(Line::styled(
            checked_txt,
            self.theme.role(ThemeRole::Supporting),
        ));
        lines
    }

    #[allow(clippy::too_many_arguments)]
    fn summary_window_line(
        &self,
        provider: Option<ProviderKind>,
        window: &QuotaWindow,
        stale: bool,
        win_w: usize,
        meter_w: usize,
        reset_col: usize,
        reset_w: usize,
    ) -> Line<'static> {
        let label = format_window_label(provider, window);
        let label_fit = fit_cells(&label, win_w.saturating_sub(1));
        let mut spans = vec![Span::styled(
            format!("{label_fit:<win_w$}"),
            self.theme.role(ThemeRole::Ink),
        )];
        let mut cursor = win_w;

        let expired = window.has_reset_at(self.now);
        if let Some(pct) = window.remaining.filter(|_| !expired) {
            let role = if stale {
                ThemeRole::Supporting
            } else if pct.value() == 0 {
                ThemeRole::Attention
            } else {
                ThemeRole::Healthy
            };
            let clamped = usize::from(pct.value().min(100));
            let eighths = (clamped * meter_w * 8 + 50) / 100;
            let full = (eighths / 8).min(meter_w);
            let partial = if full < meter_w { eighths % 8 } else { 0 };
            let mut filled = "█".repeat(full);
            let mut used = full;
            if partial > 0 {
                filled.push(EIGHTH_BLOCKS[partial]);
                used += 1;
            }
            let empty = "─".repeat(meter_w.saturating_sub(used));
            if !filled.is_empty() {
                spans.push(Span::styled(filled, self.theme.role(role)));
            }
            if !empty.is_empty() {
                spans.push(Span::styled(empty, self.theme.role(ThemeRole::Supporting)));
            }
            let tilde = if stale { "~" } else { "" };
            let pct_txt = format!(" {tilde}{}%", pct.value());
            spans.push(Span::styled(
                pct_txt.clone(),
                self.theme.role(ThemeRole::Ink),
            ));
            cursor += meter_w + display_width(&pct_txt);
        } else {
            let txt = if expired { "Reset expected" } else { "Unknown" };
            spans.push(Span::styled(txt, self.theme.role(ThemeRole::Supporting)));
            cursor += display_width(txt);
        }

        if cursor < reset_col {
            spans.push(Span::raw(" ".repeat(reset_col - cursor)));
        } else {
            spans.push(Span::raw(" "));
        }
        let reset_txt = format_reset_time(window.resets_at, self.now);
        let reset_fit = fit_right(&reset_txt, reset_w);
        spans.push(Span::styled(
            reset_fit,
            self.theme.role(ThemeRole::Supporting),
        ));
        Line::from(spans)
    }
}

fn format_window_label(provider: Option<ProviderKind>, window: &QuotaWindow) -> String {
    let period = window
        .period()
        .map_or(window.window_name.as_str(), |p| p.label());
    if window.bucket == ModelBucket::default_bucket() {
        if period == "week" {
            return "Week".to_owned();
        }
        return period.to_owned();
    }
    let bucket_str = window.bucket.as_str();
    let bucket_label = if provider == Some(ProviderKind::Agy) && bucket_str == "claude" {
        "Claude+GPT".to_owned()
    } else {
        let mut chars = bucket_str.chars();
        match chars.next() {
            Some(first) => format!("{}{}", first.to_uppercase(), chars.as_str()),
            None => String::new(),
        }
    };
    format!("{bucket_label} {period}")
}

#[cfg(test)]
std::thread_local! {
    static TEST_UTC_OFFSET_SECS: std::cell::Cell<Option<i32>> = const { std::cell::Cell::new(None) };
}

#[cfg(test)]
pub(in crate::tui::launch) struct TestUtcOffsetGuard {
    prev: Option<i32>,
}

#[cfg(test)]
impl TestUtcOffsetGuard {
    pub(in crate::tui::launch) fn set(offset_secs: i32) -> Self {
        let prev = TEST_UTC_OFFSET_SECS.with(|cell| cell.replace(Some(offset_secs)));
        Self { prev }
    }
}

#[cfg(test)]
impl Drop for TestUtcOffsetGuard {
    fn drop(&mut self) {
        TEST_UTC_OFFSET_SECS.with(|cell| cell.set(self.prev));
    }
}

fn format_local_hhmm(at: DateTime<Utc>) -> String {
    #[cfg(test)]
    if let Some(secs) = TEST_UTC_OFFSET_SECS.with(std::cell::Cell::get)
        && let Some(tz) = FixedOffset::east_opt(secs)
    {
        return at.with_timezone(&tz).format("%H:%M").to_string();
    }
    let _ = FixedOffset::east_opt(0);
    at.with_timezone(&Local).format("%H:%M").to_string()
}

fn format_reset_time(resets_at: Option<DateTime<Utc>>, now: DateTime<Utc>) -> String {
    let Some(at) = resets_at else {
        return "Unknown".to_owned();
    };
    if at <= now {
        return "Reset expected".to_owned();
    }
    #[cfg(test)]
    if let Some(secs) = TEST_UTC_OFFSET_SECS.with(std::cell::Cell::get)
        && let Some(tz) = FixedOffset::east_opt(secs)
    {
        let local_at = at.with_timezone(&tz);
        let local_now = now.with_timezone(&tz);
        return if local_at.date_naive() == local_now.date_naive() {
            local_at.format("%H:%M").to_string()
        } else {
            local_at.format("%a %H:%M").to_string()
        };
    }
    let local_at = at.with_timezone(&Local);
    let local_now = now.with_timezone(&Local);
    if local_at.date_naive() == local_now.date_naive() {
        local_at.format("%H:%M").to_string()
    } else {
        local_at.format("%a %H:%M").to_string()
    }
}
