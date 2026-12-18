//! One account: how it is set up, what it shares, its quota and what can be done.

use super::QUOTA_PAGE_SIZE;
use super::edit::{EditForm, Field};
use super::remove::{Choice, FolderSize, RemoveForm};
use super::view::AccountsFrame;
use crate::tui::accounts::AccountsEffect;
use crate::tui::accounts::AccountsState;
use crate::tui::quota::{model_scopes, quota_view_lines, span, state_style};
use crate::tui::telemetry::side_panel_lines;
use crate::tui::view::{plain_account_error, stepped, truncate_middle_path, wrapped_line_count};
use crossterm::event::KeyCode;
use ratatui::Frame;
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::style::Modifier;
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Borders, Paragraph, Wrap};
use toly_core::{AccountConfig, ProbeFailureKind, ProviderKind};

/// Inner tabs of the account detail screen.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(in crate::tui) enum DetailTab {
    #[default]
    Quota,
    Sessions,
    Profile,
    Stats,
}

impl DetailTab {
    pub(super) const ALL: [Self; 4] = [Self::Quota, Self::Sessions, Self::Profile, Self::Stats];

    pub(super) fn step(self, forward: bool) -> Self {
        let at = Self::ALL.iter().position(|&t| t == self).unwrap_or(0);
        Self::ALL[stepped(at, Self::ALL.len(), forward)]
    }
}

/// Columns of an edit field line that its value cannot use.
const FIELD_MARGIN: usize = 16;
/// Bytes of one size unit in the next one.
const BYTES_PER_STEP: u64 = 1024;
/// Most active cooldowns listed.
const MAX_COOLDOWNS: usize = 2;
/// Most recent logged sessions listed in the Sessions tab.
const MAX_RECENT_SESSIONS: usize = 10;
/// Minimum width to split the quota area side-by-side with the optional telemetry panel.
const TELEMETRY_SPLIT_MIN_WIDTH: u16 = 56;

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

impl AccountsFrame<'_> {
    /// Card header: account id, provider, colored ● state, priority, and label.
    fn card_header(&self, account: &AccountConfig) -> Line<'static> {
        let state = self.data.state_of(account);
        let badge = state.label();
        let mut spans = vec![
            Span::styled(
                account.id.to_string(),
                self.theme.heading().add_modifier(Modifier::BOLD),
            ),
            Span::styled(format!("   {}   ", account.provider), self.theme.muted()),
            Span::styled(format!("● {badge}"), state_style(state, self.theme)),
            Span::styled(
                format!("   priority {}", account.priority),
                self.theme.muted(),
            ),
        ];
        if !account.label.as_str().is_empty() && account.label.as_str() != account.id.as_str() {
            spans.push(Span::styled(
                format!("   \"{}\"", account.label),
                self.theme.muted(),
            ));
        }
        Line::from(spans)
    }

    fn inner_tabs_line(&self, account: &AccountConfig) -> Line<'static> {
        let active_sessions = self.data.status(account).map_or(0, |s| s.sessions.count());
        let mut spans = Vec::new();
        for (idx, tab) in DetailTab::ALL.into_iter().enumerate() {
            if idx > 0 {
                spans.push(Span::raw("   "));
            }
            let text = match tab {
                DetailTab::Quota => "Quota".to_owned(),
                DetailTab::Sessions => format!("Sessions ({active_sessions})"),
                DetailTab::Profile => "Profile".to_owned(),
                DetailTab::Stats => "Stats".to_owned(),
            };
            if tab == self.state.detail_tab {
                spans.push(Span::styled(
                    format!("[{text}]"),
                    self.theme.selected().add_modifier(Modifier::BOLD),
                ));
            } else {
                spans.push(Span::styled(text, self.theme.muted()));
            }
        }
        Line::from(spans)
    }

    fn render_sessions_tab(&self, frame: &mut Frame<'_>, area: Rect, account: &AccountConfig) {
        let active = self.data.status(account).map_or(0, |s| s.sessions.count());
        let mut lines = vec![Line::styled(
            format!("Active tracked sessions: {active}"),
            self.theme.heading(),
        )];
        if let Some(summary) = self.telemetry.and_then(|map| map.get(&account.id))
            && !summary.recent_sessions.is_empty()
        {
            let total = summary.recent_sessions.len();
            let heading = if total > MAX_RECENT_SESSIONS {
                format!("Recent logged sessions ({MAX_RECENT_SESSIONS} of {total}):")
            } else {
                format!("Recent logged sessions ({total}):")
            };
            lines.push(Line::raw(""));
            lines.push(Line::styled(heading, self.theme.heading()));
            for session in summary.recent_sessions.iter().take(MAX_RECENT_SESSIONS) {
                let model = session.model.as_deref().unwrap_or("-");
                let hit = session
                    .usage
                    .cache_hit_percent()
                    .map_or_else(|| "-".to_owned(), |p| format!("{p:.0}%"));
                lines.push(Line::raw(format!(
                    "  {}  {model}  {} turns  hit {hit}",
                    session.session_id, session.turns
                )));
            }
        } else {
            lines.push(Line::raw(""));
            lines.push(Line::styled(
                "No recent session logs loaded yet. Open 3 Sessions to browse or resume.",
                self.theme.muted(),
            ));
        }
        frame.render_widget(Paragraph::new(lines).wrap(Wrap { trim: false }), area);
    }

    fn render_profile_tab(&self, frame: &mut Frame<'_>, area: Rect, account: &AccountConfig) {
        let profile = truncate_middle_path(
            &(self.profile)(account),
            usize::from(area.width).saturating_sub(10),
        );
        let mut lines = vec![
            Line::raw(format!("profile  {profile}")),
            Line::raw(format!("provider {}", account.provider)),
            Line::raw(format!("priority {}", account.priority)),
            Line::raw(format!("label    \"{}\"", account.label)),
        ];
        if let Some(bin) = &account.binary_override {
            lines.push(Line::raw(format!("binary   {bin}")));
        }
        lines.push(Line::raw(""));
        lines.extend(sharing_lines(account).into_iter().map(Line::raw));
        frame.render_widget(Paragraph::new(lines).wrap(Wrap { trim: false }), area);
    }

    /// Active cooldowns and the last failure.
    fn trouble_lines(&self, account: &AccountConfig) -> Vec<Line<'static>> {
        let status = self.data.status(account);
        let now = self.data.now;
        let cooldowns: Vec<_> = status
            .into_iter()
            .flat_map(|s| &s.cooldowns)
            .filter(|cooldown| cooldown.is_active(now))
            .collect();
        let mut lines: Vec<_> = cooldowns
            .iter()
            .take(MAX_COOLDOWNS)
            .map(|cooldown| {
                let left = cooldown.remaining(now).map_or_else(String::new, span);
                Line::styled(
                    format!(
                        "cooldown {} for {left}: {}",
                        cooldown.bucket, cooldown.reason
                    ),
                    self.theme.warn(),
                )
            })
            .collect();
        if cooldowns.len() > MAX_COOLDOWNS {
            lines.push(Line::styled(
                format!("and {} more cooldowns", cooldowns.len() - MAX_COOLDOWNS),
                self.theme.warn(),
            ));
        }
        if let Some(failure) = status.and_then(|s| s.last_probe_error.as_ref()) {
            let (summary, fix) = plain_account_error(
                &failure.message,
                Some(account.id.as_str()),
                failure.kind == ProbeFailureKind::Authentication,
            );
            let line = match fix {
                Some(hint) => format!("! {summary} ({hint})"),
                None => format!("! {summary}"),
            };
            let style = if failure.kind == ProbeFailureKind::Authentication {
                self.theme.warn()
            } else {
                self.theme.danger()
            };
            lines.push(Line::styled(line, style));
        }
        lines
    }

    /// One page of the quota windows or of the model catalog, under its title.
    fn render_quota(
        &self,
        frame: &mut Frame<'_>,
        title: Rect,
        quota: Rect,
        account: &AccountConfig,
    ) {
        let status = self.data.status(account);
        let now = self.data.now;
        let entries = quota_view_lines(
            Some(account.provider),
            status,
            now,
            self.state.show_models,
            self.state.scope_index,
            self.theme,
        );
        let page = QUOTA_PAGE_SIZE.min(usize::from(quota.height)).max(1);
        let last_page = entries.len().saturating_sub(1) / page;
        self.state.last_quota_page.set(last_page);
        let offset = self.state.quota_page.min(last_page) * page;
        let end = (offset + page).min(entries.len());
        let name = if self.state.show_models {
            status
                .and_then(|s| {
                    let scopes = model_scopes(s);
                    scopes
                        .get(self.state.scope_index % scopes.len().max(1))
                        .cloned()
                })
                .map_or_else(|| "MODELS".to_owned(), |scope| format!("MODELS: {scope}"))
        } else {
            "QUOTA".to_owned()
        };
        let checked = status.and_then(|s| s.last_probed_at).map_or_else(
            || "never checked".to_owned(),
            |at| format!("checked {} ago", span(now.signed_duration_since(at))),
        );
        frame.render_widget(
            Paragraph::new(Line::styled(
                format!(
                    "{name}  {}-{end} of {}, {checked}",
                    offset + 1,
                    entries.len()
                ),
                self.theme.accent(),
            )),
            title,
        );
        let shown: Vec<_> = entries.into_iter().skip(offset).take(page).collect();
        frame.render_widget(Paragraph::new(shown), quota);
    }

    /// The open edit, in place of the detail.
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
            // The end of a long value, where the typing happens, stays in view.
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

    /// The removal question, in place of the detail.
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

    pub(super) fn render_detail(&self, frame: &mut Frame<'_>, area: Rect, account: &AccountConfig) {
        let tail = self.trouble_lines(account);
        let rows = |count: usize| u16::try_from(count).unwrap_or_default();
        let padded = Rect::new(
            area.x + 2,
            area.y,
            area.width.saturating_sub(3),
            area.height,
        );
        let tail_rows = if tail.is_empty() {
            0
        } else {
            rows(wrapped_line_count(&tail, padded.width))
        };
        let [card_area, tail_area, tabs_area, rule_area, tab_body] = Layout::vertical([
            Constraint::Length(1),
            Constraint::Length(tail_rows),
            Constraint::Length(1),
            Constraint::Length(1),
            Constraint::Min(0),
        ])
        .areas(padded);
        frame.render_widget(Paragraph::new(self.card_header(account)), card_area);
        if tail_rows > 0 {
            frame.render_widget(Paragraph::new(tail).wrap(Wrap { trim: false }), tail_area);
        }
        frame.render_widget(Paragraph::new(self.inner_tabs_line(account)), tabs_area);
        frame.render_widget(
            Block::default()
                .borders(Borders::TOP)
                .border_style(self.theme.line()),
            rule_area,
        );
        match self.state.detail_tab {
            DetailTab::Quota => {
                let [quota_title, quota] =
                    Layout::vertical([Constraint::Length(1), Constraint::Min(0)]).areas(tab_body);
                if self.state.show_telemetry && quota.width >= TELEMETRY_SPLIT_MIN_WIDTH {
                    let [left_title, right_title] = Layout::horizontal([
                        Constraint::Percentage(55),
                        Constraint::Percentage(45),
                    ])
                    .areas(quota_title);
                    let [left_quota, right_telemetry] = Layout::horizontal([
                        Constraint::Percentage(55),
                        Constraint::Percentage(45),
                    ])
                    .areas(quota);
                    self.render_quota(frame, left_title, left_quota, account);
                    self.render_telemetry_panel(frame, right_title, right_telemetry, account);
                } else {
                    self.render_quota(frame, quota_title, quota, account);
                }
            }
            DetailTab::Sessions => self.render_sessions_tab(frame, tab_body, account),
            DetailTab::Profile => self.render_profile_tab(frame, tab_body, account),
            DetailTab::Stats => {
                let [title, body] =
                    Layout::vertical([Constraint::Length(1), Constraint::Min(0)]).areas(tab_body);
                self.render_telemetry_panel(frame, title, body, account);
            }
        }
    }

    fn render_telemetry_panel(
        &self,
        frame: &mut Frame<'_>,
        title: Rect,
        body: Rect,
        account: &AccountConfig,
    ) {
        let summary = self.telemetry.and_then(|map| map.get(&account.id));
        frame.render_widget(
            Paragraph::new(Line::styled("TELEMETRY", self.theme.accent())),
            title,
        );
        let lines = side_panel_lines(summary, self.theme);
        frame.render_widget(Paragraph::new(lines).wrap(Wrap { trim: false }), body);
    }
}

impl AccountsState {
    pub(in crate::tui::accounts) fn toggle(account: &AccountConfig) -> AccountsEffect {
        AccountsEffect::SetEnabled(account.id.clone(), !account.enabled)
    }

    /// The keys that only page and switch what the detail lists.
    pub(in crate::tui::accounts) fn handle_detail_key(&mut self, code: KeyCode) {
        match code {
            KeyCode::PageDown => {
                self.quota_page = (self.quota_page + 1).min(self.last_quota_page.get());
            }
            KeyCode::PageUp => self.quota_page = self.quota_page.saturating_sub(1),
            KeyCode::Char('m') => {
                self.show_models = !self.show_models;
                self.quota_page = 0;
            }
            KeyCode::Char('g') => {
                self.scope_index = self.scope_index.wrapping_add(1);
                self.quota_page = 0;
            }
            _ => {}
        }
    }
}
