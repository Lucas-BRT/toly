//! Account detail: single header line, section tabs, quota/tab pane, and actions column.

use super::edit::{EditForm, Field};
use super::list::prototype_window_label;
use super::modes::provider_display_name;
use super::remove::{Choice, FolderSize, RemoveForm};
use super::view::{
    AccountsFrame, fit_with_pad, format_prototype_reset, render_scrollable_lines, rule_heading,
};
use super::{AccountsData, AccountsEffect, AccountsState};
use crate::tui::quota::{
    QuotaFreshness, QuotaReading, health_style, model_scopes, model_visible, quota_view_lines,
    span, state_style,
};
use crate::tui::telemetry::side_panel_lines;
use crate::tui::theme::ThemeRole;
use crate::tui::view::{
    BodyTracks, FooterBehavior, ResponsiveShellSpec, SELECTION_PREFIX, ShellHints, ShellLayout,
    ShellStatus, SpanningBands, TrackOrder, UNSELECTED_PREFIX, action_line, clip_line_cells,
    display_width, fit_cells, fit_right, group_gap, plain_account_error, render_backdrop,
    render_responsive_shell, thin_meter_spans, wrap_cells,
};
use crate::tui::{QUOTA_CRITICAL_PERCENT, QUOTA_LOW_PERCENT};
use chrono::{DateTime, TimeDelta, Utc};
use crossterm::event::{KeyCode, KeyModifiers};
use ratatui::Frame;
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::style::Modifier;
use ratatui::text::{Line, Span};
use ratatui::widgets::Paragraph;
use toly_core::{AccountConfig, AccountStatus, ModelBucket, ProviderKind, WindowPeriod};

/// Which column has keyboard focus on Account detail.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(in crate::tui) enum DetailColumn {
    #[default]
    Left,
    Actions,
}

/// Section tabs under the Account detail header.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(in crate::tui) enum DetailTab {
    #[default]
    Quota,
    Sessions,
    Profile,
    Stats,
    Models,
}

impl DetailTab {
    const fn label(self) -> &'static str {
        match self {
            Self::Quota => "Quota",
            Self::Sessions => "Sessions",
            Self::Profile => "Profile",
            Self::Stats => "Stats",
            Self::Models => "Models",
        }
    }

    fn tabs_for(account: &AccountConfig, status: Option<&AccountStatus>) -> Vec<Self> {
        let mut tabs = vec![Self::Quota, Self::Sessions, Self::Profile, Self::Stats];
        if has_models_catalog(account, status) {
            tabs.push(Self::Models);
        }
        tabs
    }
}

/// Action items in the Account actions column (`screens.txt`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum DetailAction {
    Run,
    Options,
    Probe,
    Login,
    Edit,
    TogglePause,
    Remove,
}

impl DetailAction {
    const ALL: [Self; 7] = [
        Self::Run,
        Self::Options,
        Self::Probe,
        Self::Login,
        Self::Edit,
        Self::TogglePause,
        Self::Remove,
    ];

    fn label(self, account: &AccountConfig) -> String {
        match self {
            Self::Run => format!("Run on {}", account.id),
            Self::Options => "Run with options".to_owned(),
            Self::Probe => "Probe quota".to_owned(),
            Self::Login => "Log in".to_owned(),
            Self::Edit => "Edit account".to_owned(),
            Self::TogglePause => {
                if account.enabled {
                    "Pause account".to_owned()
                } else {
                    "Enable account".to_owned()
                }
            }
            Self::Remove => "Remove account".to_owned(),
        }
    }

    const fn verb(self, enabled: bool) -> &'static str {
        match self {
            Self::Run => "Run",
            Self::Options => "Options",
            Self::Probe => "Probe",
            Self::Login => "Log in",
            Self::Edit => "Edit",
            Self::TogglePause => {
                if enabled {
                    "Pause"
                } else {
                    "Enable"
                }
            }
            Self::Remove => "Remove",
        }
    }
}

/// Bytes of one size unit in the next one.
const BYTES_PER_STEP: u64 = 1024;
/// Lines scrolled per PageUp/PageDown in long tab lists (e.g. Models).
const SUBVIEW_PAGE_STEP: usize = 6;
/// Maximum label column width in the Edit form.
const EDIT_LABEL_WIDTH: usize = 14;

/// A folder size in the largest unit that keeps it at least 1.
fn size_text(size: FolderSize) -> String {
    let least = if size.partial { "at least " } else { "" };
    let (mut whole, mut tenths, mut unit) = (size.bytes, 0, "B");
    for next in ["KiB", "MiB", "GiB", "TiB"] {
        if whole < BYTES_PER_STEP {
            break;
        }
        tenths = whole % BYTES_PER_STEP * 10 / BYTES_PER_STEP;
        whole /= BYTES_PER_STEP;
        unit = next;
    }
    if unit == "B" {
        format!("{least}{whole} B")
    } else {
        format!("{least}{whole}.{tenths} {unit}")
    }
}

/// What the profile of `account` takes from the real home, in words.
pub(super) fn sharing_lines(account: &AccountConfig) -> Vec<String> {
    let mode = if account.sharing.is_legacy() {
        "legacy profile: keeps original home sharing (see /doctor)"
    } else if account.isolates_tools() {
        match account.provider {
            ProviderKind::Claude | ProviderKind::Codex | ProviderKind::Copilot => {
                "isolated tools: provider login and gh are separate; rest shared"
            }
            _ => "isolated tools: separate profile; only skills and settings shared",
        }
    } else {
        "isolated login: provider login is separate; other tools shared"
    };
    let mut lines = vec![format!("Sharing  {mode}")];
    lines.extend(provider_limit(account.provider).map(|limit| format!("Limit    {limit}")));
    lines
}

/// What stays shared between accounts of `provider` against expectation, if anything.
/// See "What is not separated" in docs/safety.md.
pub(super) const fn provider_limit(provider: ProviderKind) -> Option<&'static str> {
    match provider {
        ProviderKind::Copilot => Some("may inherit host gh login or system keyring"),
        ProviderKind::Agy => Some("uses system keyring unless file-store setting is honoured"),
        ProviderKind::Opencode => Some("system keyring and some API key env vars are not isolated"),
        ProviderKind::Claude | ProviderKind::Codex => None,
    }
}

fn has_models_catalog(account: &AccountConfig, status: Option<&AccountStatus>) -> bool {
    account.provider == ProviderKind::Opencode
        || status.is_some_and(|s| !s.model_buckets.is_empty())
}

fn checked_age_line(status: Option<&AccountStatus>, now: DateTime<Utc>) -> String {
    match status.and_then(|s| s.last_probed_at) {
        Some(at) => {
            let secs = now.signed_duration_since(at).max(TimeDelta::zero());
            if secs.num_seconds() == 0 {
                "Checked just now".to_owned()
            } else {
                format!("Checked {} ago", span(secs))
            }
        }
        None => "No quota reading yet.".to_owned(),
    }
}

fn left_pane_action_count(tab: DetailTab) -> usize {
    match tab {
        DetailTab::Sessions | DetailTab::Stats => 1,
        DetailTab::Quota | DetailTab::Profile | DetailTab::Models => 0,
    }
}

impl AccountsFrame<'_> {
    /// Renders the missing-account recovery screen when `detail` points to a removed account.
    pub(super) fn render_missing_detail(
        &self,
        frame: &mut Frame<'_>,
        area: Rect,
        id: &toly_core::AccountId,
    ) {
        let Some(probe) = ShellLayout::compute_responsive(
            area,
            BodyTracks::SingleColumn,
            SpanningBands::default(),
            FooterBehavior::Responsive { content_rows: 0 },
            false,
        ) else {
            let _ = render_backdrop(frame, self.theme);
            return;
        };
        let width = usize::from(probe.primary.width);
        let mut lines = Vec::new();
        for wrapped in wrap_cells(
            &format!("Account '{id}' is no longer configured."),
            width.saturating_sub(2),
        ) {
            lines.push(Line::styled(
                format!("{UNSELECTED_PREFIX}{wrapped}"),
                self.theme.role(ThemeRole::Supporting),
            ));
        }
        lines.push(group_gap());
        lines.push(action_line(self.theme, true, "Back to Accounts", width));

        let title = format!("Toly / Accounts / {id}");
        let spec = ResponsiveShellSpec {
            title: &title,
            title_right: None,
            context: "Account not found",
            selected_action: Some("Back"),
            hints: ShellHints {
                esc_label: Some("Back"),
                menu: true,
                help: true,
                secondary: &[],
                override_mode: None,
            },
            status: None,
            tracks: BodyTracks::SingleColumn,
            bands: SpanningBands::default(),
            footer: FooterBehavior::Responsive {
                content_rows: u16::try_from(lines.len()).unwrap_or(u16::MAX),
            },
        };
        let Some(regions) = render_responsive_shell(frame, area, &spec, self.theme) else {
            return;
        };
        frame.render_widget(Paragraph::new(lines), regions.primary);
    }

    /// Renders Account detail matching the prototype: header line, tab bar, active tab pane, and actions column.
    pub(super) fn render_detail(&self, frame: &mut Frame<'_>, area: Rect, account: &AccountConfig) {
        let status = self.data.status(account);
        let state = self.data.state_of(account);
        let status_bar = self.detail_status_bar(account, status);
        let bands = SpanningBands {
            top_rows: 3,
            bottom_rows: 0,
        };
        let Some(probe) = ShellLayout::compute_responsive(
            area,
            BodyTracks::TwoTracks(TrackOrder::WiderFirst),
            bands,
            FooterBehavior::Responsive { content_rows: 0 },
            status_bar.is_some(),
        ) else {
            let _ = render_backdrop(frame, self.theme);
            return;
        };

        let tabs = DetailTab::tabs_for(account, status);
        let active_tab = if tabs.contains(&self.state.detail_tab) {
            self.state.detail_tab
        } else {
            DetailTab::Quota
        };
        let left_width = usize::from(probe.primary.width);
        let right_width = probe
            .tracks
            .map_or(left_width, |tracks| usize::from(tracks.right.width));

        let left_focused_action = (self.state.detail_column == DetailColumn::Left
            && self.state.detail_left_cursor > 0)
            .then_some(self.state.detail_left_cursor);
        let left_lines =
            self.build_tab_pane_lines(account, status, active_tab, left_focused_action, left_width);
        let action_focused = (self.state.detail_column == DetailColumn::Actions)
            .then_some(self.state.detail_actions_cursor);
        let action_lines = self.build_actions_lines(account, action_focused, right_width);

        let body_rows = if probe.tracks.is_none() {
            left_lines.len() + 1 + action_lines.len()
        } else {
            left_lines.len().max(action_lines.len())
        };
        // +4 accounts for top_band (3) + 1 gap row computed by SpanningBands.
        let content_rows = u16::try_from(4 + body_rows).unwrap_or(u16::MAX);
        let selected_action = self.state.detail_selected_verb(self.data);

        let title = format!("Toly / Accounts / {}", account.id);
        let spec = ResponsiveShellSpec {
            title: &title,
            title_right: None,
            context: "",
            selected_action: Some(selected_action),
            hints: ShellHints {
                esc_label: Some("Back"),
                menu: true,
                help: true,
                secondary: &[("Tab", "Section")],
                override_mode: None,
            },
            status: status_bar.as_ref().map(|(text, role)| ShellStatus {
                text: text.as_str(),
                role: *role,
            }),
            tracks: BodyTracks::TwoTracks(TrackOrder::WiderFirst),
            bands,
            footer: FooterBehavior::Responsive { content_rows },
        };
        let Some(regions) = render_responsive_shell(frame, area, &spec, self.theme) else {
            return;
        };

        if let Some(top) = regions.top_band {
            let header = self.detail_header_line(account, status, state, usize::from(top.width));
            let tab_bar = self.detail_tab_line(&tabs, active_tab, usize::from(top.width));
            let top_lines = vec![header, group_gap(), tab_bar];
            frame.render_widget(Paragraph::new(top_lines), top);
        }

        self.render_detail_body(frame, &regions, left_lines, action_lines);
    }

    fn render_detail_body(
        &self,
        frame: &mut Frame<'_>,
        regions: &crate::tui::view::ShellRegions,
        left_lines: Vec<Line<'static>>,
        action_lines: Vec<Line<'static>>,
    ) {
        if regions.tracks.is_none() {
            let height = usize::from(regions.primary.height);
            let mut combined = left_lines;
            let visible = if self.state.detail_column == DetailColumn::Left
                && self.state.detail_left_cursor == 0
            {
                combined.push(group_gap());
                combined.extend(action_lines);
                scroll_window(
                    combined,
                    self.state.subview_scroll,
                    height,
                    &self.state.last_subview_max_scroll,
                )
            } else {
                let focus_line = if self.state.detail_column == DetailColumn::Actions {
                    let idx = combined.len() + 3 + self.state.detail_actions_cursor;
                    combined.push(group_gap());
                    combined.extend(action_lines);
                    idx
                } else {
                    let idx = combined.len().saturating_sub(1);
                    combined.push(group_gap());
                    combined.extend(action_lines);
                    idx
                };
                self.state
                    .last_subview_max_scroll
                    .set(combined.len().saturating_sub(height));
                render_scrollable_lines(combined, focus_line, height)
            };
            frame.render_widget(Paragraph::new(visible), regions.primary);
        } else {
            let visible_left = scroll_window(
                left_lines,
                self.state.subview_scroll,
                usize::from(regions.primary.height),
                &self.state.last_subview_max_scroll,
            );
            frame.render_widget(Paragraph::new(visible_left), regions.primary);

            if let Some(tracks) = regions.tracks {
                let clipped_right: Vec<Line<'static>> = action_lines
                    .iter()
                    .take(usize::from(tracks.right.height))
                    .map(|line| clip_line_cells(line, usize::from(tracks.right.width)))
                    .collect();
                frame.render_widget(Paragraph::new(clipped_right), tracks.right);
            }
        }
    }

    fn detail_header_line(
        &self,
        account: &AccountConfig,
        status: Option<&AccountStatus>,
        state: super::AccountState,
        width: usize,
    ) -> Line<'static> {
        let health = toly_core::AccountStatus::classify(
            account,
            status,
            &ModelBucket::default_bucket(),
            self.data.now,
        );
        let state_style_resolved = if matches!(state, super::AccountState::Cooling(_)) {
            health_style(health, self.theme)
        } else {
            state_style(state, self.theme)
        };
        let left = format!(
            "{}   {}   ",
            account.id,
            provider_display_name(account.provider)
        );
        let state_text = state.marked_label();
        clip_line_cells(
            &Line::from(vec![
                Span::styled(
                    left,
                    self.theme.role(ThemeRole::Ink).add_modifier(Modifier::BOLD),
                ),
                Span::styled(state_text, state_style_resolved),
            ]),
            width,
        )
    }

    fn detail_tab_line(
        &self,
        tabs: &[DetailTab],
        active_tab: DetailTab,
        width: usize,
    ) -> Line<'static> {
        let focus_on_tabs =
            self.state.detail_column == DetailColumn::Left && self.state.detail_left_cursor == 0;
        let mut spans = Vec::new();
        for (idx, &tab) in tabs.iter().enumerate() {
            let is_active = tab == active_tab;
            let prefix = if is_active && focus_on_tabs {
                SELECTION_PREFIX
            } else {
                UNSELECTED_PREFIX
            };
            let style = if is_active {
                self.theme
                    .role(ThemeRole::Action)
                    .add_modifier(Modifier::BOLD)
            } else {
                self.theme.role(ThemeRole::Supporting)
            };
            if idx > 0 {
                spans.push(Span::raw("  "));
            }
            spans.push(Span::styled(prefix, style));
            spans.push(Span::styled(tab.label(), style));
        }
        clip_line_cells(&Line::from(spans), width)
    }

    fn detail_status_bar(
        &self,
        account: &AccountConfig,
        status: Option<&AccountStatus>,
    ) -> Option<(String, ThemeRole)> {
        if let Some(notice) = &self.state.notice {
            let role = if notice.starts_with("Could not") || notice.starts_with("Enable") {
                ThemeRole::Failure
            } else {
                ThemeRole::Ink
            };
            return Some((notice.clone(), role));
        }
        if let Some(status_text) = self.status {
            return Some((status_text.to_owned(), ThemeRole::Supporting));
        }
        if let Some(failure) = status.and_then(|s| s.last_probe_error.as_ref()) {
            let (summary, fix) = plain_account_error(
                &failure.message,
                Some(account.id.as_str()),
                failure.is_authentication(),
            );
            let text = match fix {
                Some(hint) => format!("{summary} ({hint})"),
                None => summary,
            };
            let role = if failure.is_authentication() {
                ThemeRole::Attention
            } else {
                ThemeRole::Failure
            };
            return Some((text, role));
        }
        if let Some(cd) =
            status.and_then(|s| s.active_cooldown(&ModelBucket::default_bucket(), self.data.now))
        {
            let rem = cd.remaining(self.data.now).map_or_else(String::new, span);
            return Some((
                format!("Cooldown ({rem}): {}", cd.reason),
                ThemeRole::Attention,
            ));
        }
        None
    }

    fn build_actions_lines(
        &self,
        account: &AccountConfig,
        focused: Option<usize>,
        width: usize,
    ) -> Vec<Line<'static>> {
        let mut lines = vec![
            rule_heading("Account actions", width, self.theme),
            group_gap(),
        ];
        for (idx, action) in DetailAction::ALL.iter().enumerate() {
            let selected = focused == Some(idx);
            let label = action.label(account);
            if focused.is_some() {
                lines.push(action_line(self.theme, selected, &label, width));
            } else {
                lines.push(Line::styled(
                    fit_cells(&label, width),
                    self.theme.role(ThemeRole::Ink),
                ));
            }
        }
        lines
    }

    fn build_tab_pane_lines(
        &self,
        account: &AccountConfig,
        status: Option<&AccountStatus>,
        tab: DetailTab,
        focused_action: Option<usize>,
        width: usize,
    ) -> Vec<Line<'static>> {
        match tab {
            DetailTab::Quota => self.quota_tab_lines(account, status, width),
            DetailTab::Sessions => {
                self.sessions_tab_lines(account, status, focused_action.is_some(), width)
            }
            DetailTab::Profile => self.profile_tab_lines(account, status, width),
            DetailTab::Stats => self.stats_tab_lines(account, focused_action.is_some(), width),
            DetailTab::Models => self.models_tab_lines(account, status),
        }
    }

    fn quota_tab_lines(
        &self,
        account: &AccountConfig,
        status: Option<&AccountStatus>,
        width: usize,
    ) -> Vec<Line<'static>> {
        let now = self.data.now;
        let mut lines = vec![
            rule_heading("Quota windows", width, self.theme),
            group_gap(),
        ];
        let Some(st) = status else {
            lines.push(Line::styled(
                "No quota reading yet.",
                self.theme.role(ThemeRole::Supporting),
            ));
            return lines;
        };
        self.append_quota_window_rows(&mut lines, account, st, width);
        self.append_quota_extras(&mut lines, account, st, now, width);
        lines.push(Line::styled(
            checked_age_line(status, now),
            self.theme.role(ThemeRole::Supporting),
        ));
        lines
    }

    fn append_quota_window_rows(
        &self,
        lines: &mut Vec<Line<'static>>,
        account: &AccountConfig,
        st: &AccountStatus,
        width: usize,
    ) {
        let now = self.data.now;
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
        let win_w = usize::from(win_r.width);
        let gap1 = usize::from(left_r.x.saturating_sub(win_r.right()));
        let col_w =
            usize::from(left_r.width) + usize::from(reset_r.x.saturating_sub(left_r.right()));
        let reset_w = usize::from(reset_r.width);
        let n = usize::from(meter_u16);

        let mut windows: Vec<&toly_core::QuotaWindow> = st
            .windows
            .iter()
            .filter(|w| {
                w.remaining.is_some()
                    || w.is_unlimited()
                    || w.has_reset_at(now)
                    || w.resets_at.is_some()
            })
            .collect();
        let default_bucket = ModelBucket::default_bucket();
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

        if !windows.is_empty() {
            lines.push(Line::styled(
                format!(
                    "{:<w_col$}{:<col_w$}{}",
                    "Window",
                    "Left",
                    fit_right("Reset (local)", reset_w),
                    w_col = win_w + gap1,
                ),
                self.theme.role(ThemeRole::Supporting),
            ));
            lines.push(group_gap());
        }

        for win in &windows {
            let name = prototype_window_label(account.provider, win, true);
            let reading = QuotaReading::from_window(
                win,
                st.last_probed_at,
                st.last_probe_error.is_some(),
                now,
            );
            let reset = win.resets_at.map_or_else(
                || "Unknown".to_owned(),
                |at| format_prototype_reset(at, now),
            );
            let mut spans = vec![Span::styled(
                format!("{:<w_col$}", fit_cells(&name, win_w), w_col = win_w + gap1),
                self.theme.role(ThemeRole::Ink),
            )];
            self.push_quota_meter_spans(&mut spans, reading, n, col_w);
            spans.push(Span::styled(
                fit_right(&reset, reset_w),
                self.theme.role(ThemeRole::Supporting),
            ));
            lines.push(Line::from(spans));
            lines.push(group_gap());
        }
    }

    fn push_quota_meter_spans(
        &self,
        spans: &mut Vec<Span<'static>>,
        reading: QuotaReading,
        n: usize,
        col_w: usize,
    ) {
        match reading {
            QuotaReading::Measured {
                remaining,
                freshness,
                ..
            } => {
                let pct = remaining.value();
                let stale = !matches!(freshness, QuotaFreshness::Fresh);
                let fill_role = if stale {
                    ThemeRole::Supporting
                } else if pct < QUOTA_CRITICAL_PERCENT {
                    ThemeRole::Failure
                } else if pct < QUOTA_LOW_PERCENT {
                    ThemeRole::Attention
                } else {
                    ThemeRole::Healthy
                };
                spans.extend(thin_meter_spans(
                    n,
                    pct,
                    fill_role,
                    ThemeRole::Supporting,
                    false,
                    self.theme,
                ));
                let pct_str = if stale {
                    format!(" ~{pct}%")
                } else {
                    format!(" {pct}%")
                };
                let pad = " ".repeat(col_w.saturating_sub(n + display_width(&pct_str)));
                spans.push(Span::styled(
                    format!("{pct_str}{pad}"),
                    self.theme.role(ThemeRole::Ink),
                ));
            }
            QuotaReading::ResetExpected => {
                spans.push(Span::styled(
                    format!("{:<col_w$}", "Reset expected"),
                    self.theme.role(ThemeRole::Attention),
                ));
            }
            QuotaReading::Unlimited => {
                spans.push(Span::styled(
                    format!("{:<col_w$}", "Unlimited"),
                    self.theme.role(ThemeRole::Healthy),
                ));
            }
            QuotaReading::Unknown { .. } => {
                spans.push(Span::styled(
                    format!("{:<col_w$}", "Unknown"),
                    self.theme.role(ThemeRole::Supporting),
                ));
            }
        }
    }

    fn append_quota_extras(
        &self,
        lines: &mut Vec<Line<'static>>,
        account: &AccountConfig,
        st: &AccountStatus,
        now: DateTime<Utc>,
        width: usize,
    ) {
        if let Some(budget) = &st.key_budget {
            lines.push(Line::styled(
                budget.summary_line(st.last_probe_error.is_some()),
                self.theme.role(ThemeRole::Ink),
            ));
            lines.push(group_gap());
        }
        for metric in &st.metrics {
            let stale = st.last_probe_error.is_some() || metric.request_quota_expired_at(now);
            lines.push(Line::styled(
                metric.summary_line(stale),
                self.theme.role(ThemeRole::Ink),
            ));
            lines.push(group_gap());
        }
        for cd in st.cooldowns.iter().filter(|c| c.is_active(now)) {
            let rem = cd.remaining(now).map_or_else(String::new, span);
            let msg = format!("Cooldown {} ({rem}): {}", cd.bucket, cd.reason);
            for wrapped in wrap_cells(&msg, width) {
                lines.push(Line::styled(wrapped, self.theme.role(ThemeRole::Attention)));
            }
        }
        if let Some(failure) = &st.last_probe_error {
            let (summary, fix) = plain_account_error(
                &failure.message,
                Some(account.id.as_str()),
                failure.is_authentication(),
            );
            let msg = match fix {
                Some(hint) => format!("Last probe failed: {summary} ({hint})"),
                None => format!("Last probe failed: {summary}"),
            };
            let role = if failure.is_authentication() {
                ThemeRole::Attention
            } else {
                ThemeRole::Failure
            };
            for wrapped in wrap_cells(&msg, width) {
                lines.push(Line::styled(wrapped, self.theme.role(role)));
            }
        }
    }

    fn sessions_tab_lines(
        &self,
        account: &AccountConfig,
        status: Option<&AccountStatus>,
        action_selected: bool,
        width: usize,
    ) -> Vec<Line<'static>> {
        let active = status.map_or(0, |s| s.sessions.count());
        let mut lines = vec![
            rule_heading("Recent sessions", width, self.theme),
            group_gap(),
        ];
        let note = if active > 0 {
            let noun = if active == 1 { "session" } else { "sessions" };
            format!("{active} active {noun} on {}", account.id)
        } else {
            format!(
                "Browse recorded sessions for {} in this folder or all folders.",
                account.id
            )
        };
        for wrapped in wrap_cells(&note, width) {
            lines.push(Line::styled(
                wrapped,
                self.theme.role(ThemeRole::Supporting),
            ));
        }
        lines.push(group_gap());
        lines.push(action_line(
            self.theme,
            action_selected,
            &format!("Open sessions for {}", account.id),
            width,
        ));
        lines
    }

    fn profile_tab_lines(
        &self,
        account: &AccountConfig,
        status: Option<&AccountStatus>,
        width: usize,
    ) -> Vec<Line<'static>> {
        let profile_path = (self.profile)(account);
        let mut raw_lines = vec![
            format!("Profile   {profile_path}"),
            format!("Agent     {}", provider_display_name(account.provider)),
            format!("Priority  {}", account.priority),
            format!("Label     {}", account.label),
            format!("Login     {}", AccountStatus::login_label(status)),
        ];
        if let Some(bin) = &account.binary_override {
            raw_lines.push(format!("Binary    {bin}"));
        }
        raw_lines.extend(sharing_lines(account));
        if !account.shared_home_links.is_empty() {
            let links = account
                .shared_home_links
                .iter()
                .map(ToString::to_string)
                .collect::<Vec<_>>()
                .join(", ");
            raw_lines.push(format!("Links     {links}"));
        }

        let mut lines = Vec::new();
        for raw in raw_lines {
            for wrapped in wrap_cells(&raw, width) {
                lines.push(Line::styled(wrapped, self.theme.role(ThemeRole::Ink)));
            }
            lines.push(group_gap());
        }
        lines
    }

    fn stats_tab_lines(
        &self,
        account: &AccountConfig,
        action_selected: bool,
        width: usize,
    ) -> Vec<Line<'static>> {
        let summary = self.telemetry.and_then(|map| map.get(&account.id));
        let mut lines: Vec<Line<'static>> = side_panel_lines(summary, self.theme);
        if let Some(sum) = summary
            && !sum.recent_sessions.is_empty()
        {
            lines.push(group_gap());
            lines.push(Line::styled(
                "Recent sessions",
                self.theme
                    .role(ThemeRole::Heading)
                    .add_modifier(Modifier::BOLD),
            ));
            for session in sum.recent_sessions.iter().take(6) {
                let model = session.model.as_deref().unwrap_or("-");
                let hit = session
                    .usage
                    .cache_hit_percent()
                    .map_or_else(|| "-".to_owned(), |p| format!("{p:.0}%"));
                let text = fit_cells(
                    &format!(
                        "{}  {model}  {} turns  hit {hit}",
                        short_session_id(&session.session_id),
                        session.turns
                    ),
                    width,
                );
                lines.push(Line::styled(text, self.theme.role(ThemeRole::Supporting)));
            }
        }
        lines.push(group_gap());
        lines.push(action_line(
            self.theme,
            action_selected,
            &format!("Open usage for {}", account.id),
            width,
        ));
        lines
    }

    fn models_tab_lines(
        &self,
        account: &AccountConfig,
        status: Option<&AccountStatus>,
    ) -> Vec<Line<'static>> {
        let scopes = status.map_or_default(model_scopes);
        let active_scope = scopes
            .get(self.state.scope_index % scopes.len().max(1))
            .cloned();
        let count = status.map_or(0, |st| {
            st.model_buckets
                .iter()
                .filter(|(model, scope)| {
                    active_scope.as_ref() == Some(*scope) && model_visible(st, model)
                })
                .count()
        });
        let scope_label = active_scope
            .as_ref()
            .map_or_else(|| "All".to_owned(), ToString::to_string);
        let mut lines = vec![
            Line::styled(
                format!("Connected models ({scope_label}, {count} models)"),
                self.theme.role(ThemeRole::Ink).add_modifier(Modifier::BOLD),
            ),
            group_gap(),
        ];
        lines.extend(quota_view_lines(
            Some(account.provider),
            status,
            self.data.now,
            true,
            self.state.scope_index,
            self.theme,
        ));
        lines
    }

    /// Renders the responsive Edit account form.
    pub(super) fn render_edit(
        &self,
        frame: &mut Frame<'_>,
        area: Rect,
        account: &AccountConfig,
        form: &EditForm,
    ) {
        let status = self
            .state
            .notice
            .as_deref()
            .or(self.status)
            .map(|text| ShellStatus {
                text,
                role: ThemeRole::Attention,
            });
        let spec = ResponsiveShellSpec {
            title: "Accounts / Edit",
            title_right: None,
            context: "Local profile",
            selected_action: Some(form.field.verb()),
            hints: ShellHints {
                esc_label: Some("Cancel"),
                menu: false,
                help: false,
                secondary: &[("Ctrl-G", "Save")],
                override_mode: None,
            },
            status,
            tracks: BodyTracks::TwoTracks(TrackOrder::NarrowerFirst),
            bands: SpanningBands::default(),
            footer: FooterBehavior::Responsive { content_rows: 10 },
        };
        let Some(regions) = render_responsive_shell(frame, area, &spec, self.theme) else {
            return;
        };

        let left_area = regions.tracks.map_or(regions.primary, |t| t.left);
        let left_lines = self.build_edit_left_lines(
            account,
            form,
            usize::from(left_area.width),
            regions.tracks.is_none(),
        );
        let left_vis: Vec<Line<'static>> = left_lines
            .into_iter()
            .take(usize::from(left_area.height))
            .collect();
        frame.render_widget(Paragraph::new(left_vis), left_area);

        if let Some(tracks) = regions.tracks {
            let right_lines =
                self.build_edit_right_lines(account, form, usize::from(tracks.right.width));
            let right_vis: Vec<Line<'static>> = right_lines
                .into_iter()
                .take(usize::from(tracks.right.height))
                .collect();
            frame.render_widget(Paragraph::new(right_vis), tracks.right);
        }
    }

    fn build_edit_left_lines(
        &self,
        account: &AccountConfig,
        form: &EditForm,
        left_w: usize,
        single_column: bool,
    ) -> Vec<Line<'static>> {
        let val_w = left_w.saturating_sub(2 + EDIT_LABEL_WIDTH + 5).max(8);
        let field_line = |name: &str, value: &str, field: Field| {
            let here = form.field == field;
            let prefix = if here {
                SELECTION_PREFIX
            } else {
                UNSELECTED_PREFIX
            };
            let skipped = value.chars().count().saturating_sub(val_w);
            let shown: String = value.chars().skip(skipped).collect();
            let cursor = if here { "_" } else { "" };
            let formatted = format!("[{shown}{cursor}]");
            if here {
                Line::styled(
                    format!(
                        "{prefix}{}  {formatted}",
                        fit_with_pad(name, EDIT_LABEL_WIDTH)
                    ),
                    self.theme.role(ThemeRole::Selection),
                )
            } else {
                Line::from(vec![
                    Span::styled(
                        format!("{prefix}{}  ", fit_with_pad(name, EDIT_LABEL_WIDTH)),
                        self.theme.role(ThemeRole::Supporting),
                    ),
                    Span::styled(formatted, self.theme.role(ThemeRole::Ink)),
                ])
            }
        };

        let mut left_lines = vec![
            field_line("Account ID", &form.name, Field::Name),
            field_line("Label", &form.label, Field::Label),
            field_line("Priority", &form.priority, Field::Priority),
            group_gap(),
            action_line(
                self.theme,
                form.field == Field::Save,
                "Save changes",
                left_w,
            ),
            action_line(self.theme, form.field == Field::Cancel, "Cancel", left_w),
        ];
        if single_column {
            left_lines.push(group_gap());
            left_lines.push(Line::styled(
                format!("{UNSELECTED_PREFIX}A lower priority is preferred first."),
                self.theme.role(ThemeRole::Supporting),
            ));
            for line in sharing_lines(account) {
                for chunk in wrap_cells(&line, left_w.saturating_sub(2)) {
                    left_lines.push(Line::styled(
                        format!("{UNSELECTED_PREFIX}{chunk}"),
                        self.theme.role(ThemeRole::Supporting),
                    ));
                }
            }
        }
        left_lines
    }

    fn build_edit_right_lines(
        &self,
        account: &AccountConfig,
        form: &EditForm,
        right_w: usize,
    ) -> Vec<Line<'static>> {
        let mut right_lines = vec![
            rule_heading("Profile", right_w, self.theme),
            group_gap(),
            Line::styled(
                provider_display_name(account.provider),
                self.theme.role(ThemeRole::Ink).add_modifier(Modifier::BOLD),
            ),
        ];
        let trimmed = form.name.trim();
        if !trimmed.is_empty() && trimmed != account.id.as_str() {
            right_lines.push(Line::styled(
                fit_cells(&format!("Rename: {} -> {trimmed}", account.id), right_w),
                self.theme.role(ThemeRole::Attention),
            ));
            for chunk in wrap_cells(
                "Moves profile directory; refused if an active session is running.",
                right_w,
            ) {
                right_lines.push(Line::styled(chunk, self.theme.role(ThemeRole::Supporting)));
            }
        } else {
            right_lines.push(Line::styled(
                fit_cells(&format!("Account ID  {}", account.id), right_w),
                self.theme.role(ThemeRole::Ink),
            ));
        }
        for chunk in wrap_cells(&(self.profile)(account), right_w) {
            right_lines.push(Line::styled(chunk, self.theme.role(ThemeRole::Supporting)));
        }
        right_lines.push(group_gap());
        right_lines.push(Line::styled(
            fit_cells("A lower priority is preferred first.", right_w),
            self.theme.role(ThemeRole::Supporting),
        ));
        for line in sharing_lines(account) {
            for chunk in wrap_cells(&line, right_w) {
                right_lines.push(Line::styled(chunk, self.theme.role(ThemeRole::Supporting)));
            }
        }
        right_lines
    }

    /// Renders the responsive Remove / Purge confirmation sheet.
    pub(super) fn render_removal(
        &self,
        frame: &mut Frame<'_>,
        area: Rect,
        account: &AccountConfig,
        form: &RemoveForm,
    ) {
        let in_purge = form.typed.is_some();
        let selected_verb = if in_purge {
            "Purge"
        } else {
            match Choice::ALL.get(form.choice) {
                Some(Choice::Cancel) | None => "Cancel",
                Some(Choice::Keep) => "Remove",
                Some(Choice::Delete) => "Continue",
            }
        };
        let status = self
            .state
            .notice
            .as_deref()
            .or(self.status)
            .map(|text| ShellStatus {
                text,
                role: ThemeRole::Failure,
            });
        let spec = ResponsiveShellSpec {
            title: if in_purge {
                "Accounts / Purge"
            } else {
                "Accounts / Remove"
            },
            title_right: None,
            context: account.id.as_str(),
            selected_action: Some(selected_verb),
            hints: ShellHints {
                esc_label: Some("Back"),
                menu: false,
                help: false,
                secondary: &[],
                override_mode: None,
            },
            status,
            tracks: BodyTracks::TwoTracks(TrackOrder::NarrowerFirst),
            bands: SpanningBands::default(),
            footer: FooterBehavior::Responsive { content_rows: 12 },
        };
        let Some(regions) = render_responsive_shell(frame, area, &spec, self.theme) else {
            return;
        };

        let size = form
            .size
            .map_or_else(|| "measuring...".to_owned(), size_text);
        let profile_path = (self.profile)(account);
        let left_area = regions.tracks.map_or(regions.primary, |t| t.left);
        let left_lines = self.build_removal_left_lines(
            account,
            form,
            &profile_path,
            &size,
            usize::from(left_area.width),
            regions.tracks.is_none(),
        );
        let left_vis: Vec<Line<'static>> = left_lines
            .into_iter()
            .take(usize::from(left_area.height))
            .collect();
        frame.render_widget(Paragraph::new(left_vis), left_area);

        if let Some(tracks) = regions.tracks {
            let right_lines = self.build_removal_right_lines(
                account,
                in_purge,
                &profile_path,
                &size,
                usize::from(tracks.right.width),
            );
            let right_vis: Vec<Line<'static>> = right_lines
                .into_iter()
                .take(usize::from(tracks.right.height))
                .collect();
            frame.render_widget(Paragraph::new(right_vis), tracks.right);
        }
    }

    fn build_removal_left_lines(
        &self,
        account: &AccountConfig,
        form: &RemoveForm,
        profile_path: &str,
        size: &str,
        left_w: usize,
        single_column: bool,
    ) -> Vec<Line<'static>> {
        let mut left_lines = Vec::new();
        if let Some(typed) = &form.typed {
            for chunk in wrap_cells(
                &format!("Purge profile for {}", account.id),
                left_w.saturating_sub(2),
            ) {
                left_lines.push(Line::styled(
                    format!("{UNSELECTED_PREFIX}{chunk}"),
                    self.theme
                        .role(ThemeRole::Failure)
                        .add_modifier(Modifier::BOLD),
                ));
            }
            left_lines.push(group_gap());
            if single_column {
                for line in [
                    format!("Profile: {profile_path}"),
                    format!("Size:    {size}"),
                    "Deleting the profile folder cannot be undone.".to_owned(),
                ] {
                    for chunk in wrap_cells(&line, left_w.saturating_sub(2)) {
                        left_lines.push(Line::styled(
                            format!("{UNSELECTED_PREFIX}{chunk}"),
                            self.theme.role(ThemeRole::Supporting),
                        ));
                    }
                }
                left_lines.push(group_gap());
            }
            for chunk in wrap_cells(
                &format!("Type {} to delete it:", account.id),
                left_w.saturating_sub(2),
            ) {
                left_lines.push(Line::styled(
                    format!("{UNSELECTED_PREFIX}{chunk}"),
                    self.theme.role(ThemeRole::Ink),
                ));
            }
            let input_w = left_w.saturating_sub(4);
            let skipped = typed.chars().count().saturating_sub(input_w);
            let shown: String = typed.chars().skip(skipped).collect();
            left_lines.push(Line::styled(
                format!("{UNSELECTED_PREFIX}[{shown}_]"),
                self.theme.role(ThemeRole::Selection),
            ));
            return left_lines;
        }

        for chunk in wrap_cells(&format!("Remove {}?", account.id), left_w.saturating_sub(2)) {
            left_lines.push(Line::styled(
                format!("{UNSELECTED_PREFIX}{chunk}"),
                self.theme.role(ThemeRole::Ink).add_modifier(Modifier::BOLD),
            ));
        }
        left_lines.push(group_gap());
        if single_column {
            for line in [
                format!("Profile: {profile_path}"),
                format!("Size:    {size}"),
                "Removing registration keeps this account's profile on disk.".to_owned(),
                "Purging also deletes the profile and its saved login.".to_owned(),
            ] {
                for chunk in wrap_cells(&line, left_w.saturating_sub(2)) {
                    left_lines.push(Line::styled(
                        format!("{UNSELECTED_PREFIX}{chunk}"),
                        self.theme.role(ThemeRole::Supporting),
                    ));
                }
            }
            left_lines.push(group_gap());
        }
        for (index, choice) in Choice::ALL.iter().enumerate() {
            left_lines.push(action_line(
                self.theme,
                index == form.choice,
                choice.label(),
                left_w,
            ));
        }
        left_lines
    }

    fn build_removal_right_lines(
        &self,
        account: &AccountConfig,
        in_purge: bool,
        profile_path: &str,
        size: &str,
        right_w: usize,
    ) -> Vec<Line<'static>> {
        let mut right_lines = vec![
            rule_heading("Profile & consequences", right_w, self.theme),
            group_gap(),
            Line::styled(
                fit_cells(
                    &format!(
                        "{}  ({})",
                        account.id,
                        provider_display_name(account.provider)
                    ),
                    right_w,
                ),
                self.theme.role(ThemeRole::Ink).add_modifier(Modifier::BOLD),
            ),
        ];
        for chunk in wrap_cells(&format!("Profile  {profile_path}"), right_w) {
            right_lines.push(Line::styled(chunk, self.theme.role(ThemeRole::Supporting)));
        }
        right_lines.push(Line::styled(
            fit_cells(&format!("Size     {size}"), right_w),
            self.theme.role(ThemeRole::Supporting),
        ));
        right_lines.push(group_gap());
        if in_purge {
            for chunk in wrap_cells(
                "Deleting the profile folder cannot be undone. It holds this account's saved login and local state. Symlinks inside it are removed, not what they point to.",
                right_w,
            ) {
                right_lines.push(Line::styled(chunk, self.theme.role(ThemeRole::Failure)));
            }
        } else {
            for chunk in wrap_cells(
                "Removing registration deletes this entry from config.toml and keeps the profile folder on disk.",
                right_w,
            ) {
                right_lines.push(Line::styled(chunk, self.theme.role(ThemeRole::Ink)));
            }
            right_lines.push(group_gap());
            for chunk in wrap_cells(
                "Purging also deletes the profile folder and its saved login after typing the exact account ID.",
                right_w,
            ) {
                right_lines.push(Line::styled(chunk, self.theme.role(ThemeRole::Attention)));
            }
        }
        right_lines
    }
}

fn scroll_window(
    lines: Vec<Line<'static>>,
    scroll: usize,
    height: usize,
    max_scroll_out: &std::cell::Cell<usize>,
) -> Vec<Line<'static>> {
    if height == 0 || lines.len() <= height {
        max_scroll_out.set(0);
        return lines;
    }
    let max_start = lines.len().saturating_sub(height);
    max_scroll_out.set(max_start);
    let start = scroll.min(max_start);
    lines.into_iter().skip(start).take(height).collect()
}

impl AccountsState {
    pub(in crate::tui::accounts) fn toggle(account: &AccountConfig) -> AccountsEffect {
        AccountsEffect::SetEnabled(account.id.clone(), !account.enabled)
    }

    /// Footer primary verb for the focused item in Account detail (when full `AccountsData` is available).
    pub(in crate::tui) fn detail_selected_verb(&self, data: AccountsData<'_>) -> &'static str {
        let Some(id) = &self.detail else {
            return "Open";
        };
        let Some(account) = data.accounts.iter().find(|account| &account.id == id) else {
            return "Back";
        };
        match self.detail_column {
            DetailColumn::Left => "Open",
            DetailColumn::Actions => {
                let idx = self
                    .detail_actions_cursor
                    .min(DetailAction::ALL.len().saturating_sub(1));
                DetailAction::ALL[idx].verb(account.enabled)
            }
        }
    }

    /// Footer primary verb for Account detail when `AccountsData` is not passed (for `run/keys`).
    pub(in crate::tui) fn detail_selected_verb_hint(&self) -> &'static str {
        match self.detail_column {
            DetailColumn::Left => "Open",
            DetailColumn::Actions => {
                let idx = self
                    .detail_actions_cursor
                    .min(DetailAction::ALL.len().saturating_sub(1));
                DetailAction::ALL[idx].verb(true)
            }
        }
    }

    /// Handles keys while `self.detail` is `Some(id)`.
    pub(in crate::tui::accounts) fn handle_open_detail_key(
        &mut self,
        code: KeyCode,
        modifiers: KeyModifiers,
        data: AccountsData<'_>,
    ) -> AccountsEffect {
        let Some(id) = self.detail.clone() else {
            return AccountsEffect::None;
        };
        let Some(account) = data.accounts.iter().find(|account| account.id == id) else {
            if matches!(code, KeyCode::Esc | KeyCode::Enter) {
                self.detail = None;
                self.detail_column = DetailColumn::Left;
                self.detail_left_cursor = 0;
                self.detail_actions_cursor = 0;
                self.notice = Some(format!("Account '{id}' is no longer available."));
            } else if code == KeyCode::Char('?') {
                self.help = true;
                self.help_scroll = 0;
            }
            return AccountsEffect::None;
        };

        let status = data.status(account);
        let tabs = DetailTab::tabs_for(account, status);
        if !tabs.contains(&self.detail_tab) {
            self.detail_tab = DetailTab::Quota;
        }
        let max_actions = DetailAction::ALL.len().saturating_sub(1);
        self.detail_actions_cursor = self.detail_actions_cursor.min(max_actions);
        let max_left = left_pane_action_count(self.detail_tab);
        self.detail_left_cursor = self.detail_left_cursor.min(max_left);

        let is_backtab = code == KeyCode::BackTab
            || (code == KeyCode::Tab && modifiers.contains(KeyModifiers::SHIFT));

        if code == KeyCode::Tab && !is_backtab {
            return self.step_detail_tab(&tabs, account, true);
        }
        if is_backtab {
            return self.step_detail_tab(&tabs, account, false);
        }

        match code {
            KeyCode::Right
            | KeyCode::Left
            | KeyCode::Down
            | KeyCode::Up
            | KeyCode::Char('j' | 'k')
            | KeyCode::Home
            | KeyCode::End
            | KeyCode::PageDown
            | KeyCode::PageUp => {
                self.handle_detail_navigation(code, max_left, max_actions);
            }
            KeyCode::Char('?') => {
                self.help = true;
                self.help_scroll = 0;
            }
            KeyCode::Esc => {
                self.notice = None;
                self.detail = None;
                self.detail_column = DetailColumn::Left;
                self.detail_left_cursor = 0;
                self.detail_actions_cursor = 0;
                self.subview_scroll = 0;
            }
            KeyCode::Char('r') => return AccountsEffect::Probe,
            KeyCode::Char('l') => return AccountsEffect::Login(account.id.clone()),
            KeyCode::Char('o') => return AccountsEffect::Options(account.id.clone()),
            KeyCode::Char('e') => self.start_edit(account),
            KeyCode::Char('d' | ' ') => return Self::toggle(account),
            KeyCode::Char('x') => {
                self.notice = None;
                self.removal = Some(RemoveForm::new(account.id.clone()));
                return AccountsEffect::MeasureProfile(account.id.clone());
            }
            KeyCode::Char('T') => return AccountsEffect::OpenTelemetry(account.id.clone()),
            KeyCode::Char('t') => {
                self.detail_tab = DetailTab::Stats;
                self.detail_column = DetailColumn::Left;
                self.detail_left_cursor = 0;
                self.subview_scroll = 0;
                return AccountsEffect::LoadTelemetry(account.id.clone());
            }
            KeyCode::Char('g') if self.detail_tab == DetailTab::Models => {
                self.scope_index = self.scope_index.wrapping_add(1);
                self.subview_scroll = 0;
            }
            KeyCode::Enter => {
                return self.activate_detail_focus(account);
            }
            _ => {}
        }
        AccountsEffect::None
    }

    fn handle_detail_navigation(&mut self, code: KeyCode, max_left: usize, max_actions: usize) {
        match code {
            KeyCode::Right => {
                if self.detail_column == DetailColumn::Left {
                    self.detail_column = DetailColumn::Actions;
                }
            }
            KeyCode::Left => {
                if self.detail_column == DetailColumn::Actions {
                    self.detail_column = DetailColumn::Left;
                }
            }
            KeyCode::Down | KeyCode::Char('j') => match self.detail_column {
                DetailColumn::Left => {
                    self.detail_left_cursor = (self.detail_left_cursor + 1).min(max_left);
                }
                DetailColumn::Actions => {
                    self.detail_actions_cursor = (self.detail_actions_cursor + 1).min(max_actions);
                }
            },
            KeyCode::Up | KeyCode::Char('k') => match self.detail_column {
                DetailColumn::Left => {
                    self.detail_left_cursor = self.detail_left_cursor.saturating_sub(1);
                }
                DetailColumn::Actions => {
                    self.detail_actions_cursor = self.detail_actions_cursor.saturating_sub(1);
                }
            },
            KeyCode::Home => match self.detail_column {
                DetailColumn::Left => {
                    self.detail_left_cursor = 0;
                    self.subview_scroll = 0;
                }
                DetailColumn::Actions => self.detail_actions_cursor = 0,
            },
            KeyCode::End => match self.detail_column {
                DetailColumn::Left => self.detail_left_cursor = max_left,
                DetailColumn::Actions => self.detail_actions_cursor = max_actions,
            },
            KeyCode::PageDown => {
                self.subview_scroll = self
                    .subview_scroll
                    .saturating_add(SUBVIEW_PAGE_STEP)
                    .min(self.last_subview_max_scroll.get());
            }
            KeyCode::PageUp => {
                self.subview_scroll = self.subview_scroll.saturating_sub(SUBVIEW_PAGE_STEP);
            }
            _ => {}
        }
    }

    fn step_detail_tab(
        &mut self,
        tabs: &[DetailTab],
        account: &AccountConfig,
        forward: bool,
    ) -> AccountsEffect {
        let cur = tabs.iter().position(|&t| t == self.detail_tab).unwrap_or(0);
        let next = if forward {
            (cur + 1) % tabs.len()
        } else {
            (cur + tabs.len() - 1) % tabs.len()
        };
        self.detail_tab = tabs[next];
        self.detail_column = DetailColumn::Left;
        self.detail_left_cursor = 0;
        self.subview_scroll = 0;
        match self.detail_tab {
            DetailTab::Stats => AccountsEffect::LoadTelemetry(account.id.clone()),
            DetailTab::Profile => AccountsEffect::MeasureProfile(account.id.clone()),
            _ => AccountsEffect::None,
        }
    }

    fn activate_detail_focus(&mut self, account: &AccountConfig) -> AccountsEffect {
        match self.detail_column {
            DetailColumn::Left => {
                if self.detail_left_cursor > 0 {
                    match self.detail_tab {
                        DetailTab::Sessions => {
                            return AccountsEffect::OpenSessions(account.id.clone());
                        }
                        DetailTab::Stats => {
                            return AccountsEffect::OpenTelemetry(account.id.clone());
                        }
                        _ => {}
                    }
                } else {
                    match self.detail_tab {
                        DetailTab::Stats => {
                            return AccountsEffect::LoadTelemetry(account.id.clone());
                        }
                        DetailTab::Profile => {
                            return AccountsEffect::MeasureProfile(account.id.clone());
                        }
                        _ => {}
                    }
                }
                AccountsEffect::None
            }
            DetailColumn::Actions => {
                let action = DetailAction::ALL[self
                    .detail_actions_cursor
                    .min(DetailAction::ALL.len().saturating_sub(1))];
                self.activate_detail_action(action, account)
            }
        }
    }

    fn activate_detail_action(
        &mut self,
        action: DetailAction,
        account: &AccountConfig,
    ) -> AccountsEffect {
        match action {
            DetailAction::Run => {
                if account.enabled {
                    AccountsEffect::Run(account.id.clone())
                } else {
                    self.notice = Some("Enable the account before running on it.".to_owned());
                    AccountsEffect::None
                }
            }
            DetailAction::Options => AccountsEffect::Options(account.id.clone()),
            DetailAction::Probe => AccountsEffect::Probe,
            DetailAction::Login => AccountsEffect::Login(account.id.clone()),
            DetailAction::Edit => {
                self.start_edit(account);
                AccountsEffect::None
            }
            DetailAction::TogglePause => Self::toggle(account),
            DetailAction::Remove => {
                self.notice = None;
                self.removal = Some(RemoveForm::new(account.id.clone()));
                AccountsEffect::MeasureProfile(account.id.clone())
            }
        }
    }
}

/// Shortens canonical 36-byte UUID session IDs to their 8-character prefix so turn counts fit.
fn short_session_id(id: &str) -> &str {
    let bytes = id.as_bytes();
    let is_uuid = bytes.len() == 36
        && bytes[8] == b'-'
        && bytes[13] == b'-'
        && bytes[18] == b'-'
        && bytes[23] == b'-'
        && bytes
            .iter()
            .enumerate()
            .all(|(i, b)| matches!(i, 8 | 13 | 18 | 23) || b.is_ascii_hexdigit());
    if is_uuid { &id[..8] } else { id }
}

#[cfg(test)]
mod detail_polish_tests {
    use super::short_session_id;

    #[test]
    fn short_session_id_trims_canonical_uuid_only() {
        assert_eq!(
            short_session_id("ed3fec2b-ee4c-4bdd-8b03-d5a15f862b91"),
            "ed3fec2b"
        );
        assert_eq!(short_session_id("custom-session-42"), "custom-session-42");
    }
}
