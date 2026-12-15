//! Drawing the sessions recovery browser inside the shared terminal shell grid.

use super::{DisplayRow, FilterPicker, FilterPickerKind, SessionsState};
use crate::ops::sessions::ListedSession;
use crate::tui::theme::{Theme, ThemeRole};
use crate::tui::view::{
    BodyTracks, FooterBehavior, ResponsiveShellSpec, ShellHints, ShellLayout, ShellStatus,
    SpanningBands, action_line, action_prefix, display_width, fit_cells, fit_path_cells, fit_right,
    group_gap, render_backdrop, render_responsive_shell, scroll_offset, wrap_cells,
};
use chrono::{DateTime, Utc};
use ratatui::Frame;
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::Paragraph;
use std::path::Path;
use toly_core::ProviderKind;
use toly_providers::SessionState;

/// Minimum width reserved for the owning account column.
const OWNER_MIN_WIDTH: usize = 8;
/// Maximum width reserved for the owning account column.
const OWNER_MAX_WIDTH: usize = 18;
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
/// Display cells occupied by the selection marker and folder glyph (`"> ▾ "` / `"  ▾ "`).
const FOLDER_PREFIX_WIDTH: usize = 4;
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

/// Footer keys shown while choosing a Provider or Account filter.
const FILTER_FOOTER_KEYS: &[(&str, &str)] =
    &[("Up/Down", "Choose"), ("Enter", "Apply"), ("Esc", "Cancel")];

/// Footer keys shown while viewing Sessions Help.
const HELP_FOOTER_KEYS: &[(&str, &str)] = &[
    ("Up/Down", "Scroll"),
    ("Esc", "Close"),
    ("?", "Close"),
    ("q", "Close"),
];

/// Local bindings listed under "Here" in contextual Help.
const HELP_HERE: &[(&str, &str)] = &[
    ("Enter", "Resume session, toggle folder, or expand"),
    ("Space", "Expand or collapse focused folder"),
    ("f", "Find in loaded list"),
    ("a", "Toggle current folder or all folders"),
    ("p", "Filter by agent / provider"),
    ("u", "Filter by account"),
    ("c", "Clear folder, provider, account, and search scope"),
    ("m", "Show more sessions"),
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

const fn provider_display_name(provider: ProviderKind) -> &'static str {
    match provider {
        ProviderKind::Agy => "Antigravity",
        ProviderKind::Claude => "Claude Code",
        ProviderKind::Codex => "Codex",
        ProviderKind::Copilot => "Copilot",
        ProviderKind::Opencode => "OpenCode",
    }
}

/// Everything one frame of the sessions screen is drawn from.
pub(in crate::tui) struct SessionsFrame<'a> {
    pub(in crate::tui) state: &'a SessionsState,
    pub(in crate::tui) theme: &'a Theme,
}

impl SessionsFrame<'_> {
    pub(in crate::tui) fn render(&self, frame: &mut Frame<'_>, area: Rect) {
        self.state.last_viewport_height.set(area.height);

        if self.state.help {
            self.render_help(frame, area);
            return;
        }
        if let Some(picker) = self.state.filter_picker {
            self.render_filter_picker(frame, area, picker);
            return;
        }

        let Some(probe_regions) = ShellLayout::compute_responsive(
            area,
            BodyTracks::SingleColumn,
            SpanningBands::default(),
            FooterBehavior::Responsive { content_rows: 0 },
            self.state.notice.is_some(),
        ) else {
            let _ = render_backdrop(frame, self.theme);
            return;
        };

        let show_find = self.state.searching || !self.state.query.is_empty();
        let list_w = usize::from(probe_regions.primary.width);
        let list_h =
            usize::from(
                probe_regions
                    .primary
                    .height
                    .saturating_sub(if show_find { 2 } else { 0 }),
            );
        let visual_rows = self.build_visual_rows(list_w, list_h);
        let content_rows =
            u16::try_from(visual_rows.len() + if show_find { 2 } else { 0 }).unwrap_or(u16::MAX);

        let selected_action = (!self.state.searching).then(|| self.state.selected_verb());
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

        let spec = ResponsiveShellSpec {
            title: "Toly / Sessions",
            title_right: None,
            context: "",
            selected_action,
            hints: ShellHints {
                esc_label: Some("Back"),
                menu: true,
                help: true,
                secondary: &[
                    ("f", "Find"),
                    ("a", "All folders"),
                    ("p", "Provider"),
                    ("u", "Account"),
                ],
                override_mode: self.state.searching.then_some(SEARCH_FOOTER_KEYS),
            },
            status,
            tracks: BodyTracks::SingleColumn,
            bands: SpanningBands::default(),
            footer: FooterBehavior::Responsive { content_rows },
        };

        let Some(regions) = render_responsive_shell(frame, area, &spec, self.theme) else {
            return;
        };

        self.render_primary(frame, regions.primary, visual_rows);
    }

    fn render_filter_picker(&self, frame: &mut Frame<'_>, area: Rect, picker: FilterPicker) {
        let (title, labels): (&str, Vec<String>) = match picker.kind {
            FilterPickerKind::Provider => {
                let opts = SessionsState::provider_picker_options();
                let labels = opts
                    .into_iter()
                    .map(|opt| {
                        let name = opt.map_or("All", provider_display_name);
                        if opt == self.state.filter.provider {
                            format!("{name} (current)")
                        } else {
                            name.to_owned()
                        }
                    })
                    .collect();
                ("Agent", labels)
            }
            FilterPickerKind::Account => {
                let opts = self.state.account_picker_options();
                let labels = opts
                    .into_iter()
                    .map(|opt| {
                        let is_current = opt.as_ref() == self.state.filter.account.as_ref();
                        let name = opt.map_or_else(|| "All".to_owned(), |id| id.to_string());
                        if is_current {
                            format!("{name} (current)")
                        } else {
                            name
                        }
                    })
                    .collect();
                ("Account", labels)
            }
        };

        let content_rows = u16::try_from(2 + labels.len()).unwrap_or(u16::MAX);
        let spec = ResponsiveShellSpec {
            title: "Toly / Sessions / Filter",
            title_right: None,
            context: "",
            selected_action: Some("Apply"),
            hints: ShellHints {
                esc_label: Some("Cancel"),
                menu: false,
                help: false,
                secondary: &[],
                override_mode: Some(FILTER_FOOTER_KEYS),
            },
            status: None,
            tracks: BodyTracks::SingleColumn,
            bands: SpanningBands::default(),
            footer: FooterBehavior::Responsive { content_rows },
        };
        let Some(regions) = render_responsive_shell(frame, area, &spec, self.theme) else {
            return;
        };

        let width = usize::from(regions.primary.width);
        let cursor = picker.cursor.min(labels.len().saturating_sub(1));
        let mut lines = vec![
            Line::styled(
                format!("  {title}"),
                self.theme
                    .role(ThemeRole::Heading)
                    .add_modifier(Modifier::BOLD),
            ),
            group_gap(),
        ];
        for (idx, label) in labels.iter().enumerate() {
            lines.push(action_line(self.theme, idx == cursor, label, width));
        }
        let visible_h = usize::from(regions.primary.height).max(1);
        let offset = scroll_offset(2 + cursor, visible_h);
        let shown: Vec<Line<'static>> = lines.into_iter().skip(offset).take(visible_h).collect();
        frame.render_widget(Paragraph::new(shown), regions.primary);
    }

    fn render_help(&self, frame: &mut Frame<'_>, area: Rect) {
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
        push_help_group(&mut lines, "Here", HELP_HERE, width, self.theme);
        lines.push(group_gap());
        push_help_group(&mut lines, "Everywhere", HELP_EVERYWHERE, width, self.theme);

        let content_rows = u16::try_from(lines.len()).unwrap_or(u16::MAX);
        let spec = ResponsiveShellSpec {
            title: "Toly / Sessions / Help",
            title_right: None,
            context: "",
            selected_action: None,
            hints: ShellHints {
                esc_label: Some("Close"),
                menu: false,
                help: false,
                secondary: &[],
                override_mode: Some(HELP_FOOTER_KEYS),
            },
            status: None,
            tracks: BodyTracks::SingleColumn,
            bands: SpanningBands::default(),
            footer: FooterBehavior::Responsive { content_rows },
        };
        let Some(regions) = render_responsive_shell(frame, area, &spec, self.theme) else {
            return;
        };

        let visible_h = usize::from(regions.primary.height).max(1);
        let max_scroll = lines.len().saturating_sub(visible_h);
        let offset = self.state.help_scroll.min(max_scroll);
        let shown: Vec<Line<'static>> = lines.into_iter().skip(offset).take(visible_h).collect();
        frame.render_widget(Paragraph::new(shown), regions.primary);
    }

    fn render_primary(
        &self,
        frame: &mut Frame<'_>,
        area: Rect,
        visual_rows: Vec<(Line<'static>, Option<usize>)>,
    ) {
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
        if list_area.height == 0 || list_area.width == 0 {
            return;
        }
        let viewport_rows = usize::from(list_area.height).max(1);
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
        frame.render_widget(Paragraph::new(visible_lines), list_area);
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

    fn build_visual_rows(
        &self,
        width: usize,
        list_avail: usize,
    ) -> Vec<(Line<'static>, Option<usize>)> {
        let visible = if self.state.is_loading() {
            Vec::new()
        } else {
            self.state.visible()
        };
        let display_rows = self.state.display_rows();

        let gapped = self.build_visual_rows_with_gap(&visible, &display_rows, width, true);
        if gapped.len() > list_avail {
            let dense = self.build_visual_rows_with_gap(&visible, &display_rows, width, false);
            if dense.len() <= list_avail {
                return dense;
            }
        }
        gapped
    }

    fn build_visual_rows_with_gap(
        &self,
        visible: &[&ListedSession],
        display_rows: &[DisplayRow<'_>],
        width: usize,
        include_session_gaps: bool,
    ) -> Vec<(Line<'static>, Option<usize>)> {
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
        let (owner_width, time_width) = column_widths(visible, now);
        let dir_scoped = self.state.filter.directory.is_some();
        let mut saw_other_folder_gap = false;

        for (idx, row) in display_rows.iter().enumerate() {
            let selected = idx == self.state.cursor;
            let has_next = idx + 1 < display_rows.len();
            match row {
                DisplayRow::Folder {
                    key,
                    count,
                    expanded,
                } => {
                    visual_rows.push((
                        self.folder_line(key.as_deref(), *count, *expanded, selected, width),
                        Some(idx),
                    ));
                    if has_next && include_session_gaps {
                        visual_rows.push((group_gap(), None));
                    }
                }
                DisplayRow::Session(item) => {
                    visual_rows.push((
                        self.row_line(item, selected, now, owner_width, time_width, width),
                        Some(idx),
                    ));
                    if has_next && include_session_gaps {
                        visual_rows.push((group_gap(), None));
                    }
                }
                DisplayRow::More(remaining) => {
                    let text = format!("{remaining} more");
                    let marker = action_prefix(selected);
                    let line = if selected {
                        Line::styled(
                            fit_cells(&format!("{marker}  {text}"), width),
                            self.theme.role(ThemeRole::Selection),
                        )
                    } else {
                        Line::styled(
                            fit_cells(&format!("    {text}"), width),
                            self.theme.role(ThemeRole::Supporting),
                        )
                    };
                    visual_rows.push((line, Some(idx)));
                    if has_next && include_session_gaps {
                        visual_rows.push((group_gap(), None));
                    }
                }
                DisplayRow::OtherFolder { key, count } => {
                    if !saw_other_folder_gap && !visible.is_empty() {
                        visual_rows.push((group_gap(), None));
                        saw_other_folder_gap = true;
                    }
                    visual_rows.push((
                        self.other_folder_line(key.as_deref(), *count, selected, width),
                        Some(idx),
                    ));
                }
                DisplayRow::Action(action) => {
                    visual_rows.push((
                        action_line(self.theme, selected, action.label(dir_scoped), width),
                        Some(idx),
                    ));
                }
            }
        }

        visual_rows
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
        selected: bool,
        width: usize,
    ) -> Line<'static> {
        let marker = action_prefix(selected);
        let glyph = if expanded { "▾ " } else { "▸ " };
        let count_tag = if expanded {
            String::new()
        } else {
            format!("   {count}")
        };
        let raw_name = path.map_or_else(|| "other / no folder".to_owned(), display_folder_path);
        let fixed_w = FOLDER_PREFIX_WIDTH + display_width(&count_tag);
        let path_room = width.saturating_sub(fixed_w).max(MIN_TITLE_WIDTH);
        let fitted_name = if path.is_some() {
            fit_path_cells(&raw_name, path_room)
        } else {
            fit_cells(&raw_name, path_room)
        };
        let label_text = format!("{marker}{glyph}{fitted_name}{count_tag}");
        let clipped = fit_cells(&label_text, width);
        if selected {
            return Line::styled(clipped, self.theme.role(ThemeRole::Selection));
        }
        Line::from(vec![
            Span::styled(marker, self.theme.role(ThemeRole::Ink)),
            Span::styled(
                glyph,
                self.theme.role(ThemeRole::Ink).add_modifier(Modifier::BOLD),
            ),
            Span::styled(
                fitted_name,
                self.theme.role(ThemeRole::Ink).add_modifier(Modifier::BOLD),
            ),
            Span::styled(count_tag, self.theme.role(ThemeRole::Supporting)),
        ])
    }

    fn other_folder_line(
        &self,
        path: Option<&Path>,
        count: usize,
        selected: bool,
        width: usize,
    ) -> Line<'static> {
        let marker = action_prefix(selected);
        let glyph = "▸ ";
        let count_tag = format!("   {count}");
        let raw_name = path.map_or_else(|| "other / no folder".to_owned(), display_folder_path);
        let fixed_w = FOLDER_PREFIX_WIDTH + display_width(&count_tag);
        let path_room = width.saturating_sub(fixed_w).max(MIN_TITLE_WIDTH);
        let fitted_name = if path.is_some() {
            fit_path_cells(&raw_name, path_room)
        } else {
            fit_cells(&raw_name, path_room)
        };
        let label_text = format!("{marker}{glyph}{fitted_name}{count_tag}");
        let clipped = fit_cells(&label_text, width);
        if selected {
            Line::styled(clipped, self.theme.role(ThemeRole::Selection))
        } else {
            Line::styled(clipped, self.theme.role(ThemeRole::Supporting))
        }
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
        let time_raw = format_session_time(now, item.session.updated_at, item.state());

        let width_u16 = u16::try_from(width).unwrap_or(u16::MAX);
        let owner_u16 = u16::try_from(owner_width).unwrap_or(u16::MAX);
        let time_u16 = u16::try_from(time_width).unwrap_or(u16::MAX);
        let prefix_u16 = u16::try_from(SESSION_PREFIX_WIDTH).unwrap_or(4);
        let gap_u16 = u16::try_from(COLUMN_GAP).unwrap_or(2);
        let [_, title_r, owner_r, time_r] = Layout::horizontal([
            Constraint::Length(prefix_u16),
            Constraint::Fill(1),
            Constraint::Length(owner_u16.min(width_u16.saturating_sub(
                prefix_u16
                    + u16::try_from(MIN_TITLE_WIDTH).unwrap_or(12)
                    + gap_u16 * 2
                    + u16::try_from(TIME_MIN_WIDTH).unwrap_or(6),
            ))),
            Constraint::Length(time_u16.min(width_u16.saturating_sub(
                prefix_u16 + u16::try_from(MIN_TITLE_WIDTH).unwrap_or(12) + gap_u16 * 2,
            ))),
        ])
        .spacing(gap_u16)
        .areas(Rect::new(0, 0, width_u16, 1));
        let actual_title_w = usize::from(title_r.width);
        let actual_owner_w = usize::from(owner_r.width);
        let actual_time_w = usize::from(time_r.width);

        let title_fit = fit_cells(title_raw, actual_title_w);
        let title_pad = " ".repeat(actual_title_w.saturating_sub(display_width(&title_fit)));
        let owner_fit = fit_cells(owner_raw, actual_owner_w);
        let owner_pad = " ".repeat(actual_owner_w.saturating_sub(display_width(&owner_fit)));
        let time_fit = fit_right(&time_raw, actual_time_w);
        let gap = " ".repeat(COLUMN_GAP);

        if selected {
            let combined =
                format!("{indent}{title_fit}{title_pad}{gap}{owner_fit}{owner_pad}{gap}{time_fit}");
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
            Span::styled(owner_fit, self.theme.role(ThemeRole::Supporting)),
            Span::styled(owner_pad, self.theme.role(ThemeRole::Ink)),
            Span::styled(gap, self.theme.role(ThemeRole::Ink)),
            Span::styled(time_fit, time_style),
        ])
    }
}

fn display_folder_path(path: &Path) -> String {
    if let Some(home) = std::env::var_os("HOME").map(std::path::PathBuf::from)
        && let Ok(relative) = path.strip_prefix(&home)
    {
        let suffix = relative.to_string_lossy();
        return if suffix.is_empty() {
            "~".to_owned()
        } else {
            format!("~/{suffix}")
        };
    }
    path.display().to_string()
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
        SessionState::Active => format!("active, {when}"),
        SessionState::LikelyActive => format!("recent, {when}"),
        SessionState::Saved => when,
    }
}
