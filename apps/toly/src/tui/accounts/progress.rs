//! Manual probe progress screen: per-account status and background-dismissible Back action.

use super::modes::provider_short_name;
use super::view::{AccountsFrame, fit_with_pad, format_age_short, render_scrollable_lines};
use super::{AccountsData, AccountsEffect, AccountsState};
use crate::tui::quota::{span, summarize_buckets};
use crate::tui::theme::ThemeRole;
use crate::tui::view::{
    BodyTracks, FooterBehavior, ResponsiveShellSpec, ShellHints, ShellStatus, SpanningBands,
    TWO_TRACK_MIN_WIDTH, UNSELECTED_PREFIX, action_line, fit_cells, fits_minimum, group_gap,
    plain_account_error, render_responsive_shell, thin_meter_segments,
};
use chrono::TimeDelta;
use crossterm::event::KeyCode;
use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::style::Modifier;
use ratatui::text::{Line, Span};
use ratatui::widgets::Paragraph;
use toly_core::{AccountConfig, AccountStatus, ModelBucket, WindowPeriod};

/// Account ID column width in the progress table.
const ID_WIDTH: usize = 15;
/// Provider column width (`OpenCode` = 8) on Laptop and `FullScreen` tiers.
const PROVIDER_WIDTH: usize = 8;
/// Status word column width (`Checking` / `Done` / `Error`).
const STATUS_WIDTH: usize = 10;
/// Checked age column width (`Never checked` = 13, `1h30m ago` = 9) on wider tiers.
const AGE_WIDTH: usize = 14;
/// Lines scrolled per PageUp/PageDown in progress view.
const PROGRESS_PAGE_STEP: usize = 6;
/// Compact 5-cell meter width shown beside retained readings on wide progress rows.
const PROGRESS_METER_WIDTH: usize = 5;

fn has_probe_failures(data: AccountsData<'_>) -> bool {
    data.accounts.iter().any(|account| {
        data.status(account)
            .is_some_and(|st| st.last_probe_error.is_some())
    })
}

fn last_readable_reading(
    status: &AccountStatus,
    now: chrono::DateTime<chrono::Utc>,
    with_track: bool,
) -> Option<String> {
    if let Some(win) = status
        .windows
        .iter()
        .find(|w| w.period() == Some(WindowPeriod::FiveHours) && w.remaining.is_some())
        .or_else(|| status.windows.iter().find(|w| w.remaining.is_some()))
        && let Some(pct) = win.remaining
    {
        let label = match win.period() {
            Some(period) => period.label(),
            None => win.window_name.as_str(),
        };
        return Some(if with_track {
            let (filled, empty) = thin_meter_segments(pct.value(), PROGRESS_METER_WIDTH);
            format!("{label} {filled}{empty} {pct} left")
        } else {
            format!("{label} {pct} left")
        });
    }
    if status
        .windows
        .iter()
        .any(toly_core::QuotaWindow::is_unlimited)
    {
        return Some("Unlimited".to_owned());
    }
    if let Some(budget) = &status.key_budget {
        return Some(format!("Budget ${}", budget.remaining_usd));
    }
    if let Some(metric) = status.metrics.first() {
        return Some(metric.compact_label(
            status.last_probe_error.is_some() || metric.request_quota_expired_at(now),
        ));
    }
    None
}

fn progress_account_detail(
    account: &AccountConfig,
    status: Option<&AccountStatus>,
    waiting: bool,
    now: chrono::DateTime<chrono::Utc>,
    wide: bool,
) -> (&'static str, ThemeRole, String) {
    if waiting {
        let mut parts = Vec::new();
        if let Some(st) = status {
            if let Some(cd) = st.active_cooldown(&ModelBucket::default_bucket(), now)
                && let Some(rem) = cd.remaining(now)
            {
                parts.push(format!("Cooldown ({})", span(rem)));
            }
            if let Some(reading) = last_readable_reading(st, now, false) {
                parts.push(reading);
            }
            if !wide {
                if let Some(at) = st.last_probed_at {
                    let age = now.signed_duration_since(at).max(TimeDelta::zero());
                    parts.push(format!("Last reading {} ago", span(age)));
                } else {
                    parts.push("Never checked".to_owned());
                }
            } else if parts.is_empty() {
                parts.push("Waiting for reading".to_owned());
            }
        } else if !wide {
            parts.push("Never checked".to_owned());
        } else {
            parts.push("Waiting for reading".to_owned());
        }
        return ("Checking", ThemeRole::Attention, parts.join(", "));
    }

    if let Some(failure) = status.and_then(|s| s.last_probe_error.as_ref()) {
        let (summary, fix) = plain_account_error(
            &failure.message,
            Some(account.id.as_str()),
            failure.is_authentication(),
        );
        let role = if failure.is_authentication() {
            ThemeRole::Attention
        } else {
            ThemeRole::Failure
        };
        let mut parts = Vec::new();
        if let Some(st) = status
            && let Some(reading) = last_readable_reading(st, now, false)
        {
            parts.push(format!("{reading} (stale)"));
        }
        parts.push(summary);
        if wide && let Some(hint) = fix {
            parts.push(hint.to_owned());
        }
        return ("Error", role, parts.join(", "));
    }

    let detail = if let Some(st) = status {
        if let Some(reading) = last_readable_reading(st, now, wide) {
            reading
        } else {
            let summary = summarize_buckets(Some(st), now);
            if summary.as_slice() == ["unknown"] {
                if st.has_confirmed_auth() {
                    "Authenticated, quota unmeasured".to_owned()
                } else {
                    "No quota data".to_owned()
                }
            } else {
                summary.join("  ")
            }
        }
    } else {
        "No quota data".to_owned()
    };

    ("Done", ThemeRole::Healthy, detail)
}

impl AccountsFrame<'_> {
    /// Renders per-account probe progress using the responsive terminal shell.
    pub(super) fn render_progress(&self, frame: &mut Frame<'_>, area: Rect) {
        if !fits_minimum(area) {
            let _ = crate::tui::view::render_backdrop(frame, self.theme);
            return;
        }
        let wide = area.width >= TWO_TRACK_MIN_WIDTH;
        let context = self.progress_context();
        let show_retry = self.probed.is_none() && has_probe_failures(self.data);
        let cursor = if show_retry {
            self.state.progress_cursor.min(1)
        } else {
            0
        };
        let selected_action = if cursor == 1 { "Retry" } else { "Back" };
        let back_label = match &self.state.detail {
            Some(id) => format!("Back to {id}"),
            None => "Back to Accounts".to_owned(),
        };

        let inner_w = usize::from(area.width.saturating_sub(4));
        let account_rows = self.progress_account_rows(inner_w, wide);
        let action_count = 1 + usize::from(show_retry);
        let sequential_rows = usize::from(wide && !account_rows.is_empty())
            + account_rows.len()
            + usize::from(!account_rows.is_empty())
            + action_count;
        let available_body = area
            .height
            .saturating_sub(3 + 1 + u16::from(self.status.is_some()));
        let use_bands = wide
            && !account_rows.is_empty()
            && u16::try_from(sequential_rows).unwrap_or(u16::MAX) > available_body;
        let bands = if use_bands {
            SpanningBands {
                top_rows: 1,
                bottom_rows: u16::try_from(action_count).unwrap_or(1),
            }
        } else {
            SpanningBands::default()
        };

        let spec = ResponsiveShellSpec {
            title: "Toly / Accounts / Probe",
            title_right: None,
            context: &context,
            selected_action: Some(selected_action),
            hints: ShellHints {
                esc_label: Some("Back"),
                menu: false,
                help: true,
                secondary: &[],
                override_mode: None,
            },
            status: self.status.map(|text| ShellStatus {
                text,
                role: ThemeRole::Supporting,
            }),
            tracks: BodyTracks::SingleColumn,
            bands,
            footer: FooterBehavior::Responsive {
                content_rows: u16::try_from(sequential_rows).unwrap_or(u16::MAX),
            },
        };
        let Some(regions) = render_responsive_shell(frame, area, &spec, self.theme) else {
            return;
        };

        let width = usize::from(regions.primary.width);
        let mut action_lines = vec![action_line(self.theme, cursor == 0, &back_label, width)];
        if show_retry {
            action_lines.push(action_line(self.theme, cursor == 1, "Retry probe", width));
        }

        if use_bands {
            self.paint_progress_bands(frame, &regions, account_rows, action_lines);
        } else {
            self.paint_progress_sequential(
                frame,
                regions.primary,
                account_rows,
                action_lines,
                wide,
                show_retry,
                cursor,
            );
        }
    }

    fn progress_context(&self) -> String {
        let total = self.data.accounts.len();
        let done = self.probed.map_or(total, |set| set.len().min(total));
        if self.probed.is_some() {
            if total == 0 {
                "Checking quotas…".to_owned()
            } else {
                format!("{done} of {total} checked")
            }
        } else {
            format!("{total} of {total} checked, Done")
        }
    }

    fn paint_progress_bands(
        &self,
        frame: &mut Frame<'_>,
        regions: &crate::tui::view::ShellRegions,
        account_rows: Vec<Line<'static>>,
        action_lines: Vec<Line<'static>>,
    ) {
        if let Some(top) = regions.top_band {
            frame.render_widget(
                Paragraph::new(vec![self.progress_header_line(usize::from(top.width))]),
                top,
            );
        }
        let visible_h = usize::from(regions.primary.height);
        let max_scroll = account_rows.len().saturating_sub(visible_h);
        let scroll = self.state.progress_scroll.min(max_scroll);
        let shown: Vec<Line<'static>> = account_rows
            .into_iter()
            .skip(scroll)
            .take(visible_h)
            .collect();
        frame.render_widget(Paragraph::new(shown), regions.primary);
        if let Some(bottom) = regions.bottom_band {
            frame.render_widget(Paragraph::new(action_lines), bottom);
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn paint_progress_sequential(
        &self,
        frame: &mut Frame<'_>,
        primary: Rect,
        account_rows: Vec<Line<'static>>,
        action_lines: Vec<Line<'static>>,
        wide: bool,
        show_retry: bool,
        cursor: usize,
    ) {
        let width = usize::from(primary.width);
        let mut lines = Vec::new();
        if wide && !account_rows.is_empty() {
            lines.push(self.progress_header_line(width));
        }
        lines.extend(account_rows);
        if !lines.is_empty() {
            lines.push(group_gap());
        }
        let back_idx = lines.len();
        lines.extend(action_lines);
        let selected_line = if show_retry && cursor == 1 {
            back_idx + 1
        } else {
            back_idx
        };
        let visible_lines = render_scrollable_lines(
            lines,
            selected_line.saturating_add(self.state.progress_scroll),
            usize::from(primary.height),
        );
        frame.render_widget(Paragraph::new(visible_lines), primary);
    }

    fn progress_header_line(&self, width: usize) -> Line<'static> {
        let fixed_w = 2 + ID_WIDTH + 1 + PROVIDER_WIDTH + 1 + STATUS_WIDTH + 1 + AGE_WIDTH + 1;
        let detail_w = width.saturating_sub(fixed_w);
        let hdr = format!(
            "{UNSELECTED_PREFIX}{} {} {} {} {}",
            fit_with_pad("Account", ID_WIDTH),
            fit_with_pad("Provider", PROVIDER_WIDTH),
            fit_with_pad("Status", STATUS_WIDTH),
            fit_with_pad("Last reading / Result", detail_w),
            fit_cells("Checked", AGE_WIDTH),
        );
        Line::styled(
            hdr,
            self.theme
                .role(ThemeRole::Heading)
                .add_modifier(Modifier::BOLD),
        )
    }

    fn progress_account_rows(&self, width: usize, wide: bool) -> Vec<Line<'static>> {
        let mut lines = Vec::with_capacity(self.data.accounts.len());
        let detail_w = if wide {
            width.saturating_sub(
                2 + ID_WIDTH + 1 + PROVIDER_WIDTH + 1 + STATUS_WIDTH + 1 + AGE_WIDTH + 1,
            )
        } else {
            width.saturating_sub(2 + ID_WIDTH + 1 + STATUS_WIDTH + 1)
        };

        for account in self.data.accounts {
            let status = self.data.status(account);
            let waiting = self.probed.is_some_and(|set| !set.contains(&account.id));
            let (badge, role, detail) =
                progress_account_detail(account, status, waiting, self.data.now, wide);
            if wide {
                let age = format_age_short(status.and_then(|s| s.last_probed_at), self.data.now);
                lines.push(Line::from(vec![
                    Span::styled(UNSELECTED_PREFIX, self.theme.role(ThemeRole::Ink)),
                    Span::styled(
                        fit_with_pad(account.id.as_str(), ID_WIDTH),
                        self.theme.role(ThemeRole::Ink),
                    ),
                    Span::raw(" "),
                    Span::styled(
                        fit_with_pad(provider_short_name(account.provider), PROVIDER_WIDTH),
                        self.theme.role(ThemeRole::Supporting),
                    ),
                    Span::raw(" "),
                    Span::styled(fit_with_pad(badge, STATUS_WIDTH), self.theme.role(role)),
                    Span::raw(" "),
                    Span::styled(
                        fit_with_pad(&detail, detail_w),
                        self.theme.role(ThemeRole::Supporting),
                    ),
                    Span::raw(" "),
                    Span::styled(
                        fit_cells(&age, AGE_WIDTH),
                        self.theme.role(ThemeRole::Supporting),
                    ),
                ]));
            } else {
                lines.push(Line::from(vec![
                    Span::styled(UNSELECTED_PREFIX, self.theme.role(ThemeRole::Ink)),
                    Span::styled(
                        fit_with_pad(account.id.as_str(), ID_WIDTH),
                        self.theme.role(ThemeRole::Ink),
                    ),
                    Span::raw(" "),
                    Span::styled(fit_with_pad(badge, STATUS_WIDTH), self.theme.role(role)),
                    Span::raw(" "),
                    Span::styled(
                        fit_cells(&detail, detail_w),
                        self.theme.role(ThemeRole::Supporting),
                    ),
                ]));
            }
        }
        lines
    }
}

impl AccountsState {
    pub(in crate::tui::accounts) fn handle_progress_key(
        &mut self,
        code: KeyCode,
        data: AccountsData<'_>,
    ) -> AccountsEffect {
        let can_retry = has_probe_failures(data);
        match code {
            KeyCode::Esc | KeyCode::Char('q') => {
                self.progress = false;
                self.progress_cursor = 0;
                self.progress_scroll = 0;
            }
            KeyCode::Char('?') => {
                self.help = true;
                self.help_scroll = 0;
            }
            KeyCode::Down | KeyCode::Tab | KeyCode::Char('j') => {
                if can_retry && self.progress_cursor == 0 {
                    self.progress_cursor = 1;
                } else {
                    self.progress_scroll = self.progress_scroll.saturating_add(1);
                }
            }
            KeyCode::Up | KeyCode::BackTab | KeyCode::Char('k') => {
                if can_retry && self.progress_cursor > 0 {
                    self.progress_cursor = 0;
                } else {
                    self.progress_scroll = self.progress_scroll.saturating_sub(1);
                }
            }
            KeyCode::PageDown => {
                self.progress_scroll = self.progress_scroll.saturating_add(PROGRESS_PAGE_STEP);
            }
            KeyCode::PageUp => {
                self.progress_scroll = self.progress_scroll.saturating_sub(PROGRESS_PAGE_STEP);
            }
            KeyCode::Enter => {
                if can_retry && self.progress_cursor == 1 {
                    return AccountsEffect::Probe;
                }
                self.progress = false;
                self.progress_cursor = 0;
                self.progress_scroll = 0;
            }
            _ => {}
        }
        AccountsEffect::None
    }
}
