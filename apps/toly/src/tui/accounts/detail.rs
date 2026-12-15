//! Account inspection detail, subviews (Quota, Models, Profile, Stats), and legacy form renderers.

use super::edit::{EditForm, Field};
use super::modes::provider_display_name;
use super::remove::{Choice, FolderSize, RemoveForm};
use super::view::{AccountsFrame, format_local_reset, render_scrollable_lines};
use super::{AccountsData, AccountsEffect, AccountsState};
use crate::tui::quota::{
    QuotaReading, model_scopes, model_visible, quota_track, quota_view_lines, span, window_label,
};
use crate::tui::telemetry::side_panel_lines;
use crate::tui::theme::ThemeRole;
use crate::tui::view::{
    BodyTracks, FooterBehavior, ResponsiveShellSpec, ShellHints, ShellLayout, ShellStatus,
    ShellTier, SpanningBands, TrackOrder, UNSELECTED_PREFIX, action_line, display_width, fit_cells,
    fit_path_cells, group_gap, plain_account_error, render_backdrop, render_passive_track,
    render_responsive_shell, stepped, wrap_cells,
};
use chrono::{DateTime, TimeDelta, Utc};
use crossterm::event::KeyCode;
use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::style::Modifier;
use ratatui::text::{Line, Span};
use ratatui::widgets::{Paragraph, Wrap};
use toly_core::{AccountConfig, AccountStatus, ModelBucket, ProviderKind, WindowPeriod};

/// Legacy inner tabs kept for compatibility with external references.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
#[allow(dead_code)]
pub(in crate::tui) enum DetailTab {
    #[default]
    Quota,
    Sessions,
    Profile,
    Stats,
}

impl DetailTab {
    #[allow(dead_code)]
    pub(super) const ALL: [Self; 4] = [Self::Quota, Self::Sessions, Self::Profile, Self::Stats];

    #[allow(dead_code)]
    pub(super) fn step(self, forward: bool) -> Self {
        let at = Self::ALL.iter().position(|&t| t == self).unwrap_or(0);
        Self::ALL[stepped(at, Self::ALL.len(), forward)]
    }
}

/// Read-only or linked subview opened from Account Detail.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::tui) enum DetailSubview {
    Quota,
    Models,
    Profile,
    Stats,
}

impl DetailSubview {
    const fn title(self) -> &'static str {
        match self {
            Self::Quota => "Quota",
            Self::Models => "Models",
            Self::Profile => "Profile",
            Self::Stats => "Stats",
        }
    }
}

/// Selectable rows on the Account Detail screen.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum DetailRow {
    Quota,
    Models,
    Sessions,
    Profile,
    Stats,
    Run,
    ContinueLast,
    Options,
    Login,
    Edit,
    ToggleEnabled,
    Remove,
}

impl DetailRow {
    const fn verb(self, enabled: bool) -> &'static str {
        match self {
            Self::Quota => "Quota",
            Self::Models => "Models",
            Self::Sessions => "Sessions",
            Self::Profile => "Profile",
            Self::Stats => "Stats",
            Self::Run => "Run",
            Self::ContinueLast => "Continue",
            Self::Options => "Options",
            Self::Login => "Log in",
            Self::Edit => "Edit",
            Self::ToggleEnabled => {
                if enabled {
                    "Disable"
                } else {
                    "Enable"
                }
            }
            Self::Remove => "Remove",
        }
    }
}

/// Columns of an edit field line that its value cannot use.
const FIELD_MARGIN: usize = 16;
/// Bytes of one size unit in the next one.
const BYTES_PER_STEP: u64 = 1024;
/// Lines scrolled per PageUp/PageDown in detail subviews.
const SUBVIEW_PAGE_STEP: usize = 6;
/// Label column width in detail rows.
const DETAIL_LABEL_WIDTH: usize = 13;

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
    let mut lines = vec![format!("sharing  {mode}")];
    lines.extend(provider_limit(account.provider).map(|limit| format!("limit    {limit}")));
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

fn detail_rows(account: &AccountConfig, status: Option<&AccountStatus>) -> Vec<DetailRow> {
    let mut rows = vec![DetailRow::Quota];
    if has_models_catalog(account, status) {
        rows.push(DetailRow::Models);
    }
    rows.extend([
        DetailRow::Sessions,
        DetailRow::Profile,
        DetailRow::Stats,
        DetailRow::Run,
        DetailRow::ContinueLast,
        DetailRow::Options,
        DetailRow::Login,
        DetailRow::Edit,
        DetailRow::ToggleEnabled,
        DetailRow::Remove,
    ]);
    rows
}

fn quota_row_summary(status: Option<&AccountStatus>, now: DateTime<Utc>) -> String {
    let Some(st) = status else {
        return "Quota unknown".to_owned();
    };
    let mut parts: Vec<String> = st
        .windows
        .iter()
        .filter(|w| w.remaining.is_some() && !w.has_reset_at(now))
        .take(2)
        .map(|w| {
            let pct = w.remaining.expect("checked some");
            let label = match w.period() {
                Some(period) => period.label(),
                None => w.window_name.as_str(),
            };
            let tilde = if st.last_probe_error.is_some()
                || w.state(st.last_probed_at, now) != toly_core::WindowState::Fresh
            {
                "~"
            } else {
                ""
            };
            format!("{label} {tilde}{pct} left")
        })
        .collect();
    if parts.is_empty() {
        if let Some(cd) = st.active_cooldown(&ModelBucket::default_bucket(), now) {
            let rem = cd.remaining(now).map_or_else(String::new, span);
            return if rem.is_empty() {
                "Cooldown active".to_owned()
            } else {
                format!("Cooldown · Resets in {rem}")
            };
        }
        if st.windows.iter().any(toly_core::QuotaWindow::is_unlimited) {
            return "Unlimited".to_owned();
        }
        if let Some(budget) = &st.key_budget {
            return format!("Budget ${}", budget.remaining_usd);
        }
        if let Some(metric) = st.metrics.first() {
            return metric.compact_label(st.last_probe_error.is_some());
        }
        if st.windows.iter().any(|w| w.has_reset_at(now)) {
            return "Reset expected · unverified".to_owned();
        }
        if st.last_probe_error.is_some() {
            return "Probe failed".to_owned();
        }
        return "Quota unknown".to_owned();
    }
    if parts.len() == 1
        && let Some(reset) = st.soonest_reset(&ModelBucket::default_bucket(), now)
    {
        parts.push(format!(
            "Resets in {}",
            span(reset.signed_duration_since(now))
        ));
    }
    parts.join(" · ")
}

fn checked_label(status: Option<&AccountStatus>, now: DateTime<Utc>) -> String {
    status.and_then(|s| s.last_probed_at).map_or_else(
        || "Never checked".to_owned(),
        |at| {
            format!(
                "Checked {} ago",
                span(now.signed_duration_since(at).max(TimeDelta::zero()))
            )
        },
    )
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

    /// Renders Account Detail or one of its inspection subviews (`Quota`, `Models`, `Profile`, `Stats`).
    pub(super) fn render_detail(&self, frame: &mut Frame<'_>, area: Rect, account: &AccountConfig) {
        if let Some(subview) = self.state.detail_subview {
            match subview {
                DetailSubview::Quota => self.render_quota_subview(frame, area, account),
                DetailSubview::Models => self.render_models_subview(frame, area, account),
                DetailSubview::Profile => self.render_profile_subview(frame, area, account),
                DetailSubview::Stats => self.render_stats_subview(frame, area, account),
            }
            return;
        }

        let status = self.data.status(account);
        let state = self.data.state_of(account);
        let status_bar = self.detail_status_bar(account, status);
        let Some(probe) = ShellLayout::compute_responsive(
            area,
            BodyTracks::TwoTracks(TrackOrder::NarrowerFirst),
            SpanningBands::default(),
            FooterBehavior::Responsive { content_rows: 0 },
            status_bar.is_some(),
        ) else {
            let _ = render_backdrop(frame, self.theme);
            return;
        };

        let rows = detail_rows(account, status);
        let cursor = self.state.detail_cursor.min(rows.len().saturating_sub(1));
        let selected_row = rows[cursor];
        let title = format!("Toly / Accounts / {}", account.id);
        let context = Self::detail_context(account, status, state);
        let width = usize::from(probe.primary.width);

        let mut lines: Vec<Line<'static>> = Vec::new();
        let mut selected_line = 0usize;

        // Wrap full ID in body if header clipped it at narrow terminals.
        if display_width(&title) > width {
            for wrapped in wrap_cells(account.id.as_str(), width.saturating_sub(2)) {
                lines.push(Line::styled(
                    format!("{UNSELECTED_PREFIX}{wrapped}"),
                    self.theme.role(ThemeRole::Ink),
                ));
            }
            lines.push(group_gap());
        }

        for (idx, &row) in rows.iter().enumerate() {
            if matches!(row, DetailRow::Run | DetailRow::Login) {
                lines.push(group_gap());
            }
            let selected = idx == cursor;
            if selected {
                selected_line = lines.len();
            }
            lines.push(self.detail_row_line(account, status, row, selected, width));
        }

        let supporting = probe.preview.map(|preview| {
            self.build_detail_supporting(account, status, usize::from(preview.width), probe.tier)
        });
        let right_rows = supporting
            .as_ref()
            .map_or(0, |(_, right_lines)| 1 + right_lines.len());
        let content_rows = u16::try_from(lines.len().max(right_rows)).unwrap_or(u16::MAX);

        let spec = ResponsiveShellSpec {
            title: &title,
            title_right: None,
            context: &context,
            selected_action: Some(selected_row.verb(account.enabled)),
            hints: ShellHints {
                esc_label: Some("Back"),
                menu: true,
                help: true,
                secondary: &[
                    ("o", "Options"),
                    ("e", "Edit"),
                    ("l", "Log in"),
                    ("r", "Probe"),
                ],
                override_mode: None,
            },
            status: status_bar.as_ref().map(|(text, role)| ShellStatus {
                text: text.as_str(),
                role: *role,
            }),
            tracks: BodyTracks::TwoTracks(TrackOrder::NarrowerFirst),
            bands: SpanningBands::default(),
            footer: FooterBehavior::Responsive { content_rows },
        };
        let Some(regions) = render_responsive_shell(frame, area, &spec, self.theme) else {
            return;
        };

        let visible_lines =
            render_scrollable_lines(lines, selected_line, usize::from(regions.primary.height));
        frame.render_widget(Paragraph::new(visible_lines), regions.primary);

        if let (Some(preview), Some((heading, right_lines))) = (regions.preview, supporting) {
            render_passive_track(frame, preview, Some(heading), &right_lines, self.theme);
        }
    }

    fn detail_context(
        account: &AccountConfig,
        status: Option<&AccountStatus>,
        state: super::AccountState,
    ) -> String {
        let mut parts = vec![provider_display_name(account.provider).to_owned()];
        if !account.label.as_str().is_empty() && account.label.as_str() != account.id.as_str() {
            parts.push(account.label.to_string());
        }
        parts.push(format!("Login {}", AccountStatus::login_label(status)));
        parts.push(state.label().to_owned());
        parts.join("  ·  ")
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
                Some(hint) => format!("{summary} · {hint}"),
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

    fn detail_row_line(
        &self,
        account: &AccountConfig,
        status: Option<&AccountStatus>,
        row: DetailRow,
        selected: bool,
        width: usize,
    ) -> Line<'static> {
        let active_sessions = status.map_or(0, |s| s.sessions.count());
        let models_count = status.map_or(0, |s| {
            s.model_buckets
                .keys()
                .filter(|model| model_visible(s, model))
                .count()
        });
        let turns = self
            .telemetry
            .and_then(|map| map.get(&account.id))
            .map_or(0, |sum| sum.turns);

        let (label, detail) = match row {
            DetailRow::Quota => (
                "Quota".to_owned(),
                Some(quota_row_summary(status, self.data.now)),
            ),
            DetailRow::Models => (
                "Models".to_owned(),
                Some(if models_count == 0 {
                    "OpenCode catalog".to_owned()
                } else {
                    format!("{models_count} models")
                }),
            ),
            DetailRow::Sessions => (
                "Sessions".to_owned(),
                Some(if active_sessions > 0 {
                    format!("Current folder · {active_sessions} active")
                } else {
                    "Current folder".to_owned()
                }),
            ),
            DetailRow::Profile => (
                "Profile".to_owned(),
                Some(format!("Priority {}", account.priority)),
            ),
            DetailRow::Stats => (
                "Stats".to_owned(),
                Some(if turns > 0 {
                    format!("{turns} turns")
                } else {
                    "Local session metrics".to_owned()
                }),
            ),
            DetailRow::Run => (format!("Run on {}", account.id), None),
            DetailRow::ContinueLast => ("Continue last in this folder".to_owned(), None),
            DetailRow::Options => ("Run with options".to_owned(), None),
            DetailRow::Login => ("Log in".to_owned(), None),
            DetailRow::Edit => ("Edit account".to_owned(), None),
            DetailRow::ToggleEnabled => (
                if account.enabled {
                    "Disable account".to_owned()
                } else {
                    "Enable account".to_owned()
                },
                None,
            ),
            DetailRow::Remove => ("Remove account".to_owned(), None),
        };

        let Some(detail_text) = detail else {
            return action_line(self.theme, selected, &label, width);
        };
        let label_col = format!("{label:<DETAIL_LABEL_WIDTH$}");
        let body = format!("{label_col} {detail_text}");
        if selected {
            return action_line(self.theme, true, &body, width);
        }
        let max_detail = width.saturating_sub(2 + DETAIL_LABEL_WIDTH + 1);
        Line::from(vec![
            Span::styled(UNSELECTED_PREFIX, self.theme.role(ThemeRole::Ink)),
            Span::styled(label_col, self.theme.role(ThemeRole::Ink)),
            Span::raw(" "),
            Span::styled(
                fit_cells(&detail_text, max_detail),
                self.theme.role(ThemeRole::Supporting),
            ),
        ])
    }

    fn build_detail_supporting(
        &self,
        account: &AccountConfig,
        status: Option<&AccountStatus>,
        preview_w: usize,
        tier: ShellTier,
    ) -> (&'static str, Vec<Line<'static>>) {
        let mut lines: Vec<Line<'static>> = Vec::new();
        if self.state.show_telemetry {
            let summary = self.telemetry.and_then(|map| map.get(&account.id));
            lines.extend(side_panel_lines(summary, self.theme));
            lines.push(group_gap());
        }
        self.append_supporting_quota(&mut lines, account, status, preview_w, tier);
        lines.push(group_gap());
        self.append_profile_facts(
            &mut lines,
            account,
            Some(AccountStatus::login_label(status)),
            preview_w,
            tier,
        );
        let heading = if self.state.show_telemetry {
            "Stats & summary"
        } else {
            "Account summary"
        };
        (heading, lines)
    }

    fn append_supporting_quota(
        &self,
        lines: &mut Vec<Line<'static>>,
        account: &AccountConfig,
        status: Option<&AccountStatus>,
        preview_w: usize,
        tier: ShellTier,
    ) {
        let now = self.data.now;
        lines.push(Line::styled(
            format!("Quota ({})", checked_label(status, now)),
            self.theme
                .role(ThemeRole::Heading)
                .add_modifier(Modifier::BOLD),
        ));
        let Some(st) = status else {
            lines.push(Line::styled(
                "No quota reading yet.",
                self.theme.role(ThemeRole::Supporting),
            ));
            return;
        };
        let win_w = if tier == ShellTier::FullScreen {
            16
        } else {
            12
        };
        let quota_w = 22;
        if !st.windows.is_empty() {
            let reset_w = preview_w.saturating_sub(win_w + 1 + quota_w + 1);
            lines.push(Line::styled(
                format!(
                    "{:<win_w$} {:<quota_w$} {}",
                    "Window",
                    "Quota left",
                    fit_cells("Resets (local)", reset_w)
                ),
                self.theme.role(ThemeRole::Supporting),
            ));
        }
        for win in &st.windows {
            let reading = QuotaReading::from_window(
                win,
                st.last_probed_at,
                st.last_probe_error.is_some(),
                now,
            );
            let raw_name = window_label(Some(account.provider), win);
            let name = if win.period() == Some(WindowPeriod::Week) && raw_name == "week" {
                "Week".to_owned()
            } else {
                raw_name
            };
            let reset_text = match win.resets_at {
                Some(at) if at > now => format!(
                    "{} ({})",
                    format_local_reset(at, now),
                    span(at.signed_duration_since(now))
                ),
                Some(_) => "Reset expected".to_owned(),
                None => "--".to_owned(),
            };
            let text = format!(
                "{:<win_w$} {:<quota_w$} {reset_text}",
                fit_cells(&name, win_w),
                fit_cells(&reading.format_with_track(), quota_w),
            );
            lines.push(Line::styled(
                fit_cells(&text, preview_w),
                reading.style(win.is_exhausted_at(now), self.theme),
            ));
        }
        self.append_supporting_quota_extras(lines, account, st, preview_w);
    }

    fn append_supporting_quota_extras(
        &self,
        lines: &mut Vec<Line<'static>>,
        account: &AccountConfig,
        st: &AccountStatus,
        preview_w: usize,
    ) {
        let now = self.data.now;
        for cd in st.cooldowns.iter().filter(|c| c.is_active(now)) {
            let rem = cd.remaining(now).map_or_else(String::new, span);
            let local = format_local_reset(cd.resets_at, now);
            for wrapped in wrap_cells(
                &format!("Cooldown ({}): {} · {local} ({rem})", cd.bucket, cd.reason),
                preview_w,
            ) {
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
                Some(hint) => format!("Probe error: {summary} ({hint})"),
                None => format!("Probe error: {summary}"),
            };
            let role = if failure.is_authentication() {
                ThemeRole::Attention
            } else {
                ThemeRole::Failure
            };
            for wrapped in wrap_cells(&msg, preview_w) {
                lines.push(Line::styled(wrapped, self.theme.role(role)));
            }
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
        if st.windows.is_empty() && st.key_budget.is_none() && st.metrics.is_empty() {
            lines.push(Line::styled(
                "No quota windows measured.",
                self.theme.role(ThemeRole::Supporting),
            ));
        }
    }

    pub(super) fn append_profile_facts(
        &self,
        lines: &mut Vec<Line<'static>>,
        account: &AccountConfig,
        login_summary: Option<&str>,
        preview_w: usize,
        tier: ShellTier,
    ) {
        lines.push(Line::styled(
            "Profile",
            self.theme
                .role(ThemeRole::Heading)
                .add_modifier(Modifier::BOLD),
        ));
        if let Some(login) = login_summary {
            lines.push(Line::styled(
                format!(
                    "priority {}  ·  {}  ·  login {login}",
                    account.priority,
                    if account.enabled {
                        "enabled"
                    } else {
                        "disabled"
                    },
                ),
                self.theme.role(ThemeRole::Supporting),
            ));
        }
        let profile_path = (self.profile)(account);
        if tier == ShellTier::FullScreen {
            for wrapped in wrap_cells(&format!("profile  {profile_path}"), preview_w) {
                lines.push(Line::styled(
                    wrapped,
                    self.theme.role(ThemeRole::Supporting),
                ));
            }
        } else {
            let fitted = fit_path_cells(&profile_path, preview_w.saturating_sub(9));
            lines.push(Line::styled(
                format!("profile  {fitted}"),
                self.theme.role(ThemeRole::Supporting),
            ));
        }
        if let Some(bin) = &account.binary_override {
            lines.push(Line::styled(
                format!("binary   {bin}"),
                self.theme.role(ThemeRole::Supporting),
            ));
        }
        for line in sharing_lines(account) {
            for wrapped in wrap_cells(&line, preview_w) {
                lines.push(Line::styled(
                    wrapped,
                    self.theme.role(ThemeRole::Supporting),
                ));
            }
        }
        if login_summary.is_none()
            && let Some(connected) = account.connected_at
        {
            lines.push(Line::styled(
                format!(
                    "added    {}  ·  priority {}",
                    connected.format("%Y-%m-%d"),
                    account.priority
                ),
                self.theme.role(ThemeRole::Supporting),
            ));
        }
        if !account.shared_home_links.is_empty() {
            let extra_links = account
                .shared_home_links
                .iter()
                .map(ToString::to_string)
                .collect::<Vec<_>>()
                .join(", ");
            for wrapped in wrap_cells(&format!("links    {extra_links}"), preview_w) {
                lines.push(Line::styled(
                    wrapped,
                    self.theme.role(ThemeRole::Supporting),
                ));
            }
        }
    }

    fn render_quota_subview(&self, frame: &mut Frame<'_>, area: Rect, account: &AccountConfig) {
        let status = self.data.status(account);
        let now = self.data.now;
        let title = format!("Toly / Accounts / {} / Quota", account.id);
        let context = format!(
            "{}  ·  {}  ·  {}",
            provider_display_name(account.provider),
            self.data.state_of(account).label(),
            checked_label(status, now)
        );
        let status_text = self.state.notice.as_deref().or(self.status);
        let Some(probe) = ShellLayout::compute_responsive(
            area,
            BodyTracks::SingleColumn,
            SpanningBands::default(),
            FooterBehavior::Responsive { content_rows: 0 },
            status_text.is_some(),
        ) else {
            let _ = render_backdrop(frame, self.theme);
            return;
        };
        let width = usize::from(probe.primary.width);
        let mut lines = self.quota_subview_lines(account, status, width);
        lines.push(group_gap());
        lines.push(action_line(self.theme, true, "Probe quota", width));

        let spec = ResponsiveShellSpec {
            title: &title,
            title_right: None,
            context: &context,
            selected_action: Some("Probe"),
            hints: ShellHints {
                esc_label: Some("Back"),
                menu: true,
                help: true,
                secondary: &[("r", "Probe")],
                override_mode: None,
            },
            status: status_text.map(|text| ShellStatus {
                text,
                role: ThemeRole::Supporting,
            }),
            tracks: BodyTracks::SingleColumn,
            bands: SpanningBands::default(),
            footer: FooterBehavior::Responsive {
                content_rows: u16::try_from(lines.len()).unwrap_or(u16::MAX),
            },
        };
        let Some(regions) = render_responsive_shell(frame, area, &spec, self.theme) else {
            return;
        };

        let shown = scroll_window(
            lines,
            self.state.subview_scroll,
            usize::from(regions.primary.height),
            &self.state.last_subview_max_scroll,
        );
        frame.render_widget(Paragraph::new(shown), regions.primary);
    }

    fn quota_trouble_lines(
        &self,
        account: &AccountConfig,
        st: &AccountStatus,
        wrap_w: usize,
    ) -> Vec<Line<'static>> {
        let now = self.data.now;
        let mut lines = Vec::new();
        for cd in st.cooldowns.iter().filter(|c| c.is_active(now)) {
            let left = cd.remaining(now).map_or_else(String::new, span);
            let msg = format!("Cooldown {} for {left}: {}", cd.bucket, cd.reason);
            for wrapped in wrap_cells(&msg, wrap_w) {
                lines.push(Line::styled(
                    format!("{UNSELECTED_PREFIX}{wrapped}"),
                    self.theme.role(ThemeRole::Attention),
                ));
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
            for wrapped in wrap_cells(&msg, wrap_w) {
                lines.push(Line::styled(
                    format!("{UNSELECTED_PREFIX}{wrapped}"),
                    self.theme.role(role),
                ));
            }
        }
        lines
    }

    fn quota_subview_lines(
        &self,
        account: &AccountConfig,
        status: Option<&AccountStatus>,
        width: usize,
    ) -> Vec<Line<'static>> {
        let now = self.data.now;
        let wrap_w = width.saturating_sub(2);
        let Some(st) = status else {
            return vec![Line::styled(
                format!("{UNSELECTED_PREFIX}No quota data yet. Press r or select Probe quota."),
                self.theme.role(ThemeRole::Supporting),
            )];
        };

        let mut lines = self.quota_trouble_lines(account, st, wrap_w);
        if !lines.is_empty() {
            lines.push(group_gap());
        }

        let mut had_reading = self.append_quota_windows(&mut lines, account, st, width);
        if st.key_budget.is_some() || !st.metrics.is_empty() {
            had_reading = true;
            let win_lines = st
                .windows
                .iter()
                .filter(|w| w.remaining.is_some() || w.is_unlimited())
                .count();
            for line in
                quota_view_lines(Some(account.provider), Some(st), now, false, 0, self.theme)
                    .into_iter()
                    .skip(win_lines)
            {
                for wrapped in wrap_cells(&line.to_string(), wrap_w) {
                    lines.push(Line::styled(
                        format!("{UNSELECTED_PREFIX}{wrapped}"),
                        self.theme.role(ThemeRole::Ink),
                    ));
                }
            }
        }
        if !had_reading {
            let msg = if st.has_confirmed_auth() {
                "Quota unavailable for this provider."
            } else if st.last_probe_error.is_some() {
                "No saved quota reading."
            } else {
                "No quota reading yet. Press r or select Probe quota."
            };
            lines.push(Line::styled(
                format!("{UNSELECTED_PREFIX}{msg}"),
                self.theme.role(ThemeRole::Supporting),
            ));
        }
        lines
    }

    fn append_quota_windows(
        &self,
        lines: &mut Vec<Line<'static>>,
        account: &AccountConfig,
        st: &AccountStatus,
        width: usize,
    ) -> bool {
        let now = self.data.now;
        let wrap_w = width.saturating_sub(2);
        let wide = width >= 90;
        let windows_to_show: Vec<_> = st
            .windows
            .iter()
            .filter(|w| w.remaining.is_some() || w.is_unlimited() || w.has_reset_at(now))
            .collect();
        if windows_to_show.is_empty() {
            return false;
        }
        if wide {
            lines.push(Line::styled(
                format!(
                    "{UNSELECTED_PREFIX}{:<16} {:<38} {:<16} {}",
                    "Window", "Quota left", "Resets (local)", "Countdown"
                ),
                self.theme
                    .role(ThemeRole::Heading)
                    .add_modifier(Modifier::BOLD),
            ));
        }
        for window in windows_to_show {
            let name = window_label(Some(account.provider), window);
            let reading = QuotaReading::from_window(
                window,
                st.last_probed_at,
                st.last_probe_error.is_some(),
                now,
            );
            if wide {
                let (local_reset, countdown) = match window.resets_at {
                    Some(at) if at > now => (
                        format_local_reset(at, now),
                        format!("in {}", span(at.signed_duration_since(now))),
                    ),
                    Some(_) => ("Reset expected".to_owned(), "--".to_owned()),
                    None => ("--".to_owned(), "--".to_owned()),
                };
                let text = format!(
                    "{:<16} {:<38} {:<16} {countdown}",
                    fit_cells(&name, 16),
                    fit_cells(&reading.format_with_track(), 38),
                    fit_cells(&local_reset, 16),
                );
                lines.push(Line::styled(
                    format!("{UNSELECTED_PREFIX}{}", fit_cells(&text, wrap_w)),
                    reading.style(window.is_exhausted_at(now), self.theme),
                ));
            } else {
                let reset = match window.resets_at {
                    Some(at) if at > now => {
                        format!(" · Resets in {}", span(at.signed_duration_since(now)))
                    }
                    _ => String::new(),
                };
                let text = format!("{name:<14} {}{reset}", reading.format_with_track());
                for wrapped in wrap_cells(&text, wrap_w) {
                    lines.push(Line::styled(
                        format!("{UNSELECTED_PREFIX}{wrapped}"),
                        reading.style(window.is_exhausted_at(now), self.theme),
                    ));
                }
            }
        }
        true
    }

    fn render_models_subview(&self, frame: &mut Frame<'_>, area: Rect, account: &AccountConfig) {
        let status = self.data.status(account);
        let scopes = status.map(model_scopes).unwrap_or_default();
        let active_scope = scopes
            .get(self.state.scope_index % scopes.len().max(1))
            .cloned();
        let models: Vec<&ModelBucket> = status
            .map(|st| {
                st.model_buckets
                    .iter()
                    .filter(|(model, scope)| {
                        active_scope.as_ref() == Some(*scope) && model_visible(st, model)
                    })
                    .map(|(model, _)| model)
                    .collect()
            })
            .unwrap_or_default();

        let title = format!("Toly / Accounts / {} / Models", account.id);
        let scope_label = active_scope
            .as_ref()
            .map_or_else(|| "All".to_owned(), ToString::to_string);
        let context = format!("Scope: {scope_label}  ·  {} models", models.len());
        let secondary: &[(&str, &str)] = if scopes.len() > 1 {
            &[("g", "Next scope")]
        } else {
            &[]
        };
        let action_verb = if scopes.len() > 1 {
            "Next scope"
        } else {
            "Back"
        };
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
        let lines = self.models_subview_lines(account, status, &models, scopes.len(), width);

        let spec = ResponsiveShellSpec {
            title: &title,
            title_right: None,
            context: &context,
            selected_action: Some(action_verb),
            hints: ShellHints {
                esc_label: Some("Back"),
                menu: true,
                help: true,
                secondary,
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
        let shown = scroll_window(
            lines,
            self.state.subview_scroll,
            usize::from(regions.primary.height),
            &self.state.last_subview_max_scroll,
        );
        frame.render_widget(Paragraph::new(shown), regions.primary);
    }

    fn models_subview_lines(
        &self,
        account: &AccountConfig,
        status: Option<&AccountStatus>,
        models: &[&ModelBucket],
        scope_count: usize,
        width: usize,
    ) -> Vec<Line<'static>> {
        let model_col_w = if width >= 90 { 32 } else { 20 };
        let mut lines: Vec<Line<'static>> = Vec::new();
        if models.is_empty() {
            let msg = if account.provider == ProviderKind::Opencode {
                "No models in catalog yet. Press r on Quota to refresh."
            } else {
                "Model catalog is available for OpenCode accounts."
            };
            lines.push(Line::styled(
                format!("{UNSELECTED_PREFIX}{msg}"),
                self.theme.role(ThemeRole::Supporting),
            ));
        } else if let Some(st) = status {
            for model in models {
                let remaining = st.lowest_remaining_percent(model, self.data.now);
                let blocked = st.active_cooldown(model, self.data.now).is_some();
                let reading_text = match remaining {
                    Some(pct) => format!("{} {pct} left", quota_track(pct.value())),
                    None => "unknown".to_owned(),
                };
                let line_text = format!(
                    "{:<model_col_w$} {}",
                    fit_cells(model.as_str(), model_col_w),
                    reading_text
                );
                let style = if blocked {
                    self.theme.role(ThemeRole::Failure)
                } else {
                    self.theme.role(ThemeRole::Ink)
                };
                lines.push(Line::styled(
                    format!(
                        "{UNSELECTED_PREFIX}{}",
                        fit_cells(&line_text, width.saturating_sub(2))
                    ),
                    style,
                ));
            }
        }
        lines.push(group_gap());
        let row_label = if scope_count > 1 {
            "Next model scope"
        } else {
            "Back to account"
        };
        lines.push(action_line(self.theme, true, row_label, width));
        lines
    }

    fn render_profile_subview(&self, frame: &mut Frame<'_>, area: Rect, account: &AccountConfig) {
        let status = self.data.status(account);
        let title = format!("Toly / Accounts / {} / Profile", account.id);
        let context = format!(
            "{}  ·  Priority {}  ·  Login {}",
            provider_display_name(account.provider),
            account.priority,
            AccountStatus::login_label(status)
        );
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
        let wrap_w = width.saturating_sub(2);
        let profile_path = (self.profile)(account);
        let mut raw_lines = vec![
            format!("ID        {}", account.id),
            format!("Provider  {}", provider_display_name(account.provider)),
            format!("Label     {}", account.label),
            format!("Priority  {}", account.priority),
            format!(
                "Status    {}",
                if account.enabled {
                    "Enabled"
                } else {
                    "Disabled"
                }
            ),
            format!("Login     {}", AccountStatus::login_label(status)),
            format!("Profile   {profile_path}"),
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
            raw_lines.push(format!("Extra links  {links}"));
        }

        let mut lines: Vec<Line<'static>> = Vec::new();
        for raw in raw_lines {
            for wrapped in wrap_cells(&raw, wrap_w) {
                lines.push(Line::styled(
                    format!("{UNSELECTED_PREFIX}{wrapped}"),
                    self.theme.role(ThemeRole::Ink),
                ));
            }
        }
        lines.push(group_gap());
        lines.push(action_line(self.theme, true, "Edit account", width));

        let spec = ResponsiveShellSpec {
            title: &title,
            title_right: None,
            context: &context,
            selected_action: Some("Edit"),
            hints: ShellHints {
                esc_label: Some("Back"),
                menu: true,
                help: true,
                secondary: &[("e", "Edit")],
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
        let shown = scroll_window(
            lines,
            self.state.subview_scroll,
            usize::from(regions.primary.height),
            &self.state.last_subview_max_scroll,
        );
        frame.render_widget(Paragraph::new(shown), regions.primary);
    }

    fn render_stats_subview(&self, frame: &mut Frame<'_>, area: Rect, account: &AccountConfig) {
        let title = format!("Toly / Accounts / {} / Stats", account.id);
        let context = format!(
            "{}  ·  Local session metrics",
            provider_display_name(account.provider)
        );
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
        let summary = self.telemetry.and_then(|map| map.get(&account.id));
        let mut lines: Vec<Line<'static>> = side_panel_lines(summary, self.theme)
            .into_iter()
            .map(|line| {
                let mut spans = vec![Span::raw(UNSELECTED_PREFIX)];
                spans.extend(line.spans);
                Line::from(spans)
            })
            .collect();
        if let Some(sum) = summary
            && !sum.recent_sessions.is_empty()
        {
            lines.push(group_gap());
            lines.push(Line::styled(
                format!("{UNSELECTED_PREFIX}Recent sessions"),
                self.theme.role(ThemeRole::Heading),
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
                        session.session_id, session.turns
                    ),
                    width.saturating_sub(2),
                );
                lines.push(Line::styled(
                    format!("{UNSELECTED_PREFIX}{text}"),
                    self.theme.role(ThemeRole::Supporting),
                ));
            }
        }
        lines.push(group_gap());
        lines.push(action_line(
            self.theme,
            true,
            &format!("Open Usage for {}", account.id),
            width,
        ));

        let spec = ResponsiveShellSpec {
            title: &title,
            title_right: None,
            context: &context,
            selected_action: Some("Usage"),
            hints: ShellHints {
                esc_label: Some("Back"),
                menu: true,
                help: true,
                secondary: &[("T", "Usage")],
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
        let shown = scroll_window(
            lines,
            self.state.subview_scroll,
            usize::from(regions.primary.height),
            &self.state.last_subview_max_scroll,
        );
        frame.render_widget(Paragraph::new(shown), regions.primary);
    }

    /// Legacy Edit form renderer kept intact for M.
    pub(super) fn render_edit(
        &self,
        frame: &mut Frame<'_>,
        area: Rect,
        account: &AccountConfig,
        form: &EditForm,
    ) {
        let width = usize::from(area.width).saturating_sub(FIELD_MARGIN);
        let field = |name: &str, value: &str, field: Field| {
            let typing = form.field == field;
            let skipped = value.chars().count().saturating_sub(width);
            let shown: String = value.chars().skip(skipped).collect();
            let cursor = if typing { "_" } else { "" };
            let line = Line::raw(format!("{name:<10}[{shown}{cursor}]"));
            if typing {
                line.style(self.theme.selected())
            } else {
                line
            }
        };
        let mut lines = vec![
            Line::styled(
                format!("{} ({})", account.id, account.provider),
                self.theme.heading(),
            ),
            Line::raw(""),
            field("name", &form.name, Field::Name),
            field("label", &form.label, Field::Label),
            field("priority", &form.priority, Field::Priority),
            Line::styled("A lower priority is preferred first.", self.theme.muted()),
            Line::raw(""),
        ];
        lines.extend(sharing_lines(account).into_iter().map(Line::raw));
        let padded = Rect::new(
            area.x + 2,
            area.y,
            area.width.saturating_sub(3),
            area.height,
        );
        frame.render_widget(Paragraph::new(lines), padded);
    }

    /// Legacy Removal confirmation renderer kept intact for M.
    pub(super) fn render_removal(
        &self,
        frame: &mut Frame<'_>,
        area: Rect,
        account: &AccountConfig,
        form: &RemoveForm,
    ) {
        let size = form
            .size
            .map_or_else(|| "measuring...".to_owned(), size_text);
        let mut lines = vec![
            Line::styled(
                format!("Remove account: {} ({})", account.id, account.provider),
                self.theme.heading(),
            ),
            Line::raw(""),
            Line::raw(format!("profile  {}", (self.profile)(account))),
            Line::raw(format!("size     {size}")),
            Line::raw(""),
        ];
        if let Some(typed) = &form.typed {
            lines.extend([
                Line::styled(
                    "Deleting the folder cannot be undone. It holds this account's login",
                    self.theme.danger(),
                ),
                Line::styled(
                    "and whatever else was saved only there. Links in it are removed,",
                    self.theme.danger(),
                ),
                Line::styled("not what they point to.", self.theme.danger()),
                Line::raw(""),
                Line::raw(format!("Type {} to delete it:", account.id)),
                Line::raw(format!("[{typed}_]")).style(self.theme.selected()),
            ]);
        } else {
            lines.extend(Choice::ALL.iter().enumerate().map(|(index, choice)| {
                let selected = index == form.choice;
                let marker = if selected { "> " } else { "  " };
                let line = Line::raw(format!("{marker}{}", choice.label()));
                if selected {
                    line.style(self.theme.selected())
                } else {
                    line
                }
            }));
        }
        let padded = Rect::new(
            area.x + 2,
            area.y,
            area.width.saturating_sub(3),
            area.height,
        );
        frame.render_widget(Paragraph::new(lines).wrap(Wrap { trim: false }), padded);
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

    /// Handles keys while `self.detail` is `Some(id)`.
    pub(in crate::tui::accounts) fn handle_open_detail_key(
        &mut self,
        code: KeyCode,
        data: AccountsData<'_>,
    ) -> AccountsEffect {
        let Some(id) = self.detail.clone() else {
            return AccountsEffect::None;
        };
        let Some(account) = data.accounts.iter().find(|account| account.id == id) else {
            if matches!(code, KeyCode::Esc | KeyCode::Enter) {
                self.detail = None;
                self.detail_subview = None;
                self.detail_cursor = 0;
                self.notice = Some(format!("Account '{id}' is no longer available."));
            } else if code == KeyCode::Char('?') {
                self.help = true;
                self.help_scroll = 0;
            }
            return AccountsEffect::None;
        };

        if let Some(subview) = self.detail_subview {
            return self.handle_subview_key(code, subview, account, data.status(account));
        }

        let status = data.status(account);
        let rows = detail_rows(account, status);
        let max_idx = rows.len().saturating_sub(1);
        self.detail_cursor = self.detail_cursor.min(max_idx);

        match code {
            KeyCode::Down | KeyCode::Tab | KeyCode::Char('j') => {
                self.detail_cursor = (self.detail_cursor + 1).min(max_idx);
            }
            KeyCode::Up | KeyCode::BackTab | KeyCode::Char('k') => {
                self.detail_cursor = self.detail_cursor.saturating_sub(1);
            }
            KeyCode::Home => self.detail_cursor = 0,
            KeyCode::End => self.detail_cursor = max_idx,
            KeyCode::Char('?') => {
                self.help = true;
                self.help_scroll = 0;
            }
            KeyCode::Esc => {
                self.notice = None;
                self.detail = None;
                self.detail_cursor = 0;
                self.detail_subview = None;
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
                self.detail_subview = Some(DetailSubview::Stats);
                self.subview_scroll = 0;
                return AccountsEffect::LoadTelemetry(account.id.clone());
            }
            KeyCode::Enter => {
                return self.activate_detail_row(rows[self.detail_cursor], account);
            }
            _ => {}
        }
        AccountsEffect::None
    }

    fn activate_detail_row(&mut self, row: DetailRow, account: &AccountConfig) -> AccountsEffect {
        match row {
            DetailRow::Quota => {
                self.detail_subview = Some(DetailSubview::Quota);
                self.subview_scroll = 0;
            }
            DetailRow::Models => {
                self.detail_subview = Some(DetailSubview::Models);
                self.subview_scroll = 0;
                self.show_models = true;
            }
            DetailRow::Sessions => return AccountsEffect::OpenSessions(account.id.clone()),
            DetailRow::Profile => {
                self.detail_subview = Some(DetailSubview::Profile);
                self.subview_scroll = 0;
                return AccountsEffect::MeasureProfile(account.id.clone());
            }
            DetailRow::Stats => {
                self.detail_subview = Some(DetailSubview::Stats);
                self.subview_scroll = 0;
                return AccountsEffect::LoadTelemetry(account.id.clone());
            }
            DetailRow::Run => {
                return if account.enabled {
                    AccountsEffect::Run(account.id.clone())
                } else {
                    self.notice = Some("Enable the account before running on it.".to_owned());
                    AccountsEffect::None
                };
            }
            DetailRow::ContinueLast => {
                return if account.enabled {
                    AccountsEffect::ResumeLast(account.id.clone())
                } else {
                    self.notice =
                        Some("Enable the account before continuing a session.".to_owned());
                    AccountsEffect::None
                };
            }
            DetailRow::Options => return AccountsEffect::Options(account.id.clone()),
            DetailRow::Login => return AccountsEffect::Login(account.id.clone()),
            DetailRow::Edit => self.start_edit(account),
            DetailRow::ToggleEnabled => return Self::toggle(account),
            DetailRow::Remove => {
                self.notice = None;
                self.removal = Some(RemoveForm::new(account.id.clone()));
                return AccountsEffect::MeasureProfile(account.id.clone());
            }
        }
        AccountsEffect::None
    }

    fn handle_subview_key(
        &mut self,
        code: KeyCode,
        subview: DetailSubview,
        account: &AccountConfig,
        status: Option<&AccountStatus>,
    ) -> AccountsEffect {
        match code {
            KeyCode::Esc => {
                self.detail_subview = None;
                self.subview_scroll = 0;
            }
            KeyCode::Char('?') => {
                self.help = true;
                self.help_scroll = 0;
            }
            KeyCode::Down | KeyCode::Char('j') => {
                self.subview_scroll = self
                    .subview_scroll
                    .saturating_add(1)
                    .min(self.last_subview_max_scroll.get());
            }
            KeyCode::Up | KeyCode::Char('k') => {
                self.subview_scroll = self.subview_scroll.saturating_sub(1);
            }
            KeyCode::PageDown => {
                self.subview_scroll = self
                    .subview_scroll
                    .saturating_add(SUBVIEW_PAGE_STEP)
                    .min(self.last_subview_max_scroll.get());
            }
            KeyCode::PageUp => {
                self.subview_scroll = self.subview_scroll.saturating_sub(SUBVIEW_PAGE_STEP);
            }
            KeyCode::Home => self.subview_scroll = 0,
            KeyCode::Char('r') if subview == DetailSubview::Quota => return AccountsEffect::Probe,
            KeyCode::Char('g') if subview == DetailSubview::Models => {
                self.scope_index = self.scope_index.wrapping_add(1);
                self.subview_scroll = 0;
            }
            KeyCode::Char('e') if subview == DetailSubview::Profile => self.start_edit(account),
            KeyCode::Char('T') if subview == DetailSubview::Stats => {
                return AccountsEffect::OpenTelemetry(account.id.clone());
            }
            KeyCode::Enter => match subview {
                DetailSubview::Quota => return AccountsEffect::Probe,
                DetailSubview::Models => {
                    let scopes = status.map(model_scopes).unwrap_or_default();
                    if scopes.len() > 1 {
                        self.scope_index = self.scope_index.wrapping_add(1);
                        self.subview_scroll = 0;
                    } else {
                        self.detail_subview = None;
                        self.subview_scroll = 0;
                    }
                }
                DetailSubview::Profile => self.start_edit(account),
                DetailSubview::Stats => return AccountsEffect::OpenTelemetry(account.id.clone()),
            },
            _ => {}
        }
        AccountsEffect::None
    }

    pub(in crate::tui::accounts) const fn detail_subview_title(&self) -> Option<&'static str> {
        match self.detail_subview {
            Some(subview) => Some(subview.title()),
            None => None,
        }
    }
}
