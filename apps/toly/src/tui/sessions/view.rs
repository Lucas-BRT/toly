//! Drawing the sessions recovery browser inside the shared terminal shell grid.

use super::{DisplayRow, SessionsState};
use crate::ops::sessions::ListedSession;
use crate::tui::theme::{Theme, ThemeRole};
use crate::tui::view::{
    ShellHints, ShellSpec, ShellSplit, ShellStatus, action_line, action_prefix, display_width,
    fit_cells, fit_path_cells, group_gap, render_passive_preview, render_shell, scroll_offset,
    wrap_cells,
};
use chrono::{DateTime, Utc};
use ratatui::Frame;
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::Paragraph;
use std::path::Path;
use toly_providers::SessionState;

/// Minimum width reserved for the owning account column.
const OWNER_MIN_WIDTH: usize = 8;
/// Maximum width reserved for the owning account column.
const OWNER_MAX_WIDTH: usize = 18;
/// Maximum columns reserved for the provider on full-screen rows.
const PROVIDER_WIDTH: usize = 16;
/// Minimum width reserved for the formatted time column.
const TIME_MIN_WIDTH: usize = 6;
/// Maximum width reserved for the formatted time column.
const TIME_MAX_WIDTH: usize = 16;
/// Minimum width preserved for session titles.
const MIN_TITLE_WIDTH: usize = 12;
/// Display cells between adjacent columns in a session row.
const COLUMN_GAP: usize = 2;
/// Display cells occupied by the selection marker and session indent (`">   "` / `"    "`).
const SESSION_PREFIX_WIDTH: usize = 4;
/// Display cells occupied by the selection marker and folder glyph (`"> [-] "` / `"  [-] "`).
const FOLDER_PREFIX_WIDTH: usize = 6;
/// Maximum columns shown for the inline Find text input.
const SEARCH_INPUT_WIDTH: usize = 32;
/// Key column width inside the Sessions Help view.
const HELP_KEY_WIDTH: usize = 16;
/// Seconds in one minute.
const SECS_PER_MINUTE: i64 = 60;
/// Seconds in one hour.
const SECS_PER_HOUR: i64 = 3600;
/// Seconds in one day.
const SECS_PER_DAY: i64 = 86_400;
/// Days in one week.
const DAYS_PER_WEEK: i64 = 7;

/// Footer keys shown while editing the inline Find input.
const SEARCH_FOOTER_KEYS: &[(&str, &str)] = &[
    ("Type", "Find"),
    ("Up/Down", "Pick"),
    ("Enter", "Apply"),
    ("Esc", "Cancel"),
];

/// Footer keys shown while viewing Sessions Help.
const HELP_FOOTER_KEYS: &[(&str, &str)] = &[
    ("Up/Down", "Scroll"),
    ("Esc", "Close"),
    ("?", "Close"),
    ("q", "Close"),
];

/// Local bindings listed under "Here" in contextual Help.
const HELP_HERE: &[(&str, &str)] = &[
    ("Enter", "Resume session, toggle folder, or run action"),
    ("Space", "Expand or collapse focused folder"),
    ("f", "Find in loaded list"),
    ("a", "Toggle current folder or all folders"),
    ("c", "Clear folder, provider, account, and search scope"),
    ("m", "Load more recent sessions per account"),
    ("r", "Reload sessions"),
    ("Up / Down / Tab", "Move selection (Home, End, PgUp, PgDn)"),
];

/// Global bindings listed under "Everywhere" in contextual Help.
const HELP_EVERYWHERE: &[(&str, &str)] = &[
    ("/", "Open Menu"),
    (
        "1-6",
        "Jump to Home, Accounts, Sessions, Usage, Settings, Doctor",
    ),
    ("Esc", "Back one level (or close Help)"),
    ("?", "Toggle Help"),
    ("q / Ctrl-C", "Quit"),
];

/// Everything one frame of the sessions screen is drawn from.
pub(in crate::tui) struct SessionsFrame<'a> {
    pub(in crate::tui) state: &'a SessionsState,
    pub(in crate::tui) theme: &'a Theme,
}

impl SessionsFrame<'_> {
    pub(in crate::tui) fn render(&self, frame: &mut Frame<'_>, area: Rect) {
        if self.state.help {
            self.render_help(frame, area);
            return;
        }

        let total = self.state.report.sessions.len();
        let shown = self.state.visible().len();
        let title_right = if self.state.is_loading() {
            None
        } else if !self.state.query.is_empty() {
            Some(format!("{shown} of {total}"))
        } else if total > 0 {
            Some(if total == 1 {
                "1 session".to_owned()
            } else {
                format!("{total} sessions")
            })
        } else {
            None
        };

        let context = self.context_line_text();
        let selected_action = (!self.state.searching).then(|| self.state.selected_verb());

        let has_scope = self.state.has_scope_restriction();
        let secondary: &[(&str, &str)] = if has_scope {
            &[
                ("f", "Find"),
                ("a", "Folders"),
                ("c", "Clear"),
                ("m", "More"),
                ("r", "Reload"),
            ]
        } else {
            &[
                ("f", "Find"),
                ("a", "Folders"),
                ("m", "More"),
                ("r", "Reload"),
            ]
        };

        let status_role =
            if !self.state.report.warnings.is_empty() && self.state.report.sessions.is_empty() {
                ThemeRole::Failure
            } else {
                ThemeRole::Attention
            };
        let status = self.state.notice.as_deref().map(|text| ShellStatus {
            text,
            role: status_role,
        });

        let spec = ShellSpec {
            title: "Toly / Sessions",
            title_right: title_right.as_deref(),
            context: &context,
            selected_action,
            hints: ShellHints {
                esc_label: Some("Back"),
                menu: true,
                help: true,
                secondary,
                override_mode: self.state.searching.then_some(SEARCH_FOOTER_KEYS),
            },
            status,
            split: ShellSplit::PassivePreview,
        };

        let Some(regions) = render_shell(frame, area, &spec, self.theme) else {
            return;
        };

        self.render_primary(frame, regions.primary);
        if let Some(preview) = regions.preview {
            self.render_preview(frame, preview);
        }
    }

    fn render_help(&self, frame: &mut Frame<'_>, area: Rect) {
        let spec = ShellSpec {
            title: "Toly / Sessions / Help",
            title_right: None,
            context: "Sessions keyboard shortcuts",
            selected_action: None,
            hints: ShellHints {
                esc_label: Some("Close"),
                menu: false,
                help: false,
                secondary: &[],
                override_mode: Some(HELP_FOOTER_KEYS),
            },
            status: None,
            split: ShellSplit::SingleColumn,
        };
        let Some(regions) = render_shell(frame, area, &spec, self.theme) else {
            return;
        };
        let width = usize::from(regions.primary.width);
        let mut lines = Vec::new();
        push_help_group(&mut lines, "Here", HELP_HERE, width, self.theme);
        lines.push(group_gap());
        push_help_group(&mut lines, "Everywhere", HELP_EVERYWHERE, width, self.theme);

        let visible_h = usize::from(regions.primary.height).max(1);
        let max_scroll = lines.len().saturating_sub(visible_h);
        let offset = self.state.help_scroll.min(max_scroll);
        let shown: Vec<Line<'static>> = lines.into_iter().skip(offset).take(visible_h).collect();
        frame.render_widget(Paragraph::new(shown), regions.primary);
    }

    fn context_line_text(&self) -> String {
        let mut parts = Vec::new();
        let folder = match &self.state.filter.directory {
            Some(dir) if dir == &self.state.cwd => "Current folder".to_owned(),
            Some(dir) => format!("Folder {}", short_path(dir)),
            None => "All folders".to_owned(),
        };
        parts.push(folder);
        if let Some(provider) = self.state.filter.provider {
            parts.push(provider.to_string());
        }
        if let Some(account) = &self.state.filter.account {
            parts.push(account.to_string());
        }
        if self.state.filter.limit_per_account > super::LOAD_MORE_STEP {
            parts.push(format!("cap {}/acct", self.state.filter.limit_per_account));
        }

        let scope = parts.join(" · ");
        let freshness = self.freshness_label();
        match freshness {
            Some(age) => format!("{scope}    {age}"),
            None => scope,
        }
    }

    fn freshness_label(&self) -> Option<String> {
        #[cfg(test)]
        if let Some(secs) = self.state.test_updated_secs() {
            let age = format_age_secs(secs);
            return Some(if self.state.is_refreshing() {
                format!("{age} · refreshing...")
            } else {
                age
            });
        }
        if let Some(at) = self.state.updated_at {
            let age = format_age_secs(at.elapsed().as_secs());
            return Some(if self.state.is_refreshing() {
                format!("{age} · refreshing...")
            } else {
                age
            });
        }
        self.state.is_loading().then(|| "Scanning...".to_owned())
    }

    fn render_primary(&self, frame: &mut Frame<'_>, area: Rect) {
        if area.height == 0 || area.width == 0 {
            return;
        }
        let show_find = self.state.searching || !self.state.query.is_empty();
        let list_area = if show_find && area.height >= 3 {
            let [find_row, _, body_area] = Layout::vertical([
                Constraint::Length(1),
                Constraint::Length(1),
                Constraint::Min(0),
            ])
            .areas(area);
            self.render_find_row(frame, find_row);
            body_area
        } else {
            area
        };
        self.render_list(frame, list_area);
    }

    fn render_find_row(&self, frame: &mut Frame<'_>, area: Rect) {
        let total = self.state.report.sessions.len();
        let shown = self.state.visible().len();
        let count_label = format!("  ({shown} of {total})");
        let prefix = "Find  ";
        let fixed_w = display_width(prefix) + display_width(&count_label);
        let input_w = usize::from(area.width)
            .saturating_sub(fixed_w)
            .clamp(1, SEARCH_INPUT_WIDTH);
        let query = self
            .state
            .query
            .visible_window(input_w, self.state.searching);
        let query_style = if self.state.searching {
            self.theme.role(ThemeRole::Selection)
        } else {
            self.theme.role(ThemeRole::Action)
        };
        let line = Line::from(vec![
            Span::styled(prefix, self.theme.role(ThemeRole::Heading)),
            Span::styled(query, query_style),
            Span::styled(count_label, self.theme.role(ThemeRole::Supporting)),
        ]);
        frame.render_widget(Paragraph::new(line), area);
    }

    fn render_list(&self, frame: &mut Frame<'_>, area: Rect) {
        if area.height == 0 || area.width == 0 {
            return;
        }
        let width = usize::from(area.width);
        let visible = if self.state.is_loading() {
            Vec::new()
        } else {
            self.state.visible()
        };
        let display_rows = self.state.display_rows();

        let mut visual_rows: Vec<(Line<'static>, Option<usize>)> = Vec::new();
        if self.state.is_loading() {
            for wrapped in wrap_cells(
                "Scanning provider profiles for recoverable sessions...",
                width,
            ) {
                visual_rows.push((
                    Line::styled(wrapped, self.theme.role(ThemeRole::Supporting)),
                    None,
                ));
            }
            visual_rows.push((group_gap(), None));
        } else if visible.is_empty() {
            let empty_msg = self.empty_state_message();
            for wrapped in wrap_cells(&empty_msg, width) {
                visual_rows.push((
                    Line::styled(wrapped, self.theme.role(ThemeRole::Supporting)),
                    None,
                ));
            }
            visual_rows.push((group_gap(), None));
        }

        let now = self.state.current_utc_now();
        let (owner_width, time_width) = column_widths(&visible, now);
        let dir_scoped = self.state.filter.directory.is_some();
        let mut saw_content_row = false;
        let mut added_action_gap = false;

        for (idx, row) in display_rows.iter().enumerate() {
            let selected = idx == self.state.cursor;
            match row {
                DisplayRow::Folder {
                    key,
                    count,
                    expanded,
                    is_current,
                } => {
                    saw_content_row = true;
                    visual_rows.push((
                        self.folder_line(
                            key.as_deref(),
                            *count,
                            *expanded,
                            *is_current,
                            selected,
                            width,
                        ),
                        Some(idx),
                    ));
                }
                DisplayRow::Session(item) => {
                    saw_content_row = true;
                    visual_rows.push((
                        self.row_line(item, selected, now, owner_width, time_width, width),
                        Some(idx),
                    ));
                }
                DisplayRow::Action(action) => {
                    if saw_content_row && !added_action_gap {
                        visual_rows.push((group_gap(), None));
                        added_action_gap = true;
                    }
                    visual_rows.push((
                        action_line(self.theme, selected, action.label(dir_scoped), width),
                        Some(idx),
                    ));
                }
            }
        }

        let viewport_rows = usize::from(area.height).max(1);
        let visual_cursor = visual_rows
            .iter()
            .position(|(_, row_idx)| *row_idx == Some(self.state.cursor))
            .unwrap_or(0);
        let offset = scroll_offset(visual_cursor, viewport_rows);
        let visible_lines: Vec<Line<'static>> = visual_rows
            .into_iter()
            .skip(offset)
            .take(viewport_rows)
            .map(|(line, _)| line)
            .collect();
        frame.render_widget(Paragraph::new(visible_lines), area);
    }

    fn empty_state_message(&self) -> String {
        if !self.state.query.is_empty() {
            return format!(
                "No sessions in the loaded scope match \"{}\".",
                self.state.query.as_str()
            );
        }
        if !self.state.report.warnings.is_empty() {
            return "Could not load sessions from provider profiles.".to_owned();
        }
        if self.state.filter.directory.is_some() {
            return "No sessions in current folder.".to_owned();
        }
        if self.state.filter.provider.is_some() || self.state.filter.account.is_some() {
            return "No sessions in this provider or account scope.".to_owned();
        }
        "No resumable sessions found across all folders.".to_owned()
    }

    fn folder_line(
        &self,
        path: Option<&Path>,
        count: usize,
        expanded: bool,
        is_current: bool,
        selected: bool,
        width: usize,
    ) -> Line<'static> {
        let marker = action_prefix(selected);
        let glyph = if expanded { "[-] " } else { "[+] " };
        let current_tag = if is_current { " (current)" } else { "" };
        let count_tag = format!(" · {count}");
        let raw_name = path.map_or_else(
            || "other / no folder".to_owned(),
            |p| p.display().to_string(),
        );
        let fixed_w = FOLDER_PREFIX_WIDTH + display_width(current_tag) + display_width(&count_tag);
        let path_room = width.saturating_sub(fixed_w).max(MIN_TITLE_WIDTH);
        let name = if path.is_some() {
            fit_path_cells(&raw_name, path_room)
        } else {
            fit_cells(&raw_name, path_room)
        };
        let label_text = format!("{marker}{glyph}{name}{current_tag}{count_tag}");
        let clipped = fit_cells(&label_text, width);
        if selected {
            return Line::styled(clipped, self.theme.role(ThemeRole::Selection));
        }

        // Split back into styled spans while staying strictly within `width`.
        let name_budget = width.saturating_sub(fixed_w);
        let fitted_name = if path.is_some() {
            fit_path_cells(&raw_name, name_budget)
        } else {
            fit_cells(&raw_name, name_budget)
        };
        Line::from(vec![
            Span::styled(marker, self.theme.role(ThemeRole::Ink)),
            Span::styled(glyph, self.theme.role(ThemeRole::Heading)),
            Span::styled(fitted_name, self.theme.role(ThemeRole::Heading)),
            Span::styled(current_tag, self.theme.role(ThemeRole::Action)),
            Span::styled(count_tag, self.theme.role(ThemeRole::Supporting)),
        ])
    }

    fn row_line(
        &self,
        item: &ListedSession,
        selected: bool,
        now: DateTime<Utc>,
        owner_width: usize,
        time_width: usize,
        width: usize,
    ) -> Line<'static> {
        let marker = action_prefix(selected);
        let indent = format!("{marker}  ");

        let title_raw = item
            .session
            .title
            .as_deref()
            .unwrap_or_else(|| item.session.id.as_str());
        let owner_raw = item.account_id.as_str();
        let provider_raw = item.provider.to_string();
        let time_raw = format_session_time(now, item.session.updated_at, item.state());
        let show_provider = width >= 100;

        let provider_width = if show_provider {
            display_width(&provider_raw).min(PROVIDER_WIDTH)
        } else {
            0
        };
        let column_gaps = if show_provider { 3 } else { 2 };
        let reserved = SESSION_PREFIX_WIDTH
            + owner_width
            + time_width
            + provider_width
            + COLUMN_GAP * column_gaps;
        let title_width = width.saturating_sub(reserved).max(MIN_TITLE_WIDTH);
        // Re-balance owner/time if the panel is narrow so total stays <= `width`.
        let actual_owner_w = owner_width.min(width.saturating_sub(
            SESSION_PREFIX_WIDTH
                + MIN_TITLE_WIDTH
                + COLUMN_GAP * column_gaps
                + TIME_MIN_WIDTH
                + provider_width,
        ));
        let actual_time_w = time_width.min(width.saturating_sub(
            SESSION_PREFIX_WIDTH
                + MIN_TITLE_WIDTH
                + actual_owner_w
                + COLUMN_GAP * column_gaps
                + provider_width,
        ));
        let actual_title_w = width.saturating_sub(
            SESSION_PREFIX_WIDTH
                + actual_owner_w
                + actual_time_w
                + provider_width
                + COLUMN_GAP * column_gaps,
        );

        let title_fit = fit_cells(
            title_raw,
            actual_title_w.max(title_width.min(actual_title_w)),
        );
        let title_pad = " ".repeat(actual_title_w.saturating_sub(display_width(&title_fit)));
        let owner_fit = fit_cells(owner_raw, actual_owner_w);
        let owner_pad = " ".repeat(actual_owner_w.saturating_sub(display_width(&owner_fit)));
        let provider_fit = fit_cells(&provider_raw, provider_width);
        let provider_pad = " ".repeat(provider_width.saturating_sub(display_width(&provider_fit)));
        let time_fit = fit_cells(&time_raw, actual_time_w);
        let gap = " ".repeat(COLUMN_GAP);

        if selected {
            let provider = if show_provider {
                format!("{gap}{provider_fit}{provider_pad}")
            } else {
                String::new()
            };
            let combined = format!(
                "{indent}{title_fit}{title_pad}{gap}{owner_fit}{owner_pad}{provider}{gap}{time_fit}"
            );
            return Line::styled(
                fit_cells(&combined, width),
                self.theme.role(ThemeRole::Selection),
            );
        }

        let time_style = match item.state() {
            SessionState::Active => self.theme.role(ThemeRole::Healthy),
            SessionState::LikelyActive => self.theme.role(ThemeRole::Attention),
            SessionState::Saved => self.theme.role(ThemeRole::Supporting),
        };

        Line::from(vec![
            Span::styled(indent, self.theme.role(ThemeRole::Ink)),
            Span::styled(title_fit, self.theme.role(ThemeRole::Ink)),
            Span::styled(title_pad, self.theme.role(ThemeRole::Ink)),
            Span::styled(gap.clone(), self.theme.role(ThemeRole::Ink)),
            Span::styled(owner_fit, self.theme.role(ThemeRole::Action)),
            Span::styled(owner_pad, self.theme.role(ThemeRole::Ink)),
            Span::styled(
                if show_provider {
                    gap.clone()
                } else {
                    String::new()
                },
                self.theme.role(ThemeRole::Ink),
            ),
            Span::styled(provider_fit, self.theme.role(ThemeRole::Heading)),
            Span::styled(provider_pad, self.theme.role(ThemeRole::Ink)),
            Span::styled(gap, self.theme.role(ThemeRole::Ink)),
            Span::styled(time_fit, time_style),
        ])
    }

    fn render_preview(&self, frame: &mut Frame<'_>, preview: Rect) {
        let rows = self.state.display_rows();
        let preview_w = usize::from(preview.width);
        let now = self.state.current_utc_now();

        match rows.get(self.state.cursor) {
            Some(DisplayRow::Session(item)) => {
                let title = item
                    .session
                    .title
                    .as_deref()
                    .unwrap_or_else(|| item.session.id.as_str());
                let folder = item
                    .session
                    .directory
                    .as_ref()
                    .map_or_else(|| "No folder".to_owned(), |p| p.display().to_string());
                let state_text = match item.state() {
                    SessionState::Active => "Active",
                    SessionState::LikelyActive => "Likely active",
                    SessionState::Saved => "Saved",
                };
                let time_text = format_session_time(now, item.session.updated_at, item.state());
                let stamp = item.session.updated_at.format("%Y-%m-%d %H:%M UTC");

                let mut raw_entries = vec![
                    format!("Title: {title}"),
                    format!("Owner: {} ({})", item.account_id, item.provider),
                    format!("State: {state_text}"),
                    format!("Folder: {folder}"),
                    format!("Updated: {time_text} ({stamp})"),
                    format!("Session ID: {}", item.session.id),
                ];
                if !self.state.extra_args.is_empty() {
                    raw_entries.push(format!(
                        "Forwarded args: {}",
                        self.state.extra_args.join(" ")
                    ));
                }
                let lines = wrapped_preview_lines(&raw_entries, preview_w);
                render_passive_preview(
                    frame,
                    preview,
                    Some("Selected session"),
                    &lines,
                    self.theme,
                );
            }
            Some(DisplayRow::Folder {
                key,
                count,
                expanded,
                is_current,
            }) => {
                let path = key.as_ref().map_or_else(
                    || "Other / no folder".to_owned(),
                    |p| p.display().to_string(),
                );
                let mut entries = vec![
                    format!("Path: {path}"),
                    format!("Sessions: {count}"),
                    format!("View: {}", if *expanded { "Expanded" } else { "Collapsed" }),
                ];
                if *is_current {
                    entries.push("Current working directory".to_owned());
                }
                let lines = wrapped_preview_lines(&entries, preview_w);
                render_passive_preview(frame, preview, Some("Folder"), &lines, self.theme);
            }
            Some(DisplayRow::Action(action)) => {
                let scoped = self.state.filter.directory.is_some();
                let lines =
                    wrapped_preview_lines(&[action.description(scoped).to_owned()], preview_w);
                render_passive_preview(
                    frame,
                    preview,
                    Some(action.label(scoped)),
                    &lines,
                    self.theme,
                );
            }
            None => {
                let lines = wrapped_preview_lines(&[self.empty_state_message()], preview_w);
                render_passive_preview(frame, preview, Some("Sessions"), &lines, self.theme);
            }
        }
    }
}

fn push_help_group(
    out: &mut Vec<Line<'static>>,
    heading: &str,
    entries: &[(&str, &str)],
    width: usize,
    theme: &Theme,
) {
    out.push(Line::styled(
        fit_cells(heading, width),
        theme.role(ThemeRole::Ink).add_modifier(Modifier::BOLD),
    ));
    let key_w = HELP_KEY_WIDTH.min(width.saturating_sub(8));
    let desc_w = width.saturating_sub(key_w + 2).max(8);
    let indent = " ".repeat(key_w + 2);
    for &(key, desc) in entries {
        let key_cell = fit_cells(key, key_w);
        let key_pad = " ".repeat(key_w.saturating_sub(display_width(&key_cell)));
        let wrapped = wrap_cells(desc, desc_w);
        for (idx, chunk) in wrapped.into_iter().enumerate() {
            if idx == 0 {
                out.push(Line::from(vec![
                    Span::styled(
                        format!("{key_cell}{key_pad}  "),
                        theme.role(ThemeRole::Heading),
                    ),
                    Span::styled(chunk, theme.role(ThemeRole::Ink)),
                ]));
            } else {
                out.push(Line::from(vec![
                    Span::styled(indent.clone(), Style::default()),
                    Span::styled(chunk, theme.role(ThemeRole::Ink)),
                ]));
            }
        }
    }
}

fn wrapped_preview_lines(entries: &[String], width: usize) -> Vec<Line<'static>> {
    let mut lines = Vec::new();
    for entry in entries {
        for chunk in wrap_cells(entry, width) {
            lines.push(Line::raw(chunk));
        }
    }
    lines
}

fn column_widths(visible: &[&ListedSession], now: DateTime<Utc>) -> (usize, usize) {
    let owner_width = visible
        .iter()
        .map(|item| display_width(item.account_id.as_str()))
        .max()
        .unwrap_or(OWNER_MIN_WIDTH)
        .clamp(OWNER_MIN_WIDTH, OWNER_MAX_WIDTH);
    let time_width = visible
        .iter()
        .map(|item| {
            display_width(&format_session_time(
                now,
                item.session.updated_at,
                item.state(),
            ))
        })
        .max()
        .unwrap_or(TIME_MIN_WIDTH)
        .clamp(TIME_MIN_WIDTH, TIME_MAX_WIDTH);
    (owner_width, time_width)
}

fn short_path(path: &Path) -> String {
    path.file_name()
        .and_then(|name| name.to_str())
        .map_or_else(|| path.display().to_string(), str::to_owned)
}

fn format_age_secs(secs: u64) -> String {
    if secs < 60 {
        format!("Updated {secs}s ago")
    } else {
        format!("Updated {}m ago", secs / 60)
    }
}

fn format_session_time(now: DateTime<Utc>, then: DateTime<Utc>, state: SessionState) -> String {
    let secs = (now - then).num_seconds().max(0);
    let cal_days = now
        .date_naive()
        .signed_duration_since(then.date_naive())
        .num_days();
    let when = if secs < SECS_PER_MINUTE {
        format!("{secs}s ago")
    } else if secs < SECS_PER_HOUR {
        format!("{}m ago", secs / SECS_PER_MINUTE)
    } else if cal_days <= 0 && secs < SECS_PER_DAY {
        format!("{}h ago", secs / SECS_PER_HOUR)
    } else if cal_days == 1 {
        format!("Yesterday {}", then.format("%H:%M"))
    } else if cal_days < DAYS_PER_WEEK {
        then.format("%a %H:%M").to_string()
    } else {
        then.format("%b %d").to_string()
    };
    match state {
        SessionState::Active => format!("active · {when}"),
        SessionState::LikelyActive => format!("recent · {when}"),
        SessionState::Saved => when,
    }
}
