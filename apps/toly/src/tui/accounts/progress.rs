//! Manual probe progress screen: per-account status and background-dismissible Back action.

use super::view::{AccountsFrame, fit_with_pad, render_scrollable_lines};
use super::{AccountsData, AccountsEffect, AccountsState};
use crate::tui::quota::{span, summarize_buckets};
use crate::tui::theme::ThemeRole;
use crate::tui::view::{
    ShellHints, ShellSpec, ShellSplit, ShellStatus, UNSELECTED_PREFIX, action_line, fit_cells,
    group_gap, plain_account_error, render_shell,
};
use chrono::TimeDelta;
use crossterm::event::KeyCode;
use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::text::{Line, Span};
use ratatui::widgets::Paragraph;
use toly_core::{AccountConfig, AccountStatus, ModelBucket, WindowPeriod};

/// Account ID column width in the progress table.
const ID_WIDTH: usize = 15;
/// Status word column width (`Checking` / `Done` / `Error`).
const STATUS_WIDTH: usize = 10;
/// Lines scrolled per PageUp/PageDown in progress view.
const PROGRESS_PAGE_STEP: usize = 6;

fn has_probe_failures(data: AccountsData<'_>) -> bool {
    data.accounts.iter().any(|account| {
        data.status(account)
            .is_some_and(|st| st.last_probe_error.is_some())
    })
}

fn progress_account_detail(
    account: &AccountConfig,
    status: Option<&AccountStatus>,
    waiting: bool,
    now: chrono::DateTime<chrono::Utc>,
) -> (&'static str, ThemeRole, String) {
    if waiting {
        let mut parts = Vec::new();
        if let Some(st) = status {
            if let Some(cd) = st.active_cooldown(&ModelBucket::default_bucket(), now)
                && let Some(rem) = cd.remaining(now)
            {
                parts.push(format!("Cooldown ({})", span(rem)));
            }
            if let Some(at) = st.last_probed_at {
                let age = now.signed_duration_since(at).max(TimeDelta::zero());
                parts.push(format!("Last reading {} ago", span(age)));
            } else {
                parts.push("Never checked".to_owned());
            }
        } else {
            parts.push("Never checked".to_owned());
        }
        return ("Checking", ThemeRole::Attention, parts.join(" · "));
    }

    if let Some(failure) = status.and_then(|s| s.last_probe_error.as_ref()) {
        let (summary, _) = plain_account_error(
            &failure.message,
            Some(account.id.as_str()),
            failure.is_authentication(),
        );
        let role = if failure.is_authentication() {
            ThemeRole::Attention
        } else {
            ThemeRole::Failure
        };
        return ("Error", role, summary);
    }

    let detail = if let Some(st) = status {
        if let Some(win) = st
            .windows
            .iter()
            .find(|w| w.period() == Some(WindowPeriod::FiveHours) && w.remaining.is_some())
            .or_else(|| st.windows.iter().find(|w| w.remaining.is_some()))
            && let Some(pct) = win.remaining
        {
            let label = match win.period() {
                Some(period) => period.label(),
                None => win.window_name.as_str(),
            };
            format!("{label} {pct} left")
        } else {
            let summary = summarize_buckets(Some(st), now);
            if summary.as_slice() == ["unknown"] {
                if st.has_confirmed_auth() {
                    "Authenticated · quota unmeasured".to_owned()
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
    /// Renders per-account probe progress using the standard terminal shell.
    pub(super) fn render_progress(&self, frame: &mut Frame<'_>, area: Rect) {
        let total = self.data.accounts.len();
        let done = self.probed.map_or(total, |set| set.len().min(total));
        let context = if self.probed.is_some() {
            if total == 0 {
                "Checking quotas…".to_owned()
            } else {
                format!("{done} of {total} checked")
            }
        } else {
            format!("{total} of {total} checked · Done")
        };

        let show_retry = self.probed.is_none() && has_probe_failures(self.data);
        let cursor = if show_retry {
            self.state.progress_cursor.min(1)
        } else {
            0
        };
        let selected_action = if cursor == 1 { "Retry" } else { "Back" };

        let spec = ShellSpec {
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
            split: ShellSplit::SingleColumn,
        };
        let Some(regions) = render_shell(frame, area, &spec, self.theme) else {
            return;
        };

        let width = usize::from(regions.primary.width);
        let detail_w = width.saturating_sub(2 + ID_WIDTH + 1 + STATUS_WIDTH + 1);
        let mut lines: Vec<Line<'static>> = Vec::new();

        for account in self.data.accounts {
            let status = self.data.status(account);
            let waiting = self.probed.is_some_and(|set| !set.contains(&account.id));
            let (badge, role, detail) =
                progress_account_detail(account, status, waiting, self.data.now);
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

        if !lines.is_empty() {
            lines.push(group_gap());
        }
        let back_label = match &self.state.detail {
            Some(id) => format!("Back to {id}"),
            None => "Back to Accounts".to_owned(),
        };
        let back_idx = lines.len();
        lines.push(action_line(self.theme, cursor == 0, &back_label, width));
        let selected_line = if show_retry {
            let retry_idx = lines.len();
            lines.push(action_line(self.theme, cursor == 1, "Retry probe", width));
            if cursor == 1 { retry_idx } else { back_idx }
        } else {
            back_idx
        };

        let visible_lines = render_scrollable_lines(
            lines,
            selected_line.saturating_add(self.state.progress_scroll),
            usize::from(regions.primary.height),
        );
        frame.render_widget(Paragraph::new(visible_lines), regions.primary);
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
                if can_retry {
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
