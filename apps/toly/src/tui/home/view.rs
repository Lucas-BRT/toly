//! Drawing Launch, Menu, and Help inside the shared terminal shell (`80x24` and `128x38`).

use super::HomeState;
use super::herd::LaunchSprite;
use super::model::{Action, Entry, HomeModel, LaunchDecision, provider_display_name};
use crate::tui::theme::{Theme, ThemeRole};
use crate::tui::view::{
    BodyTracks, FooterBehavior, ResponsiveShellSpec, ShellHints, ShellSpec, ShellSplit,
    ShellStatus, SpanningBands, TrackOrder, action_line, action_prefix, display_width,
    draws_armadillos, fit_cells, fit_path_cells, group_gap, render_responsive_shell, render_shell,
    truncate_project_line, wrap_cells,
};
use chrono::Local;
use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::style::Modifier;
use ratatui::text::{Line, Span};
use ratatui::widgets::Paragraph;
use std::time::Duration;
use toly_mascot::{ColorMode, MAIN_COLUMNS, Mascot, SPRITE_ROWS};

/// Blank columns separating Launch text from the right-side mascot.
const MASCOT_GUTTER: usize = 2;
/// Minimum headline width reserved beside the compact H-art pose.
const MIN_HERO_TEXT_WIDTH: usize = 24;
/// Minimum rows needed before drawing top/bottom scroll indicators.
const MIN_INDICATOR_ROWS: usize = 3;
/// Width of the label column in Menu search results.
const MENU_LABEL_WIDTH: usize = 28;
/// Width of the key column in the Help view.
const HELP_KEY_WIDTH: usize = 16;

/// Everything one frame of Launch / Menu / Help is drawn from.
pub(in crate::tui) struct HomeFrame<'a> {
    pub(in crate::tui) state: &'a HomeState,
    pub(in crate::tui) model: &'a HomeModel,
    pub(in crate::tui) theme: &'a Theme,
    pub(in crate::tui) mascot: Mascot,
    /// Where routing is being asked from.
    pub(in crate::tui) project: &'a str,
    /// Progress or result of a background probe or operation.
    pub(in crate::tui) status: Option<&'a str>,
    /// Time since the interface opened, which arrival/idle motion follows.
    pub(in crate::tui) elapsed: Duration,
}

impl HomeFrame<'_> {
    fn effective_mascot(&self) -> Mascot {
        let mut mascot = self.mascot;
        if self.theme.color_mode() == ColorMode::Monochrome {
            mascot.color = ColorMode::Monochrome;
        }
        mascot
    }

    fn sprite(&self) -> Option<LaunchSprite> {
        let state = self.model.mascot?;
        Some(LaunchSprite {
            state,
            mascot: self.effective_mascot(),
            now: self.elapsed,
        })
    }

    /// How long until Launch's single mascot changes by itself; `None` while still,
    /// text-only, on reduced/off motion, or while Menu/Help is open.
    pub(in crate::tui) fn next_change(&self) -> Option<Duration> {
        if self.state.typing || self.state.help {
            return None;
        }
        self.sprite()?.next_change()
    }

    /// Renders Launch, Menu (`/`), or Help (`?`) via the shared `tui::view` shell.
    pub(in crate::tui) fn render(&self, frame: &mut Frame<'_>, area: Rect) {
        if self.state.help {
            self.render_help(frame, area);
        } else if self.state.typing {
            self.render_menu(frame, area);
        } else {
            self.render_launch(frame, area);
        }
    }

    fn render_launch(&self, frame: &mut Frame<'_>, area: Rect) {
        let folder = folder_name(self.project);
        let context_budget = usize::from(area.width).min(120).saturating_sub(4);
        let context = fit_context(self.project, context_budget);
        let secondary = self.launch_secondary_hints();

        let status_text;
        let status = if let Some(notice) = self.state.notice.as_deref().or(self.status) {
            Some(ShellStatus {
                text: notice,
                role: ThemeRole::Attention,
            })
        } else if let Some(issue) = &self.model.issue {
            status_text = issue.text.clone();
            Some(ShellStatus {
                text: &status_text,
                role: issue.role,
            })
        } else {
            None
        };

        let responsive = ResponsiveShellSpec {
            title: "Toly / Launch",
            title_right: None,
            context: &context,
            selected_action: self.state.selected_verb(self.model),
            hints: ShellHints {
                esc_label: None,
                menu: true,
                help: true,
                secondary: &secondary,
                override_mode: None,
            },
            status,
            tracks: BodyTracks::TwoTracks(TrackOrder::NarrowerFirst),
            bands: SpanningBands::default(),
            footer: FooterBehavior::Responsive {
                content_rows: self.content_rows(area),
            },
        };
        let Some(regions) = render_responsive_shell(frame, area, &responsive, self.theme) else {
            return;
        };
        self.state
            .account_panel_available
            .set(regions.preview.is_some());
        if let Some(accounts) = regions.preview {
            self.render_launch_primary(frame, regions.primary, &folder, true);
            self.render_account_panel(frame, accounts);
        } else {
            self.render_launch_primary(frame, regions.primary, &folder, false);
        }
    }

    fn render_launch_primary(
        &self,
        frame: &mut Frame<'_>,
        primary: Rect,
        folder: &str,
        show_quota_table: bool,
    ) {
        let decision_rows = self.render_launch_decision(frame, primary, folder, show_quota_table);
        let gap_after_decision = u16::from(primary.height > decision_rows);
        let actions_y = primary.y + decision_rows + gap_after_decision;
        let quota_lines = if show_quota_table {
            self.recommended_quota_lines()
        } else {
            Vec::new()
        };
        let quota_h = u16::try_from(quota_lines.len())
            .unwrap_or(u16::MAX)
            .saturating_add(1);
        let actions_h = u16::try_from(self.action_line_count())
            .unwrap_or(u16::MAX)
            .min(primary.bottom().saturating_sub(actions_y));
        if actions_h > 0 {
            self.render_launch_actions(
                frame,
                Rect::new(primary.x, actions_y, primary.width, actions_h),
                folder,
            );
        }
        if quota_h > 1 && actions_y + actions_h < primary.bottom() {
            let heading = Line::styled(
                "Recommended account quota",
                self.theme
                    .role(ThemeRole::Heading)
                    .add_modifier(Modifier::BOLD),
            );
            let mut lines = vec![heading];
            lines.extend(quota_lines);
            frame.render_widget(
                Paragraph::new(lines),
                Rect::new(primary.x, actions_y + actions_h, primary.width, quota_h),
            );
        }
    }

    fn action_line_count(&self) -> usize {
        let mut count = self.model.launch_rows.len();
        let mut previous = None;
        for entry in &self.model.launch_rows {
            if previous.is_some_and(|section| section != entry.section) {
                count += 1;
            }
            previous = Some(entry.section);
        }
        count
    }

    fn content_rows(&self, area: Rect) -> u16 {
        let inner_width = area.width.saturating_sub(4);
        let track_width = inner_width.saturating_sub(4);
        let narrow_width = usize::from(track_width * 40 / 100);
        let wide_width = usize::from(
            track_width.saturating_sub(u16::try_from(narrow_width).unwrap_or(u16::MAX)),
        );
        let panel_rows = self.account_panel_rows(wide_width);
        let primary_rows = self.primary_rows(narrow_width);
        u16::try_from(panel_rows.max(primary_rows))
            .unwrap_or(u16::MAX)
            .min(area.height.saturating_sub(4))
    }

    fn account_panel_rows(&self, width: usize) -> usize {
        let mut count = 1;
        for row in &self.model.account_panel {
            let stale = row
                .status
                .as_ref()
                .is_some_and(|status| status.last_probe_error.is_some());
            let checked = if stale {
                format!("{} (stale)", row.checked)
            } else {
                row.checked.clone()
            };
            let headline = format!(
                "  {}  {}  {}  {checked}",
                row.id,
                provider_display_name(row.provider),
                crate::tui::quota::health_label(row.health),
            );
            count += wrap_cells(&headline, width).len();
            if let Some(status) = &row.status {
                if status.windows.is_empty() {
                    count += 1;
                } else {
                    for window in &status.windows {
                        let label = crate::tui::quota::window_label(Some(row.provider), window);
                        count +=
                            wrap_cells(&format!("    {label}  Quota  Reset  {checked}"), width)
                                .len();
                    }
                }
            } else {
                count += 1;
            }
            if let Some(reason) = &row.repair {
                count += wrap_cells(&format!("    {reason}"), width).len();
            }
        }
        count
    }

    fn primary_rows(&self, width: usize) -> usize {
        let (headline, reason, quota) = match &self.model.decision {
            LaunchDecision::Primary(primary) => (
                primary.headline.as_str(),
                primary.reason_sentence("folder"),
                Some(primary.quota_text.as_str()),
            ),
            LaunchDecision::Repair(repair) => (
                repair.headline.as_str(),
                repair.reason.clone(),
                repair.quota_text.as_deref(),
            ),
        };
        let hero_width = width.saturating_sub(usize::from(MAIN_COLUMNS) + MASCOT_GUTTER);
        let mascot_rows = usize::from(SPRITE_ROWS);
        let decision_width =
            if hero_width >= MIN_HERO_TEXT_WIDTH && display_width(headline) <= hero_width {
                hero_width
            } else {
                width
            };
        let mut decision = wrap_cells(headline, decision_width).len()
            + wrap_cells(&reason, decision_width).len()
            + 1
            + quota.map_or(0, |line| wrap_cells(line, decision_width).len());
        if decision_width == hero_width {
            decision = decision.max(mascot_rows);
        }
        decision + 1 + self.action_line_count() + self.recommended_quota_lines().len() + 1
    }

    fn recommended_quota_lines(&self) -> Vec<Line<'static>> {
        let Some(id) = self.model.displayed_account() else {
            return Vec::new();
        };
        let Some(status) = self
            .model
            .account_panel
            .iter()
            .find(|row| &row.id == id)
            .and_then(|row| row.status.as_ref())
        else {
            return vec![Line::from("Quota unknown · Reset unknown")];
        };
        if status.windows.is_empty() {
            return vec![Line::from("Quota unavailable · Reset unknown")];
        }
        status
            .windows
            .iter()
            .map(|window| {
                let quota = window
                    .remaining
                    .filter(|_| !window.has_reset_at(self.model.now))
                    .map_or_else(
                        || "unknown".to_owned(),
                        |percent| {
                            let value = percent.value();
                            let filled = usize::from(value) * 5 / 100;
                            format!(
                                "[{}{}] {value}% left",
                                "#".repeat(filled),
                                ".".repeat(5 - filled)
                            )
                        },
                    );
                let reset = window.resets_at.map_or_else(
                    || "Reset unknown".to_owned(),
                    |at| format!("Resets {}", at.with_timezone(&Local).format("%a %H:%M")),
                );
                Line::from(format!(
                    "{}  {quota}  {reset}",
                    crate::tui::quota::window_label(None, window)
                ))
            })
            .collect()
    }

    fn render_account_panel(&self, frame: &mut Frame<'_>, area: Rect) {
        if area.height == 0 || area.width == 0 {
            return;
        }
        let mut lines = vec![Line::from(vec![
            Span::styled(
                format!("Accounts ({})", self.model.account_panel.len()),
                self.theme
                    .role(ThemeRole::Heading)
                    .add_modifier(Modifier::BOLD),
            ),
            Span::raw(if self.state.account_list_focused {
                "  Up/Down choose · Tab decision"
            } else {
                "  Tab choose account"
            }),
        ])];
        let mut selected_row = 0;
        for row in &self.model.account_panel {
            if lines.len() >= usize::from(area.height) {
                break;
            }
            let selected = self.state.account_list_focused
                && self.state.focused_account.as_ref() == Some(&row.id);
            if selected {
                selected_row = lines.len();
            }
            lines.extend(self.account_row_lines(row, selected, usize::from(area.width)));
        }
        let shown = windowed_lines(lines, selected_row, usize::from(area.height), self.theme);
        frame.render_widget(Paragraph::new(shown), area);
    }

    fn account_row_lines(
        &self,
        row: &super::model::AccountPanelRow,
        selected: bool,
        width: usize,
    ) -> Vec<Line<'static>> {
        let mut lines = Vec::new();
        let prefix = if selected { "> " } else { "  " };
        let stale = row
            .status
            .as_ref()
            .is_some_and(|status| status.last_probe_error.is_some());
        let health = crate::tui::quota::health_label(row.health);
        let checked = if stale {
            format!("{} (stale)", row.checked)
        } else {
            row.checked.clone()
        };
        let headline = format!(
            "{prefix}{}  {}  {health}  {checked}",
            row.id,
            provider_display_name(row.provider),
        );
        let headline_role = if selected {
            ThemeRole::Action
        } else {
            ThemeRole::Ink
        };
        lines.extend(
            wrap_cells(&headline, width)
                .into_iter()
                .map(|part| Line::styled(part, self.theme.role(headline_role))),
        );
        if let Some(status) = &row.status {
            for window in &status.windows {
                lines.extend(self.window_lines(row, window, &checked, width));
            }
        }
        if row
            .status
            .as_ref()
            .is_none_or(|status| status.windows.is_empty())
        {
            lines.push(Line::styled(
                "    Quota unavailable · Reset unknown",
                self.theme.role(ThemeRole::Supporting),
            ));
        }
        if let Some(reason) = &row.repair {
            lines.extend(
                wrap_cells(&format!("    {reason}"), width)
                    .into_iter()
                    .map(|part| Line::styled(part, self.theme.role(ThemeRole::Attention))),
            );
        }
        lines
    }

    fn window_lines(
        &self,
        row: &super::model::AccountPanelRow,
        window: &toly_core::QuotaWindow,
        checked: &str,
        width: usize,
    ) -> Vec<Line<'static>> {
        let remaining = window
            .remaining
            .filter(|_| !window.has_reset_at(self.model.now));
        let quota = remaining.map_or_else(
            || "Quota unknown".to_owned(),
            |percent| {
                let value = percent.value();
                let filled = usize::from(value) * 5 / 100;
                format!(
                    "[{}{}] {value}% left",
                    "#".repeat(filled),
                    ".".repeat(5 - filled)
                )
            },
        );
        let reset = if window.has_reset_at(self.model.now) {
            "reset expected · unverified".to_owned()
        } else {
            window.resets_at.map_or_else(
                || "Reset unknown".to_owned(),
                |at| format!("Resets {}", at.with_timezone(&Local).format("%a %H:%M")),
            )
        };
        let label = crate::tui::quota::window_label(Some(row.provider), window);
        wrap_cells(&format!("    {label}  {quota}  {reset}  {checked}"), width)
            .into_iter()
            .map(|part| Line::styled(part, self.theme.role(ThemeRole::Supporting)))
            .collect()
    }

    fn launch_secondary_hints(&self) -> Vec<(&'static str, &'static str)> {
        let mut secondary = Vec::with_capacity(4);
        if !self.model.has_accounts() {
            secondary.push(("a", "Add"));
            secondary.push(("i", "Import"));
        } else if self.model.displayed_account().is_some() {
            secondary.push(("o", "Options"));
            secondary.push(("c", "Continue"));
            if self.model.login_problem_account().is_some() {
                secondary.push(("l", "Log in"));
            }
            secondary.push(("r", "Probe"));
        } else {
            if self.model.login_problem_account().is_some() {
                secondary.push(("l", "Log in"));
            }
            secondary.push(("o", "Options"));
            secondary.push(("r", "Probe"));
        }
        secondary
    }

    fn render_launch_decision(
        &self,
        frame: &mut Frame<'_>,
        primary: Rect,
        folder: &str,
        allow_mascot: bool,
    ) -> u16 {
        let max_w = usize::from(primary.width);
        let (headline, reason, quota_line) = match &self.model.decision {
            LaunchDecision::Primary(p) => (
                p.headline.clone(),
                p.reason_sentence(folder),
                Some((p.quota_text.clone(), p.quota_role)),
            ),
            LaunchDecision::Repair(r) => (
                r.headline.clone(),
                r.reason.clone(),
                r.quota_text.as_ref().map(|t| (t.clone(), r.quota_role)),
            ),
        };

        let text_with_mascot = max_w.saturating_sub(usize::from(MAIN_COLUMNS) + MASCOT_GUTTER);
        let sprite = self.sprite();
        let show_mascot = allow_mascot
            && sprite.is_some()
            && draws_armadillos(self.effective_mascot())
            && primary.height >= SPRITE_ROWS
            && text_with_mascot >= MIN_HERO_TEXT_WIDTH
            && display_width(&headline) <= text_with_mascot;

        let decision_w = if show_mascot { text_with_mascot } else { max_w };
        if show_mascot && let Some(sprite) = sprite {
            let mascot_rect = Rect::new(
                primary.right().saturating_sub(MAIN_COLUMNS),
                primary.y,
                MAIN_COLUMNS,
                SPRITE_ROWS,
            );
            sprite.render(mascot_rect, frame.buffer_mut());
        }

        let mut decision_lines: Vec<Line<'static>> = Vec::new();
        for part in wrap_cells(&headline, decision_w) {
            decision_lines.push(Line::styled(
                part,
                self.theme.role(ThemeRole::Ink).add_modifier(Modifier::BOLD),
            ));
        }
        for part in wrap_cells(&reason, decision_w) {
            decision_lines.push(Line::styled(part, self.theme.role(ThemeRole::Ink)));
        }
        decision_lines.push(group_gap());
        if let Some((quota_text, quota_role)) = quota_line {
            for part in wrap_cells(&quota_text, decision_w) {
                decision_lines.push(Line::styled(part, self.theme.role(quota_role)));
            }
        }
        if show_mascot {
            while decision_lines.len() < usize::from(SPRITE_ROWS) {
                decision_lines.push(group_gap());
            }
        }

        let decision_rows = u16::try_from(decision_lines.len())
            .unwrap_or(u16::MAX)
            .min(primary.height);
        let decision_rect = Rect::new(
            primary.x,
            primary.y,
            u16::try_from(decision_w).unwrap_or(primary.width),
            decision_rows,
        );
        frame.render_widget(Paragraph::new(decision_lines), decision_rect);
        decision_rows
    }

    fn render_launch_actions(&self, frame: &mut Frame<'_>, actions_rect: Rect, folder: &str) {
        let max_w = usize::from(actions_rect.width);
        let mut action_lines: Vec<Line<'static>> = Vec::new();
        let mut selected_row = 0usize;
        let mut prev_section: Option<&'static str> = None;
        for (index, entry) in self.model.launch_rows.iter().enumerate() {
            if let Some(prev) = prev_section
                && prev != entry.section
            {
                action_lines.push(group_gap());
            }
            prev_section = Some(entry.section);
            let is_sel = index == self.state.selected;
            if is_sel {
                selected_row = action_lines.len();
            }
            let label = launch_row_label(entry, folder);
            action_lines.push(action_line(self.theme, is_sel, &label, max_w));
        }

        let shown = windowed_lines(
            action_lines,
            selected_row,
            usize::from(actions_rect.height),
            self.theme,
        );
        frame.render_widget(Paragraph::new(shown), actions_rect);
    }

    fn render_menu(&self, frame: &mut Frame<'_>, area: Rect) {
        let found = self.model.search(self.state.query.as_str());
        let enter_verb = found
            .get(self.state.selected)
            .map(|entry| entry.action.enter_label());
        let override_hints: &[(&str, &str)] = match enter_verb {
            Some(verb) => &[
                ("Type", "Find"),
                ("Up/Down", "Choose"),
                ("Enter", verb),
                ("Esc", "Back"),
            ],
            None => &[("Type", "Find"), ("Esc", "Back")],
        };

        let spec = ShellSpec {
            title: "Toly / Menu",
            title_right: None,
            context: "From Launch",
            selected_action: None,
            hints: ShellHints {
                esc_label: None,
                menu: false,
                help: false,
                secondary: &[],
                override_mode: Some(override_hints),
            },
            status: self.state.notice.as_deref().map(|text| ShellStatus {
                text,
                role: ThemeRole::Attention,
            }),
            split: ShellSplit::SingleColumn,
        };
        let Some(regions) = render_shell(frame, area, &spec, self.theme) else {
            return;
        };

        let body = regions.primary;
        if body.height == 0 {
            return;
        }
        let max_w = usize::from(body.width);
        let find_prefix = "Find  ";
        let field_w = max_w.saturating_sub(display_width(find_prefix));
        let visible_query = self.state.query.visible_window(field_w, true);
        let find_line = Line::from(vec![
            Span::styled(find_prefix, self.theme.role(ThemeRole::Heading)),
            Span::styled(
                visible_query,
                self.theme.role(ThemeRole::Ink).add_modifier(Modifier::BOLD),
            ),
        ]);
        frame.render_widget(
            Paragraph::new(find_line),
            Rect::new(body.x, body.y, body.width, 1),
        );

        if body.height <= 2 {
            return;
        }
        let list_rect = Rect::new(body.x, body.y + 2, body.width, body.height - 2);
        if found.is_empty() {
            let empty = fit_cells("No matches. Backspace to edit or Esc to return.", max_w);
            frame.render_widget(
                Paragraph::new(Line::styled(empty, self.theme.role(ThemeRole::Supporting))),
                list_rect,
            );
            return;
        }

        let show_sections = !self.state.query.as_str().starts_with('/');
        let mut lines: Vec<Line<'static>> = Vec::new();
        let mut selected_row = 0usize;
        let mut current_section: Option<&'static str> = None;
        for (index, entry) in found.iter().enumerate() {
            if show_sections && current_section != Some(entry.section) {
                if current_section.is_some() {
                    lines.push(group_gap());
                }
                current_section = Some(entry.section);
                lines.push(Line::styled(
                    format!("  {}", entry.section),
                    self.theme.role(ThemeRole::Supporting),
                ));
            }
            let selected = index == self.state.selected;
            if selected {
                selected_row = lines.len();
            }
            lines.push(menu_entry_line(entry, selected, max_w, self.theme));
        }

        let shown = windowed_lines(
            lines,
            selected_row,
            usize::from(list_rect.height),
            self.theme,
        );
        frame.render_widget(Paragraph::new(shown), list_rect);
    }

    fn render_help(&self, frame: &mut Frame<'_>, area: Rect) {
        let override_hints: &[(&str, &str)] =
            &[("Up/Down", "Scroll"), ("Esc", "Close"), ("?", "Close")];
        let spec = ShellSpec {
            title: "Toly / Launch / Help",
            title_right: None,
            context: "Keys and shortcuts",
            selected_action: None,
            hints: ShellHints {
                esc_label: None,
                menu: false,
                help: false,
                secondary: &[],
                override_mode: Some(override_hints),
            },
            status: None,
            split: ShellSplit::SingleColumn,
        };
        let Some(regions) = render_shell(frame, area, &spec, self.theme) else {
            return;
        };

        let body = regions.primary;
        let max_w = usize::from(body.width);
        let mut lines: Vec<Line<'static>> = Vec::new();
        lines.push(Line::styled(
            "Here",
            self.theme.role(ThemeRole::Ink).add_modifier(Modifier::BOLD),
        ));

        let primary_desc = self
            .state
            .selected_verb(self.model)
            .unwrap_or("activate the selected row");
        let continue_desc = self.model.displayed_account().map_or_else(
            || "continue last session (unavailable: no eligible route)".to_owned(),
            |id| format!("continue last session on {id}"),
        );
        let login_desc = self.model.login_problem_account().map_or_else(
            || "log in to problem account (unavailable: no login issue)".to_owned(),
            |id| format!("log in to {id}"),
        );

        let here_rows: [(&str, String); 8] = [
            ("Up/Down, Tab", "move between rows".to_owned()),
            ("Enter", format!("do selected action ({primary_desc})")),
            ("o", "open Run options for the displayed route".to_owned()),
            ("c", continue_desc),
            ("l", login_desc),
            ("a / i", "add account / import installed CLIs".to_owned()),
            ("r", "probe all accounts".to_owned()),
            ("Home / End", "jump to first / last row".to_owned()),
        ];
        push_help_group(&mut lines, &here_rows, max_w, self.theme);

        lines.push(group_gap());
        lines.push(Line::styled(
            "Everywhere",
            self.theme.role(ThemeRole::Ink).add_modifier(Modifier::BOLD),
        ));
        let everywhere_rows: [(&str, String); 4] = [
            (
                "/",
                "open Menu to search destinations, accounts and commands".to_owned(),
            ),
            (
                "1-6",
                "jump to Launch, Accounts, Sessions, Usage, Settings, Doctor".to_owned(),
            ),
            ("? / q / Esc", "close this help".to_owned()),
            ("Ctrl-C", "quit Toly".to_owned()),
        ];
        push_help_group(&mut lines, &everywhere_rows, max_w, self.theme);

        let view_h = usize::from(body.height);
        let max_offset = lines.len().saturating_sub(view_h);
        let offset = self.state.help_scroll.min(max_offset);
        let visible: Vec<Line<'static>> = lines.into_iter().skip(offset).take(view_h).collect();
        frame.render_widget(Paragraph::new(visible), body);
    }
}

fn push_help_group(
    lines: &mut Vec<Line<'static>>,
    rows: &[(&str, String)],
    max_w: usize,
    theme: &Theme,
) {
    let key_w = HELP_KEY_WIDTH.min(max_w / 3);
    let desc_w = max_w.saturating_sub(key_w + 3).max(8);
    let pad = " ".repeat(key_w + 3);
    for (key, desc) in rows {
        let wrapped = wrap_cells(desc, desc_w);
        for (idx, part) in wrapped.into_iter().enumerate() {
            if idx == 0 {
                lines.push(Line::from(vec![
                    Span::styled(
                        format!("  {:<key_w$} ", fit_cells(key, key_w)),
                        theme.role(ThemeRole::Heading),
                    ),
                    Span::styled(part, theme.role(ThemeRole::Ink)),
                ]));
            } else {
                lines.push(Line::from(vec![
                    Span::raw(pad.clone()),
                    Span::styled(part, theme.role(ThemeRole::Ink)),
                ]));
            }
        }
    }
}

fn menu_entry_line(entry: &Entry, selected: bool, max_w: usize, theme: &Theme) -> Line<'static> {
    let prefix = action_prefix(selected);
    let prefix_w = display_width(prefix);
    let label_w = MENU_LABEL_WIDTH.min(max_w.saturating_sub(prefix_w + 4));
    let label = fit_cells(&entry.label, label_w);
    let label_padded = format!("{label:<label_w$}");
    let used = prefix_w + display_width(&label_padded) + 2;
    let detail_budget = max_w.saturating_sub(used);
    let detail = if detail_budget > 0 && !entry.detail.is_empty() {
        format!("  {}", fit_cells(&entry.detail, detail_budget))
    } else {
        String::new()
    };
    if selected {
        let text = format!("{prefix}{label_padded}{detail}");
        let pad = max_w.saturating_sub(display_width(&text));
        Line::styled(
            format!("{text}{}", " ".repeat(pad)),
            theme.role(ThemeRole::Selection),
        )
    } else {
        Line::from(vec![
            Span::styled(
                format!("{prefix}{label_padded}"),
                theme.role(ThemeRole::Ink),
            ),
            Span::styled(detail, theme.role(ThemeRole::Supporting)),
        ])
    }
}

fn launch_row_label(entry: &Entry, folder: &str) -> String {
    match &entry.action {
        Action::ResumeLast(id) => format!("Continue last on {id} in {folder}"),
        Action::Sessions(None) => format!("Sessions in {folder}"),
        _ => entry.label.clone(),
    }
}

/// Extracts the leaf folder name from `Surroundings.project` for scoped Launch labels.
pub(in crate::tui::home) fn folder_name(project: &str) -> String {
    let path_part = project
        .find(" · ")
        .or_else(|| project.find(", "))
        .map_or(project, |idx| &project[..idx]);
    let trimmed = path_part.trim().trim_end_matches('/');
    let leaf = trimmed.rsplit('/').next().unwrap_or(trimmed);
    if leaf.is_empty() || leaf == "." || leaf == "~" {
        "this folder".to_owned()
    } else {
        leaf.to_owned()
    }
}

fn fit_context(project: &str, max_cells: usize) -> String {
    if display_width(project) <= max_cells {
        return project.to_owned();
    }
    if project.is_ascii() {
        return truncate_project_line(project, max_cells);
    }
    if let Some(split) = project.find(" · ").or_else(|| project.find(", ")) {
        let (path, rest) = project.split_at(split);
        let rest_w = display_width(rest);
        if rest_w + 2 <= max_cells {
            let path_budget = max_cells - rest_w;
            return format!("{}{rest}", fit_path_cells(path, path_budget));
        }
    }
    fit_path_cells(project, max_cells)
}

/// Slices `lines` to fit in `rows`, keeping `selected_row` visible and showing how many lines
/// lie above or below when clipped.
fn windowed_lines(
    lines: Vec<Line<'static>>,
    selected_row: usize,
    rows: usize,
    theme: &Theme,
) -> Vec<Line<'static>> {
    let total = lines.len();
    if rows == 0 || total <= rows {
        return lines;
    }
    if rows < MIN_INDICATOR_ROWS {
        let skipped = (selected_row + 1).saturating_sub(rows);
        return lines.into_iter().skip(skipped).take(rows).collect();
    }
    let edge_cap = rows - 1;
    let mut out = Vec::with_capacity(rows);
    if selected_row < edge_cap {
        out.extend(lines.into_iter().take(edge_cap));
        let below = total - edge_cap;
        out.push(Line::styled(
            format!("  ↓ {below} more"),
            theme.role(ThemeRole::Supporting),
        ));
    } else if selected_row >= total - edge_cap {
        let start = total - edge_cap;
        out.push(Line::styled(
            format!("  ↑ {start} above"),
            theme.role(ThemeRole::Supporting),
        ));
        out.extend(lines.into_iter().skip(start));
    } else {
        let content = rows - 2;
        let start = (selected_row + 1).saturating_sub(content);
        let end = start + content;
        out.push(Line::styled(
            format!("  ↑ {start} above"),
            theme.role(ThemeRole::Supporting),
        ));
        out.extend(lines.into_iter().skip(start).take(content));
        out.push(Line::styled(
            format!("  ↓ {} more", total - end),
            theme.role(ThemeRole::Supporting),
        ));
    }
    out
}
