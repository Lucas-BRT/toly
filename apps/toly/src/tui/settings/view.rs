//! Drawing the settings index and category pages across responsive tiers.

use super::{
    CalibrationChangeRow, CalibrationPreviewState, ChoiceListState, Preferences, ReleaseStatus,
    Setting, SettingsOverlay, SettingsPane, SettingsState, Tab, UpdateConfirmState,
};
use crate::ops::tools::{ToolCell, ToolKind};
use crate::tui::theme::{Theme, ThemeRole};
use crate::tui::view::{
    BodyTracks, FooterBehavior, ResponsiveShellSpec, SELECTION_PREFIX, ShellHints, ShellRegions,
    ShellStatus, SpanningBands, TWO_TRACK_MIN_WIDTH, TrackOrder, UNSELECTED_PREFIX, action_prefix,
    clip_line_cells, display_width, fit_cells, group_gap, render_responsive_shell, wrap_prose,
    wrapped_line_count,
};
use ratatui::Frame;
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::style::Modifier;
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Borders, Paragraph, Wrap};
use toly_core::{CalibrationRecommendation, ModelCalibrationReport};
use toly_store::StatuslineDirection;

/// Eighths-block glyphs for the inline cost-per-turn vs context-size chart.
/// Bounds of the name column in the Tools matrix supporting pane, in characters.
const TOOL_NAME_MIN: usize = 10;
const TOOL_NAME_MAX: usize = 24;
/// Width of a tool checkbox or status cell (`●  `, `○  `, `own`).
const TOOL_CELL_WIDTH: usize = 3;

const UP_EIGHTHS: [&str; 8] = ["▁", "▂", "▃", "▄", "▅", "▆", "▇", "█"];
/// Minimum body height needed to show the inline autocompact chart below the policy rows.
const MIN_AUTOCOMPACT_LOWER_HEIGHT: u16 = 11;
/// Minimum clean sessions required before empirical autocompact calibration is plotted.
const MIN_CALIBRATION_SESSIONS: usize = 3;
/// Minimum horizontal columns for the inline cost-per-turn vs context-size chart.
const MIN_CHART_COLS: usize = 20;
/// Maximum horizontal columns for the inline cost-per-turn vs context-size chart.
const MAX_CHART_COLS: usize = 72;
/// Fixed width of the left Y-axis label + axis separator (`"$0.18 ┤"`).
const CHART_Y_GUTTER: usize = 8;
/// Non-plot chrome rows in the autocompact chart (top rule, title, x-axis, ticks, annotation).
const CHART_CHROME_ROWS: usize = 5;
/// Maximum vertical plot rows rendered for the cost-per-turn bar chart.
const MAX_CHART_PLOT_ROWS: usize = 16;
/// Number of evenly spaced context-size ticks along the X-axis (`0`, `25%`, `50%`, `75%`, `100%`).
const CHART_X_TICKS: usize = 5;
/// Column where provider update commands start (`"  "` + 10-char name + `" "`).
const PROVIDER_CMD_INDENT: usize = 13;
/// Native provider compaction ceiling percentage of the context window.
const NATIVE_COMPACT_PCT: u64 = 92;
/// Width of the category index column on `Laptop` and `FullScreen`.
const INDEX_LIST_WIDTH: u16 = 20;
/// Blank columns between the category index list and its live preview column.
const INDEX_GUTTER_WIDTH: u16 = 6;
/// Minimum columns of the name of a setting in wide lists.
const NAME_WIDTH: usize = 22;
/// Compact columns of the name of a setting in narrow `44`-cell category tracks.
const COMPACT_NAME_WIDTH: usize = 20;
/// Width of the key column in the Help view.
const HELP_KEY_COL_WIDTH: usize = 16;

/// Local shortcuts shown under "Here" in Help.
const HERE_KEYS: &[(&str, &str)] = &[
    ("Up/Down", "Move between categories, settings, or choices"),
    ("Right / Enter", "Open category or edit focused setting"),
    ("Left / Esc", "Return to categories, cancel, or go back"),
    ("Space", "Toggle boolean/tool or open choice list"),
];

/// Global shortcuts shown under "Everywhere" in Help.
const EVERYWHERE_KEYS: &[(&str, &str)] = &[
    (
        "1-6",
        "Jump to Launch, Accounts, Sessions, Usage, Settings, Doctor",
    ),
    ("/", "Open Menu and search"),
    ("?", "Close this help"),
    ("q / Ctrl+C", "Quit"),
];

/// Everything one frame of the settings screen is drawn from.
pub(in crate::tui) struct SettingsFrame<'a> {
    pub(in crate::tui) state: &'a SettingsState,
    pub(in crate::tui) theme: &'a Theme,
}

#[derive(Clone, Copy)]
struct RowContext {
    selected: bool,
    active: bool,
    inactive: bool,
    list_width: usize,
    name_width: usize,
}

impl SettingsFrame<'_> {
    pub(in crate::tui) fn render(&self, frame: &mut Frame<'_>, area: Rect) {
        match &self.state.overlay {
            SettingsOverlay::Help => {
                self.render_help(frame, area);
                return;
            }
            SettingsOverlay::PrivacyInfo => {
                if let Some(preferences) = &self.state.preferences {
                    self.render_privacy_info(frame, area, preferences);
                    return;
                }
            }
            SettingsOverlay::ChoiceList(list) => {
                if let Some(preferences) = &self.state.preferences {
                    self.render_choice_list(frame, area, list, preferences);
                    return;
                }
            }
            _ => {}
        }

        if self.state.pane == SettingsPane::Categories {
            self.render_index(frame, area);
        } else {
            self.render_category(frame, area);
        }
    }

    fn shell_status<'a>(
        &'a self,
        preferences: Option<&'a Preferences>,
    ) -> Option<(String, ThemeRole)> {
        if let Some(text) = &self.state.notice {
            return Some((text.clone(), ThemeRole::Attention));
        }
        if let Some(prefs) = preferences
            && prefs.older_accounts > 0
        {
            let accounts = match prefs.older_accounts {
                1 => "1 account shares".to_owned(),
                n => format!("{n} accounts share"),
            };
            return Some((
                format!("! {accounts} as when added: see 6 Doctor"),
                ThemeRole::Attention,
            ));
        }
        None
    }

    fn override_footer(&self) -> Option<&'static [(&'static str, &'static str)]> {
        match &self.state.overlay {
            SettingsOverlay::ChoiceList(_) => {
                Some(&[("Up/Down", "Choose"), ("Enter", "Save"), ("Esc", "Cancel")])
            }
            SettingsOverlay::CalibrationInline(_) => Some(&[
                ("Up/Down", "Scroll"),
                ("Tab", "Save/Discard"),
                ("Enter", "Confirm"),
                ("Esc", "Discard"),
            ]),
            SettingsOverlay::UpdateConfirm(_) => Some(&[
                ("Up/Down", "Scroll"),
                ("Tab", "Choose"),
                ("Enter", "Confirm"),
                ("Esc", "Cancel"),
            ]),
            SettingsOverlay::ToolInput { .. } => Some(&[("Enter", "Add"), ("Esc", "Cancel")]),
            _ => None,
        }
    }

    fn render_index(&self, frame: &mut Frame<'_>, area: Rect) {
        let prefs = self.state.preferences.as_ref();
        let status_owned = self.shell_status(prefs);
        let status = status_owned.as_ref().map(|(text, role)| ShellStatus {
            text: text.as_str(),
            role: *role,
        });
        let category_count = Tab::ALL.len() + 1;
        let preview_count = if self.state.doctor_selected {
            0
        } else {
            self.state.tab.lines(prefs).len()
        };
        let content_rows =
            u16::try_from(category_count.max(preview_count) * 2 - 1).unwrap_or(u16::MAX);
        let spec = ResponsiveShellSpec {
            title: "Toly / Settings",
            title_right: None,
            context: "Global preferences",
            selected_action: Some("Open"),
            hints: ShellHints {
                esc_label: Some("Back"),
                menu: true,
                help: true,
                secondary: &[],
                override_mode: self.override_footer(),
            },
            status,
            tracks: BodyTracks::SingleColumn,
            bands: SpanningBands::default(),
            footer: FooterBehavior::Responsive { content_rows },
        };
        let Some(regions) = render_responsive_shell(frame, area, &spec, self.theme) else {
            return;
        };

        let wide = area.width >= TWO_TRACK_MIN_WIDTH;
        if wide {
            let [list_rect, _, preview_rect] = Layout::horizontal([
                Constraint::Length(INDEX_LIST_WIDTH),
                Constraint::Length(INDEX_GUTTER_WIDTH),
                Constraint::Fill(1),
            ])
            .areas(regions.primary);
            self.render_index_categories(frame, list_rect);
            if !self.state.doctor_selected
                && let Some(preferences) = prefs
            {
                self.render_index_preview(frame, preview_rect, preferences);
            }
        } else {
            self.render_index_categories(frame, regions.primary);
        }
    }

    fn render_index_categories(&self, frame: &mut Frame<'_>, area: Rect) {
        let names: Vec<&str> = Tab::ALL
            .into_iter()
            .map(Tab::name)
            .chain(std::iter::once("Doctor"))
            .collect();
        let selected_idx = self.state.index_cursor();
        let width = usize::from(area.width);
        let gapped = names.len().saturating_mul(2).saturating_sub(1) <= usize::from(area.height);
        let mut rendered: Vec<(Line<'static>, usize)> = Vec::new();
        let mut selected_row = 0usize;
        for (idx, name) in names.iter().enumerate() {
            if idx > 0 && gapped {
                rendered.push((Line::raw(""), 1));
            }
            let active = idx == selected_idx;
            if active {
                selected_row = rendered.len();
            }
            let prefix = action_prefix(active);
            let label = fit_cells(name, width.saturating_sub(display_width(prefix)));
            let style = if active {
                self.theme.selected()
            } else {
                self.theme.ink()
            };
            rendered.push((Line::styled(format!("{prefix}{label}"), style), 1));
        }
        let visible = visible_window(rendered, selected_row, usize::from(area.height), self.theme);
        frame.render_widget(Paragraph::new(visible), area);
    }

    fn render_index_preview(&self, frame: &mut Frame<'_>, area: Rect, preferences: &Preferences) {
        let items = self.state.tab.lines(Some(preferences));
        let width = usize::from(area.width);
        let max_rows = usize::from(area.height);
        let gapped = items.len().saturating_mul(2).saturating_sub(1) <= max_rows;
        let val_col = 30.min(width / 2);
        let mut lines: Vec<Line<'static>> = Vec::new();
        for (idx, setting) in items.into_iter().enumerate() {
            if lines.len() >= max_rows {
                break;
            }
            if idx > 0 && gapped {
                lines.push(Line::raw(""));
                if lines.len() >= max_rows {
                    break;
                }
            }
            let name = setting.name(Some(preferences));
            if name.is_empty() {
                continue;
            }
            let value = self.index_setting_value(setting, preferences);
            let label = fit_cells(&name, val_col.saturating_sub(1));
            let pad = val_col.saturating_sub(display_width(&label));
            let val_fit = fit_cells(&value, width.saturating_sub(val_col));
            lines.push(Line::from(vec![
                Span::styled(label, self.theme.ink()),
                Span::raw(" ".repeat(pad)),
                Span::styled(val_fit, self.theme.role(ThemeRole::Supporting)),
            ]));
        }
        frame.render_widget(Paragraph::new(lines), area);
    }

    fn index_setting_value(&self, setting: Setting, preferences: &Preferences) -> String {
        match setting {
            Setting::ModelReset => "reset".to_owned(),
            _ if setting.is_boolean() => {
                if setting.bool_value(preferences) == Some(true) {
                    "on".to_owned()
                } else {
                    "off".to_owned()
                }
            }
            _ => self.state.setting_value(setting, preferences),
        }
    }

    fn render_category(&self, frame: &mut Frame<'_>, area: Rect) {
        let prefs = self.state.preferences.as_ref();
        let status_owned = self.shell_status(prefs);
        let status = status_owned.as_ref().map(|(text, role)| ShellStatus {
            text: text.as_str(),
            role: *role,
        });
        let content_rows = prefs.map_or(1, |p| self.category_content_rows(p));
        let tracks = BodyTracks::TwoTracks(TrackOrder::NarrowerFirst);
        let spec = ResponsiveShellSpec {
            title: "Toly / Settings",
            title_right: None,
            context: self.state.tab.name(),
            selected_action: Some(self.state.selected_action()),
            hints: ShellHints {
                esc_label: Some("Back"),
                menu: true,
                help: true,
                secondary: &[],
                override_mode: self.override_footer(),
            },
            status,
            tracks,
            bands: SpanningBands::default(),
            footer: FooterBehavior::Responsive { content_rows },
        };
        let Some(regions) = render_responsive_shell(frame, area, &spec, self.theme) else {
            return;
        };
        let Some(preferences) = prefs else {
            return;
        };
        self.render_category_body(frame, regions, preferences);
    }

    fn category_content_rows(&self, preferences: &Preferences) -> u16 {
        let count = self.state.visible_settings().len();
        let left_rows = if self.state.tab == Tab::Tools {
            count.saturating_mul(2).saturating_add(4)
        } else if count == 0 {
            1
        } else {
            count * 2 - 1
        };
        let right_rows = match self.state.tab {
            Tab::Autocompact => {
                let has_chart = preferences
                    .calibration_reports
                    .iter()
                    .any(|r| r.metrics.clean_sessions >= MIN_CALIBRATION_SESSIONS);
                if has_chart { 18 } else { 14 }
            }
            Tab::Statusline => 7,
            Tab::Tools => self.state.tools.servers.len() + self.state.tools.skills.len() + 10,
            _ => 8,
        };
        let mut total = left_rows.max(right_rows);
        if self.state.tab == Tab::Updates {
            total = total.max(count * 2 + self.state.maintenance.providers.len() + 6);
        }
        u16::try_from(total).unwrap_or(u16::MAX)
    }

    fn render_category_body(
        &self,
        frame: &mut Frame<'_>,
        regions: ShellRegions,
        preferences: &Preferences,
    ) {
        if regions.preview.is_none() {
            match &self.state.overlay {
                SettingsOverlay::CalibrationInline(inline) => {
                    self.render_inline_calibration_diff(
                        frame,
                        regions.primary,
                        preferences,
                        inline,
                    );
                    return;
                }
                SettingsOverlay::UpdateConfirm(modal) => {
                    self.render_update_confirm(frame, regions.primary, modal, false);
                    return;
                }
                _ => {}
            }
        }
        let show_compact_lower = regions.preview.is_none()
            && self.state.tab == Tab::Autocompact
            && regions.primary.height >= MIN_AUTOCOMPACT_LOWER_HEIGHT;
        let (list_area, lower_area) = if show_compact_lower {
            let [top, low] = Layout::vertical([Constraint::Length(7), Constraint::Min(5)])
                .areas(regions.primary);
            (top, Some(low))
        } else {
            (regions.primary, None)
        };

        let lines = self.setting_lines(
            preferences,
            usize::from(list_area.height),
            usize::from(list_area.width),
        );
        let clipped: Vec<Line<'static>> = lines
            .into_iter()
            .map(|line| clip_line_cells(&line, usize::from(list_area.width)))
            .collect();
        frame.render_widget(Paragraph::new(clipped), list_area);

        if let Some(low) = lower_area {
            self.render_autocompact_chart(frame, low, preferences, true);
        }

        if let Some(preview) = regions.preview {
            self.render_category_supporting(frame, preview, preferences);
        }
    }

    fn render_category_supporting(
        &self,
        frame: &mut Frame<'_>,
        area: Rect,
        preferences: &Preferences,
    ) {
        if area.height == 0 || area.width == 0 {
            return;
        }
        let selected = self.state.visible_settings().get(self.state.line).copied();
        let hint_text = selected.map_or("", |s| s.hint(Some(preferences)));
        let width = usize::from(area.width);

        if self.state.tab == Tab::Autocompact {
            if let SettingsOverlay::CalibrationInline(inline) = &self.state.overlay {
                self.render_inline_calibration_diff(frame, area, preferences, inline);
                return;
            }
            let heading = self.section_heading("Calibration curve", width);
            let hint_lines: Vec<Line<'static>> = if hint_text.is_empty() {
                Vec::new()
            } else {
                wrap_prose(hint_text, width)
                    .into_iter()
                    .map(|part| Line::styled(part, self.theme.muted()))
                    .collect()
            };
            let hint_h = u16::try_from(hint_lines.len()).unwrap_or(0).min(3);
            let [hdr, _, chart_area, hint_area] = Layout::vertical([
                Constraint::Length(1),
                Constraint::Length(1),
                Constraint::Min(0),
                Constraint::Length(hint_h),
            ])
            .areas(area);
            frame.render_widget(Paragraph::new(heading), hdr);
            self.render_autocompact_chart(frame, chart_area, preferences, false);
            if hint_h > 0 {
                frame.render_widget(Paragraph::new(hint_lines), hint_area);
            }
            return;
        }

        if self.state.tab == Tab::Updates
            && let SettingsOverlay::UpdateConfirm(modal) = &self.state.overlay
        {
            self.render_update_confirm(frame, area, modal, true);
            return;
        }

        self.render_scope_supporting(frame, area, preferences, selected, hint_text);
    }

    fn render_scope_supporting(
        &self,
        frame: &mut Frame<'_>,
        area: Rect,
        preferences: &Preferences,
        selected: Option<Setting>,
        hint_text: &str,
    ) {
        let width = usize::from(area.width);
        let mut lines = Vec::new();
        if self.state.tab == Tab::Tools {
            lines.push(self.section_heading("Tools matrix", width));
            lines.push(Line::raw(""));
            lines.extend(self.render_tool_matrix_lines());
            lines.push(Line::raw(""));
            lines.push(self.section_heading("Scope", width));
            lines.push(Line::raw(""));
            for part in wrap_prose(
                "Shared MCP configs and linked skill folders across home and profiles.",
                width,
            ) {
                lines.push(Line::styled(part, self.theme.role(ThemeRole::Supporting)));
            }
        } else if self.state.tab == Tab::Statusline {
            lines.push(self.section_heading("Status line preview", width));
            lines.push(Line::raw(""));
            if preferences.statusline.enabled {
                let pct = if preferences.statusline.direction == StatuslineDirection::Used {
                    "13% used"
                } else {
                    "87% left"
                };
                let reset = if preferences.statusline.show_reset {
                    "  11:09"
                } else {
                    ""
                };
                lines.push(Line::styled(
                    format!("claude  {pct}{reset}"),
                    self.theme.ink(),
                ));
                lines.push(Line::raw(""));
                lines.push(Line::styled(
                    "Profile: claude-work  Scope: config.toml",
                    self.theme.role(ThemeRole::Supporting),
                ));
            } else {
                lines.push(Line::styled("Bridge disabled", self.theme.muted()));
                lines.push(Line::raw(""));
                lines.push(Line::styled(
                    "Scope: User configuration: config.toml",
                    self.theme.role(ThemeRole::Supporting),
                ));
            }
        } else {
            lines.push(self.section_heading("Scope", width));
            lines.push(Line::raw(""));
            for part in wrap_prose(self.state.tab.description(), width) {
                lines.push(Line::styled(part, self.theme.role(ThemeRole::Supporting)));
            }
            lines.push(Line::raw(""));
            for scope_line in self.scope_lines_for(selected) {
                for part in wrap_prose(&scope_line, width) {
                    lines.push(Line::styled(part, self.theme.role(ThemeRole::Supporting)));
                }
            }
        }

        if let Some(setting) = selected
            && let Some(reason) = self.state.disabled_reason(setting, preferences)
        {
            lines.push(Line::raw(""));
            for part in wrap_prose(&reason, width) {
                lines.push(Line::styled(part, self.theme.warn()));
            }
        }

        if !hint_text.is_empty() {
            lines.push(Line::raw(""));
            for part in wrap_prose(hint_text, width) {
                lines.push(Line::styled(part, self.theme.muted()));
            }
        }
        let clipped: Vec<Line<'static>> = lines
            .into_iter()
            .take(usize::from(area.height))
            .map(|l| clip_line_cells(&l, width))
            .collect();
        frame.render_widget(Paragraph::new(clipped), area);
    }

    fn scope_lines_for(&self, selected: Option<Setting>) -> Vec<String> {
        match selected {
            Some(Setting::UpdatesActionsRow) => vec![
                format!(
                    "Scope: replaces the installed toly binary ({}) — config.toml and accounts stay untouched.",
                    match &self.state.maintenance.release {
                        ReleaseStatus::Available(tag) => format!("target {tag}"),
                        ReleaseStatus::UpToDate => "up to date".to_owned(),
                        ReleaseStatus::Checking => "checking".to_owned(),
                        ReleaseStatus::Failed(_) => "check failed".to_owned(),
                        ReleaseStatus::Idle => "release binary".to_owned(),
                    }
                ),
                format!(
                    "Channel: {}",
                    self.state
                        .preferences
                        .as_ref()
                        .map_or_else(|| "stable".to_owned(), |p| p.update_channel.to_string())
                ),
            ],
            Some(Setting::ProviderUpdatesRow) => {
                let mut out = vec![
                    "Scope: host provider CLI binaries discovered on PATH; user accounts and config.toml stay untouched.".to_owned(),
                ];
                for target in &self.state.maintenance.providers {
                    let action = target
                        .command_preview()
                        .unwrap_or_else(|| "package manager / manual".to_owned());
                    out.push(format!("{}: {action}", target.provider));
                }
                out
            }
            Some(Setting::BackgroundInstallTimer | Setting::BackgroundEnableTimer) => vec![
                "Scope: systemd user timer units on this machine (not config.toml).".to_owned(),
            ],
            Some(Setting::BackgroundInstallShell | Setting::BackgroundInstallCompletion) => vec![
                "Scope: user shell configuration and completion scripts on this machine."
                    .to_owned(),
            ],
            _ => vec!["User configuration: config.toml".to_owned()],
        }
    }

    fn render_choice_list(
        &self,
        frame: &mut Frame<'_>,
        area: Rect,
        list: &ChoiceListState,
        preferences: &Preferences,
    ) {
        let setting_label = self.state.row_label(list.setting, Some(preferences));
        let context = format!("{} / {setting_label}", self.state.tab.name());
        let rows_needed =
            u16::try_from(list.choices.len().saturating_mul(2).max(1)).unwrap_or(u16::MAX);
        let status_owned = self.shell_status(Some(preferences));
        let status = status_owned.as_ref().map(|(text, role)| ShellStatus {
            text: text.as_str(),
            role: *role,
        });
        let spec = ResponsiveShellSpec {
            title: "Toly / Settings",
            title_right: None,
            context: &context,
            selected_action: Some("Save"),
            hints: ShellHints {
                esc_label: Some("Cancel"),
                menu: true,
                help: true,
                secondary: &[],
                override_mode: self.override_footer(),
            },
            status,
            tracks: BodyTracks::TwoTracks(TrackOrder::NarrowerFirst),
            bands: SpanningBands::default(),
            footer: FooterBehavior::Responsive {
                content_rows: rows_needed,
            },
        };
        let Some(regions) = render_responsive_shell(frame, area, &spec, self.theme) else {
            return;
        };
        let list_width = usize::from(regions.primary.width);
        let gapped = list.choices.len().saturating_mul(2) <= usize::from(regions.primary.height);
        let mut rendered: Vec<(Line<'static>, usize)> = Vec::new();
        let mut selected_row = 0usize;
        for (idx, (label, _, in_force)) in list.choices.iter().enumerate() {
            if idx > 0 && gapped {
                rendered.push((Line::raw(""), 1));
            }
            let focused = idx == list.cursor;
            if focused {
                selected_row = rendered.len();
            }
            let marker = action_prefix(focused);
            let bullet = if *in_force { "●" } else { "○" };
            let suffix = if *in_force { "  (current)" } else { "" };
            let text = fit_cells(&format!("{marker}{bullet} {label}{suffix}"), list_width);
            let style = if focused {
                self.theme.selected()
            } else {
                self.theme.ink()
            };
            rendered.push((Line::styled(text, style), 1));
        }
        let visible = visible_window(
            rendered,
            selected_row,
            usize::from(regions.primary.height),
            self.theme,
        );
        frame.render_widget(Paragraph::new(visible), regions.primary);

        if let Some(preview) = regions.preview {
            let hint_text = list.setting.hint(Some(preferences));
            if self.state.tab == Tab::Autocompact {
                let heading = self.section_heading("Calibration curve", usize::from(preview.width));
                let [hdr, _, chart_area] = Layout::vertical([
                    Constraint::Length(1),
                    Constraint::Length(1),
                    Constraint::Min(0),
                ])
                .areas(preview);
                frame.render_widget(Paragraph::new(heading), hdr);
                self.render_autocompact_chart(frame, chart_area, preferences, false);
            } else {
                self.render_scope_supporting(
                    frame,
                    preview,
                    preferences,
                    Some(list.setting),
                    hint_text,
                );
            }
        }
    }

    fn section_heading(&self, title: &str, width: usize) -> Line<'static> {
        let title_w = display_width(title);
        let rule_len = width.saturating_sub(title_w + 2);
        let mut spans = vec![Span::styled(
            title.to_owned(),
            self.theme.heading().add_modifier(Modifier::BOLD),
        )];
        if rule_len > 1 {
            spans.push(Span::raw("  "));
            spans.push(Span::styled("─".repeat(rule_len), self.theme.line()));
        }
        Line::from(spans)
    }

    fn render_help(&self, frame: &mut Frame<'_>, area: Rect) {
        let width = usize::from(area.width.saturating_sub(4));
        let desc_w = width.saturating_sub(2 + HELP_KEY_COL_WIDTH + 1).max(8);
        let indent = format!("{UNSELECTED_PREFIX}{}", " ".repeat(HELP_KEY_COL_WIDTH + 1));
        let mut lines: Vec<Line<'static>> = Vec::new();
        for (heading, entries) in [("Here", HERE_KEYS), ("Everywhere", EVERYWHERE_KEYS)] {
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
                for (idx, chunk) in wrap_prose(desc, desc_w).into_iter().enumerate() {
                    if idx == 0 {
                        let key_fit = fit_cells(key, HELP_KEY_COL_WIDTH);
                        let pad = HELP_KEY_COL_WIDTH.saturating_sub(display_width(&key_fit));
                        lines.push(Line::from(vec![
                            Span::styled(UNSELECTED_PREFIX, self.theme.role(ThemeRole::Ink)),
                            Span::styled(
                                format!("{key_fit}{}", " ".repeat(pad)),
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
            title: "Toly / Settings / Help",
            title_right: None,
            context: "Settings shortcuts",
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
        let scroll = self
            .state
            .help_scroll
            .min(lines.len().saturating_sub(height));
        let visible: Vec<Line<'static>> = lines.into_iter().skip(scroll).take(height).collect();
        frame.render_widget(Paragraph::new(visible), regions.primary);
    }

    fn render_privacy_info(&self, frame: &mut Frame<'_>, area: Rect, preferences: &Preferences) {
        let status = if preferences.telemetry_share {
            "enabled"
        } else {
            "disabled (nothing is uploaded)"
        };
        let lines = vec![
            Line::styled(
                format!("What quota telemetry sends ({status})"),
                self.theme.heading().add_modifier(Modifier::BOLD),
            ),
            Line::raw(""),
            Line::styled("Sent when enabled:", self.theme.accent()),
            Line::raw("  provider, model, CLI version, plan tier, effort, token counts,"),
            Line::raw("  quota window % drop, context band, compaction count, reported USD."),
            Line::raw(""),
            Line::styled("Never sent:", self.theme.accent()),
            Line::raw("  account IDs, session IDs, prompts, code, file paths, credentials,"),
            Line::raw("  or wall-clock times of day."),
        ];
        let content_rows = u16::try_from(lines.len()).unwrap_or(u16::MAX);
        let spec = ResponsiveShellSpec {
            title: "Toly / Settings / Privacy",
            title_right: None,
            context: "Telemetry details",
            selected_action: None,
            hints: ShellHints {
                esc_label: Some("Close"),
                menu: false,
                help: false,
                secondary: &[],
                override_mode: Some(&[("Enter", "Close"), ("Esc", "Close")]),
            },
            status: None,
            tracks: BodyTracks::SingleColumn,
            bands: SpanningBands::default(),
            footer: FooterBehavior::Responsive { content_rows },
        };
        let Some(regions) = render_responsive_shell(frame, area, &spec, self.theme) else {
            return;
        };
        frame.render_widget(
            Paragraph::new(lines).wrap(Wrap { trim: false }),
            regions.primary,
        );
    }

    fn setting_lines(
        &self,
        preferences: &Preferences,
        body_height: usize,
        list_width: usize,
    ) -> Vec<Line<'static>> {
        let settings = self.state.visible_settings();
        let items_focused = self.state.pane == SettingsPane::Items;
        let mut rendered: Vec<(Line<'static>, usize)> = Vec::new();
        let mut current_group = "";
        let mut selected_display_row = 0usize;
        let name_width = if list_width >= 60 {
            NAME_WIDTH
        } else {
            COMPACT_NAME_WIDTH
        };

        for (idx, &setting) in settings.iter().enumerate() {
            let group = setting.group();
            if group != current_group {
                let first_group = current_group.is_empty();
                current_group = group;
                self.push_group_heading(setting, group, first_group, &mut rendered);
            }
            if idx > 0
                && !matches!(
                    setting,
                    Setting::ToolServerCell { .. } | Setting::ToolSkillCell { .. }
                )
            {
                rendered.push((Line::raw(""), 1));
            }
            self.push_pre_row_info(setting, list_width, &mut rendered);
            let selected = idx == self.state.line;
            if selected {
                selected_display_row = rendered.len();
            }
            let ctx = RowContext {
                selected,
                active: selected && items_focused,
                inactive: self.state.is_setting_inactive(setting, preferences),
                list_width,
                name_width,
            };
            let line = self.render_setting_row(setting, preferences, ctx);
            rendered.push((line, 1));
            self.push_post_row_info(setting, selected, preferences, list_width, &mut rendered);
        }

        visible_window(rendered, selected_display_row, body_height, self.theme)
    }

    fn push_group_heading(
        &self,
        setting: Setting,
        group: &'static str,
        first_group: bool,
        rendered: &mut Vec<(Line<'static>, usize)>,
    ) {
        if matches!(
            setting,
            Setting::ToolServerCell { .. } | Setting::ToolSkillCell { .. }
        ) {
            if !first_group {
                rendered.push((Line::raw(""), 1));
            }
            rendered.push((Line::styled(group, self.theme.heading()), 1));
            rendered.push((Line::raw(""), 1));
        }
    }

    fn push_post_row_info(
        &self,
        setting: Setting,
        selected: bool,
        preferences: &Preferences,
        list_width: usize,
        rendered: &mut Vec<(Line<'static>, usize)>,
    ) {
        if selected && let Some(reason) = self.state.disabled_reason(setting, preferences) {
            for part in wrap_prose(&reason, list_width.saturating_sub(2).max(12)) {
                let line = Line::styled(format!("  {part}"), self.theme.warn());
                let rows = wrapped_rows(&line, list_width);
                rendered.push((line, rows));
            }
        }
        if let SettingsOverlay::ToolInput { kind, .. } = &self.state.overlay {
            let show_input = (*kind == ToolKind::Server && setting == Setting::ToolAddServer)
                || (*kind == ToolKind::Skill && setting == Setting::ToolAddSkill);
            if show_input {
                for line in self.tool_input_lines() {
                    let rows = wrapped_rows(&line, list_width);
                    rendered.push((line, rows));
                }
            }
        }
        if setting == Setting::ToolSync {
            for line in self.tool_empty_notes() {
                let rows = wrapped_rows(&line, list_width);
                rendered.push((line, rows));
            }
        }
        if setting == Setting::ProviderUpdatesRow {
            for part in wrap_prose(
                "Uninstall: CLI only — run `toly uninstall` in your shell.",
                list_width.saturating_sub(2).max(12),
            ) {
                let note = Line::styled(format!("  {part}"), self.theme.muted());
                let n_rows = wrapped_rows(&note, list_width);
                rendered.push((note, n_rows));
            }
        }
    }

    fn push_pre_row_info(
        &self,
        setting: Setting,
        list_width: usize,
        rendered: &mut Vec<(Line<'static>, usize)>,
    ) {
        let mut push = |line: Line<'static>| {
            let rows = wrapped_rows(&line, list_width);
            rendered.push((line, rows));
        };
        match setting {
            Setting::PrivacyViewSent => push(Line::styled(
                "  Numbers only: tokens, % drop, model. No ids/paths/prompts.",
                self.theme.muted(),
            )),
            Setting::UpdatesActionsRow => {
                let status = match &self.state.maintenance.release {
                    ReleaseStatus::Idle => "not checked yet".to_owned(),
                    ReleaseStatus::Checking => "checking releases...".to_owned(),
                    ReleaseStatus::UpToDate => "up to date".to_owned(),
                    ReleaseStatus::Available(tag) => format!("{tag} available"),
                    ReleaseStatus::Failed(err) => format!("check failed: {err}"),
                };
                push(Line::styled(
                    format!("  toly v{}: {status}", env!("CARGO_PKG_VERSION")),
                    self.theme.ink(),
                ));
            }
            Setting::ProviderUpdatesRow => {
                for part in wrap_prose(
                    "Scope: host binaries on PATH (config untouched).",
                    list_width.saturating_sub(2).max(12),
                ) {
                    push(Line::styled(format!("  {part}"), self.theme.supporting()));
                }
                if self.state.maintenance.providers.is_empty() {
                    push(Line::styled(
                        "  No provider CLIs discovered on PATH.",
                        self.theme.muted(),
                    ));
                } else {
                    for target in &self.state.maintenance.providers {
                        let detail = target.command_preview().unwrap_or_else(|| {
                            if target.has_builtin_updater() {
                                "built-in updater".to_owned()
                            } else {
                                "package manager / manual".to_owned()
                            }
                        });
                        for line in format_provider_command_lines(
                            target.provider.as_str(),
                            &detail,
                            list_width,
                        ) {
                            push(Line::styled(line, self.theme.muted()));
                        }
                    }
                }
            }
            Setting::BackgroundTimerInterval => {
                let status = self.state.maintenance.setup.as_ref().map_or_else(
                    || "not inspected yet".to_owned(),
                    crate::ops::setup::SetupStatus::timer_summary,
                );
                push(Line::styled(format!("  Timer: {status}"), self.theme.ink()));
            }
            Setting::BackgroundInstallShell => {
                let (wrappers, comps) = match &self.state.maintenance.setup {
                    Some(s) => (s.shell_summary(), s.completion_summary()),
                    None => (
                        "not inspected yet".to_owned(),
                        "not inspected yet".to_owned(),
                    ),
                };
                push(Line::styled(
                    format!("  Wrappers: {wrappers}  Completion: {comps}"),
                    self.theme.ink(),
                ));
            }
            _ => {}
        }
    }

    fn render_setting_row(
        &self,
        setting: Setting,
        preferences: &Preferences,
        ctx: RowContext,
    ) -> Line<'static> {
        let RowContext {
            selected, active, ..
        } = ctx;
        match setting {
            Setting::ToolAddServer => self.render_button_row("Add server…", selected, active),
            Setting::ToolAddSkill => self.render_button_row("Add skill…", selected, active),
            Setting::ToolSync => self.render_button_row("Sync profiles", selected, active),
            Setting::ToolServerCell { .. } | Setting::ToolSkillCell { .. } => {
                self.render_tool_cell_row(setting, ctx)
            }
            Setting::AutocompactActionsRow => {
                let cal_label = if preferences.calibration_reports.is_empty() {
                    "Calibrate".to_owned()
                } else {
                    format!("Calibrate ({})", preferences.calibration_reports.len())
                };
                self.render_button_row(&cal_label, selected, active)
            }
            Setting::PrivacyViewSent => {
                self.render_button_row("View what is sent", selected, active)
            }
            Setting::PrivacyViewLedger => {
                self.render_button_row("View local ledger", selected, active)
            }
            Setting::RoutingOpenRow => {
                self.render_button_row("Open Routing queues & chains", selected, active)
            }
            Setting::UpdatesActionsRow => {
                let label = match &self.state.maintenance.release {
                    ReleaseStatus::Available(tag) => format!("Install {tag}"),
                    ReleaseStatus::Checking => "Checking...".to_owned(),
                    _ => "Check now".to_owned(),
                };
                self.render_button_row(&label, selected, active)
            }
            Setting::ProviderUpdatesRow => self.render_button_row("Update all", selected, active),
            Setting::BackgroundInstallTimer => {
                let mins = self.state.maintenance.selected_timer_minutes();
                let install = format!("Install timer ({mins}m)");
                self.render_button_row(&install, selected, active)
            }
            Setting::BackgroundEnableTimer => {
                self.render_button_row("Enable timer", selected, active)
            }
            Setting::BackgroundInstallShell => {
                self.render_button_row("Install wrappers", selected, active)
            }
            Setting::BackgroundInstallCompletion => {
                self.render_button_row("Install completion", selected, active)
            }
            _ => self.render_standard_setting_row(setting, preferences, ctx),
        }
    }

    fn render_standard_setting_row(
        &self,
        setting: Setting,
        preferences: &Preferences,
        ctx: RowContext,
    ) -> Line<'static> {
        let marker = if ctx.selected {
            SELECTION_PREFIX
        } else {
            UNSELECTED_PREFIX
        };
        let name = setting.name(Some(preferences));
        let value_text = if let Some(on) = setting.bool_value(preferences) {
            if on { "● on" } else { "○ off" }.to_owned()
        } else if setting == Setting::ModelReset {
            "[ reset to defaults ]".to_owned()
        } else {
            let val = self.state.setting_value(setting, preferences);
            format!("‹ {val} ›")
        };
        let note = setting.inline_note(preferences);
        let label_fit = fit_cells(&name, ctx.name_width);
        let label_w = display_width(&label_fit);
        let max_name_col = ctx
            .list_width
            .saturating_sub(display_width(marker) + display_width(&value_text) + 1);
        let target_col = ctx.name_width.min(max_name_col).max(label_w);
        let pad_label = target_col.saturating_sub(label_w);
        let mut spans = vec![
            Span::raw(format!("{marker}{label_fit}{} ", " ".repeat(pad_label))),
            Span::raw(value_text),
        ];
        if let Some(note_text) = note {
            let cur_len: usize = spans.iter().map(|s| display_width(&s.content)).sum();
            let extra = format!("   {note_text}");
            if cur_len + display_width(&extra) <= ctx.list_width {
                spans.push(Span::styled(extra, self.theme.muted()));
            }
        }
        let text_len: usize = spans.iter().map(|s| display_width(&s.content)).sum();
        if ctx.active {
            let pad = ctx.list_width.saturating_sub(text_len);
            spans.push(Span::raw(" ".repeat(pad)));
            Line::from(spans).style(self.theme.selected())
        } else if ctx.inactive {
            Line::from(spans).style(self.theme.muted())
        } else {
            Line::from(spans)
        }
    }

    fn render_tool_cell_row(&self, setting: Setting, ctx: RowContext) -> Line<'static> {
        let Some((_, name, provider, cell)) = self.state.tool_cell_info(setting) else {
            return Line::default();
        };
        let marker = if ctx.selected {
            SELECTION_PREFIX
        } else {
            UNSELECTED_PREFIX
        };
        let label = fit_tool_cell_label(name, provider, ctx.name_width);
        let pad_label = ctx.name_width.saturating_sub(display_width(&label));
        let state_text = match cell {
            ToolCell::On => "● on",
            ToolCell::Off => "○ off",
            ToolCell::Own => "own",
        };
        let mut spans = vec![
            Span::raw(format!("{marker}{label}{} ", " ".repeat(pad_label))),
            Span::raw(state_text),
        ];
        let text_len: usize = spans.iter().map(|s| display_width(&s.content)).sum();
        if ctx.active {
            let pad = ctx.list_width.saturating_sub(text_len);
            spans.push(Span::raw(" ".repeat(pad)));
            Line::from(spans).style(self.theme.selected())
        } else if cell == ToolCell::Own {
            Line::from(spans).style(self.theme.muted())
        } else {
            Line::from(spans)
        }
    }

    /// Matrix table rendered in the Tools supporting pane alongside the single editable sequence.
    fn render_tool_matrix_lines(&self) -> Vec<Line<'static>> {
        let tools = &self.state.tools;
        if tools.providers.is_empty() {
            return vec![Line::styled(
                "No registered CLI providers yet.",
                self.theme.muted(),
            )];
        }
        if tools.servers.is_empty() && tools.skills.is_empty() {
            return vec![Line::styled(
                "No shared MCP servers or skills yet.",
                self.theme.muted(),
            )];
        }
        let focused = self.state.visible_settings().get(self.state.line).copied();
        let name_col = tools
            .servers
            .iter()
            .chain(&tools.skills)
            .map(|r| display_width(&r.name))
            .max()
            .unwrap_or(0)
            .clamp(TOOL_NAME_MIN, TOOL_NAME_MAX)
            + 2;
        let mut out = Vec::new();
        for (heading, kind, rows) in [
            ("MCP SERVERS", ToolKind::Server, &tools.servers),
            ("SKILLS", ToolKind::Skill, &tools.skills),
        ] {
            if rows.is_empty() {
                continue;
            }
            if !out.is_empty() {
                out.push(Line::raw(""));
            }
            let mut hdr_spans = vec![Span::styled(
                format!("{heading:<name_col$}"),
                self.theme.heading(),
            )];
            for provider in &tools.providers {
                hdr_spans.push(Span::styled(
                    format!(
                        "{:<w$}",
                        provider.to_string(),
                        w = Self::tool_column_width(*provider)
                    ),
                    self.theme.muted(),
                ));
            }
            out.push(Line::from(hdr_spans));
            for (item_idx, row) in rows.iter().enumerate() {
                let row_name = fit_cells(&row.name, name_col.saturating_sub(2));
                let mut spans = vec![Span::styled(
                    format!("  {row_name:<w$}", w = name_col.saturating_sub(2)),
                    self.theme.ink(),
                )];
                for (prov_idx, (provider, cell)) in
                    tools.providers.iter().zip(&row.cells).enumerate()
                {
                    let is_focused = matches!(
                        (focused, kind),
                        (Some(Setting::ToolServerCell { item, provider: p }), ToolKind::Server)
                            | (Some(Setting::ToolSkillCell { item, provider: p }), ToolKind::Skill)
                            if item == item_idx && p == prov_idx
                    );
                    let (glyph, base_style) = match cell {
                        ToolCell::On => ("●  ", self.theme.ink()),
                        ToolCell::Off => ("○  ", self.theme.ink()),
                        ToolCell::Own => ("own", self.theme.muted()),
                    };
                    let style = if is_focused {
                        self.theme.selected()
                    } else {
                        base_style
                    };
                    spans.push(Span::styled(glyph, style));
                    spans.push(Span::raw(
                        " ".repeat(Self::tool_column_width(*provider) - TOOL_CELL_WIDTH),
                    ));
                }
                out.push(Line::from(spans));
            }
        }
        out
    }

    /// Width of one CLI's column in the Tools matrix.
    fn tool_column_width(provider: toly_core::ProviderKind) -> usize {
        provider.to_string().len().max(TOOL_CELL_WIDTH) + 2
    }

    /// Input lines displayed when typing an MCP server or skill specification.
    fn tool_input_lines(&self) -> Vec<Line<'static>> {
        let SettingsOverlay::ToolInput { kind, input } = &self.state.overlay else {
            return Vec::new();
        };
        let text = input.as_str();
        let (before, after) = text
            .char_indices()
            .nth(input.cursor_chars())
            .map_or((text, ""), |(at, _)| text.split_at(at));
        vec![
            Line::from(vec![
                Span::styled(format!("  {} ", kind.command()), self.theme.muted()),
                Span::styled(before.to_owned(), self.theme.ink()),
                Span::styled("▏", self.theme.accent()),
                Span::styled(after.to_owned(), self.theme.ink()),
            ]),
            Line::styled(
                match kind {
                    ToolKind::Server => {
                        "  e.g. mem -- npx -y mem-server, docs --url https://…, --secret KEY=FILE"
                    }
                    ToolKind::Skill => {
                        "  e.g. ~/code/my-skill, https://github.com/o/skills --path skills/pdf"
                    }
                },
                self.theme.muted(),
            ),
        ]
    }

    /// Guidance shown when Tools has no accounts or no shared entries yet.
    fn tool_empty_notes(&self) -> Vec<Line<'static>> {
        let tools = &self.state.tools;
        if tools.providers.is_empty() {
            return vec![Line::styled(
                "  Add an account first: there is an entry for each CLI you have one for.",
                self.theme.muted(),
            )];
        }
        if tools.servers.is_empty() && tools.skills.is_empty() {
            return vec![Line::styled(
                "  No MCP servers in your home's files and no skills in toly's store yet.",
                self.theme.muted(),
            )];
        }
        Vec::new()
    }

    fn render_button_row(&self, label: &str, selected: bool, active: bool) -> Line<'static> {
        let marker = action_prefix(selected);
        let style = if active {
            self.theme.selected()
        } else {
            self.theme.heading().add_modifier(Modifier::BOLD)
        };
        Line::from(vec![
            Span::raw(marker),
            Span::styled(format!("[ {label} ]"), style),
        ])
    }

    /// Inline cost-per-turn vs context-size chart for the selected model in Settings -> Autocompact.
    fn render_autocompact_chart(
        &self,
        frame: &mut Frame<'_>,
        area: Rect,
        now: &Preferences,
        draw_rule: bool,
    ) {
        if area.height < 4 || area.width < 24 {
            return;
        }
        let (model_key, autocompact) = self.state.preview_autocompact(now);
        let (provider, model_opt) = super::parse_model_key(&model_key);
        let observed = now.observed_models.get(&model_key);
        let (profile, used_obs) =
            autocompact.resolve_model_profile_with_observed(provider, model_opt, observed);
        let window_k = profile.context_window / 1_000;
        let window_src = if used_obs { "from logs" } else { "default" };
        let report = now
            .calibration_reports
            .iter()
            .find(|r| r.model_key == model_key);
        let mut lines = if draw_rule {
            vec![Line::styled(
                "─".repeat(usize::from(area.width)),
                self.theme.line(),
            )]
        } else {
            Vec::new()
        };
        let clean = report.map_or(0, |r| r.metrics.clean_sessions);
        let Some(report) = report.filter(|_| clean >= MIN_CALIBRATION_SESSIONS) else {
            let missing = MIN_CALIBRATION_SESSIONS.saturating_sub(clean);
            let plural = if missing == 1 { "" } else { "s" };
            lines.push(Line::styled(
                format!("COST PER TURN ({model_key})"),
                self.theme.heading(),
            ));
            lines.push(Line::styled(
                format!(
                    "{window_k}k window ({window_src}), Need {missing} more clean session{plural} to calibrate ({clean}/{MIN_CALIBRATION_SESSIONS})."
                ),
                self.theme.muted(),
            ));
            frame.render_widget(Paragraph::new(lines).wrap(Wrap { trim: true }), area);
            return;
        };
        lines.extend(self.cost_curve_lines(
            report,
            usize::from(area.width),
            usize::from(area.height),
        ));
        frame.render_widget(Paragraph::new(lines), area);
    }

    fn cost_curve_lines(
        &self,
        report: &ModelCalibrationReport,
        width: usize,
        height: usize,
    ) -> Vec<Line<'static>> {
        let floor = report.metrics.effective_floor_tokens.max(1_000);
        let growth_k = report.metrics.growth_per_turn_median.max(500.0) / 1_000.0;
        let window = report
            .metrics
            .observed_context_window
            .unwrap_or(report.base_profile.context_window)
            .max(floor.saturating_add(10_000));
        let (trigger, is_adaptive) = match report.recommendation {
            CalibrationRecommendation::Adaptive {
                warm_trigger_tokens,
                ..
            } => (warm_trigger_tokens.clamp(floor, window), true),
            CalibrationRecommendation::KeepNative { .. } => {
                let native = window.saturating_mul(NATIVE_COMPACT_PCT) / 100;
                (native.clamp(floor, window), false)
            }
        };
        let plot_rows = height
            .saturating_sub(CHART_CHROME_ROWS)
            .clamp(1, MAX_CHART_PLOT_ROWS);
        let cols = width
            .saturating_sub(CHART_Y_GUTTER + 1)
            .clamp(MIN_CHART_COLS, MAX_CHART_COLS);
        let (costs, max_cost, usd_mode) = sample_cost_curve(report, floor, window, growth_k, cols);
        let trigger_col = token_to_col(trigger, window, cols);
        let unit = if usd_mode { "$/turn" } else { "eq tok/turn" };

        let title = if width >= 78 {
            format!(
                "COST PER TURN ({unit}): {}  (floor {}k, growth {:.1}k/turn)",
                report.model_key,
                floor / 1_000,
                growth_k,
            )
        } else {
            format!(
                "COST/TURN ({unit}): {} ({}k+{:.1}k/t)",
                report.model_key,
                floor / 1_000,
                growth_k,
            )
        };
        let mut lines = vec![Line::styled(title, self.theme.heading())];
        lines.extend(self.chart_plot_rows(&costs, max_cost, usd_mode, plot_rows, trigger_col));
        lines.push(self.chart_x_axis_line(cols));
        lines.push(Line::styled(
            chart_x_tick_labels(window / 1_000, cols),
            self.theme.muted(),
        ));
        lines.push(self.chart_annotation_line(report, trigger, trigger_col, is_adaptive, width));
        lines
    }

    fn chart_plot_rows(
        &self,
        costs: &[f64],
        max_cost: f64,
        usd_mode: bool,
        plot_rows: usize,
        trigger_col: usize,
    ) -> Vec<Line<'static>> {
        let total_eighths = f64::from(u32::try_from(plot_rows * 8).unwrap_or(8));
        let mid_row = (plot_rows >= 4).then_some(plot_rows / 2);
        let mut rows = Vec::with_capacity(plot_rows);
        for row_from_bottom in (0..plot_rows).rev() {
            let y_label = if row_from_bottom == plot_rows - 1 {
                format_y_tick(max_cost, usd_mode)
            } else if mid_row == Some(row_from_bottom) {
                format_y_tick(max_cost / 2.0, usd_mode)
            } else if row_from_bottom == 0 {
                format_y_tick(0.0, usd_mode)
            } else {
                String::new()
            };
            let mut spans = vec![Span::styled(format!("{y_label:>6} ┤"), self.theme.muted())];
            let base_eighths = row_from_bottom * 8;
            for (i, &c) in costs.iter().enumerate() {
                let scaled = if c <= 0.0 || max_cost <= 0.0 {
                    0usize
                } else {
                    let ratio = (c / max_cost).clamp(0.0, 1.0) * total_eighths;
                    (0..=(plot_rows * 8))
                        .take_while(|&step| {
                            f64::from(u32::try_from(step).unwrap_or(u32::MAX)) <= ratio + 0.5
                        })
                        .last()
                        .unwrap_or(0)
                };
                let fill = scaled.saturating_sub(base_eighths).min(8);
                let (glyph, style) = if fill == 0 {
                    if i == trigger_col {
                        ("┆", self.theme.accent())
                    } else {
                        (" ", self.theme.muted())
                    }
                } else {
                    let bar_style = match i.cmp(&trigger_col) {
                        std::cmp::Ordering::Equal => {
                            self.theme.accent().add_modifier(Modifier::BOLD)
                        }
                        std::cmp::Ordering::Greater => self.theme.warn(),
                        std::cmp::Ordering::Less => self.theme.leaf(),
                    };
                    (UP_EIGHTHS[fill - 1], bar_style)
                };
                spans.push(Span::styled(glyph, style));
            }
            rows.push(Line::from(spans));
        }
        rows
    }

    fn chart_x_axis_line(&self, cols: usize) -> Line<'static> {
        let mut axis = vec!['─'; cols];
        for tick in 1..CHART_X_TICKS {
            let pos = tick * cols.saturating_sub(1) / (CHART_X_TICKS - 1);
            if pos < cols {
                axis[pos] = '┴';
            }
        }
        let bar: String = axis.into_iter().collect();
        Line::styled(format!("       └{bar}"), self.theme.muted())
    }

    fn chart_annotation_line(
        &self,
        report: &ModelCalibrationReport,
        trigger: u64,
        trigger_col: usize,
        is_adaptive: bool,
        width: usize,
    ) -> Line<'static> {
        let trigger_k = trigger / 1_000;
        let text = if is_adaptive {
            let savings = report.replay.savings_pct.max(0.0);
            format!("compact here ▲ ~{trigger_k}k, saves ~{savings:.0}%")
        } else if let CalibrationRecommendation::KeepNative { reason } = report.recommendation {
            format!(
                "native ▲ ~{trigger_k}k, native optimal ({})",
                reason.short_label()
            )
        } else {
            format!("compact here ▲ ~{trigger_k}k")
        };
        let marker_offset = text.chars().take_while(|&c| c != '▲').count();
        let target_col = CHART_Y_GUTTER + trigger_col;
        let max_pad = width.saturating_sub(text.chars().count());
        let pad = target_col.saturating_sub(marker_offset).min(max_pad);
        let style = if is_adaptive {
            self.theme.accent().add_modifier(Modifier::BOLD)
        } else {
            self.theme.muted()
        };
        Line::from(vec![Span::raw(" ".repeat(pad)), Span::styled(text, style)])
    }

    /// Inline before → after calibration diff rendered inside Autocompact (no modal).
    fn render_inline_calibration_diff(
        &self,
        frame: &mut Frame<'_>,
        area: Rect,
        now: &Preferences,
        inline: &CalibrationPreviewState,
    ) {
        if area.height < 4 || area.width < 24 {
            return;
        }
        let consequences = now.preview_calibration();
        let outcome = consequences.outcome;
        let title_str = format!("CALIBRATE ({}) ", outcome.preset);
        let summary_str = format!(
            "{} adaptive, {} native, {} cleared, {} manual kept",
            outcome.adaptive_models_applied,
            outcome.native_models_kept,
            outcome.stale_overrides_cleared,
            outcome.manual_overrides_preserved,
        );
        let area_w = usize::from(area.width);
        let mut hdr_lines = Vec::new();
        if display_width(&title_str) + display_width(&summary_str) <= area_w {
            hdr_lines.push(Line::from(vec![
                Span::styled(title_str, self.theme.heading()),
                Span::styled(summary_str, self.theme.muted()),
            ]));
        } else {
            hdr_lines.push(Line::styled(title_str, self.theme.heading()));
            hdr_lines.push(Line::styled(summary_str, self.theme.muted()));
        }
        let hdr_rows = u16::try_from(wrapped_line_count(&hdr_lines, area.width))
            .unwrap_or(1)
            .max(1);
        let [rule, header, diff_area, action_area] = Layout::vertical([
            Constraint::Length(1),
            Constraint::Length(hdr_rows),
            Constraint::Min(1),
            Constraint::Length(1),
        ])
        .areas(area);
        frame.render_widget(
            Block::default()
                .borders(Borders::TOP)
                .border_style(self.theme.line()),
            rule,
        );
        frame.render_widget(Paragraph::new(hdr_lines).wrap(Wrap { trim: false }), header);

        let rows = self.calibration_diff_rows(&consequences.rows, usize::from(diff_area.width));
        let total = wrapped_line_count(&rows, diff_area.width);
        let max_scroll = total.saturating_sub(usize::from(diff_area.height));
        self.state.calibration_max_scroll.set(Some(max_scroll));
        let scroll = u16::try_from(inline.scroll.min(max_scroll)).unwrap_or(u16::MAX);
        frame.render_widget(
            Paragraph::new(rows)
                .wrap(Wrap { trim: false })
                .scroll((scroll, 0)),
            diff_area,
        );

        let discard_span = if inline.confirm {
            Span::styled("[ Discard ]", self.theme.muted())
        } else {
            Span::styled(
                "[ ▸ Discard ]",
                self.theme.selected().add_modifier(Modifier::BOLD),
            )
        };
        let save_span = if inline.confirm {
            Span::styled(
                "[ ▸ Save ]",
                self.theme.selected().add_modifier(Modifier::BOLD),
            )
        } else {
            Span::styled("[ Save ]", self.theme.heading())
        };
        frame.render_widget(
            Paragraph::new(Line::from(vec![
                Span::raw("  "),
                discard_span,
                Span::raw("   "),
                save_span,
            ])),
            action_area,
        );
    }

    /// Scrollable release update review with Cancel initially selected.
    fn render_update_confirm(
        &self,
        frame: &mut Frame<'_>,
        area: Rect,
        modal: &UpdateConfirmState,
        draw_rule: bool,
    ) {
        if area.height < 4 || area.width < 24 {
            return;
        }
        let width = usize::from(area.width);
        let mut hdr_lines = vec![self.section_heading(&format!("Update to {}?", modal.tag), width)];
        if !draw_rule {
            hdr_lines = vec![Line::styled(
                format!("Update to {}?", modal.tag),
                self.theme.heading(),
            )];
        }
        let hdr_rows = u16::try_from(hdr_lines.len()).unwrap_or(1);
        let [header, body_area, action_area] = Layout::vertical([
            Constraint::Length(hdr_rows),
            Constraint::Min(1),
            Constraint::Length(1),
        ])
        .areas(area);
        frame.render_widget(Paragraph::new(hdr_lines), header);

        let channel = self
            .state
            .preferences
            .as_ref()
            .map_or_else(|| "stable".to_owned(), |p| p.update_channel.to_string());
        let details = vec![
            Line::styled(
                format!("Current: toly v{}", env!("CARGO_PKG_VERSION")),
                self.theme.ink(),
            ),
            Line::styled(format!("Target:  {}", modal.tag), self.theme.accent()),
            Line::styled(format!("Channel: {channel}"), self.theme.muted()),
            Line::raw(""),
            Line::styled(
                "Scope: replaces the installed toly binary on this machine.",
                self.theme.supporting(),
            ),
            Line::styled(
                "Accounts, sessions, and config.toml are not modified.",
                self.theme.muted(),
            ),
            Line::styled(
                "Uninstall remains CLI only: run `toly uninstall` in your shell.",
                self.theme.muted(),
            ),
        ];
        let total = wrapped_line_count(&details, body_area.width);
        let max_scroll = total.saturating_sub(usize::from(body_area.height));
        self.state.update_max_scroll.set(Some(max_scroll));
        let scroll = u16::try_from(modal.scroll.min(max_scroll)).unwrap_or(u16::MAX);
        frame.render_widget(
            Paragraph::new(details)
                .wrap(Wrap { trim: false })
                .scroll((scroll, 0)),
            body_area,
        );

        let cancel_span = if modal.confirm {
            Span::styled("[ Cancel ]", self.theme.muted())
        } else {
            Span::styled(
                "[ ▸ Cancel ]",
                self.theme.selected().add_modifier(Modifier::BOLD),
            )
        };
        let install_span = if modal.confirm {
            Span::styled(
                format!("[ ▸ Install {} ]", modal.tag),
                self.theme.selected().add_modifier(Modifier::BOLD),
            )
        } else {
            Span::styled(format!("[ Install {} ]", modal.tag), self.theme.accent())
        };
        frame.render_widget(
            Paragraph::new(Line::from(vec![
                Span::raw("  "),
                cancel_span,
                Span::raw("   "),
                install_span,
            ])),
            action_area,
        );
    }

    fn calibration_diff_rows(
        &self,
        consequence_rows: &[CalibrationChangeRow],
        diff_w: usize,
    ) -> Vec<Line<'static>> {
        if consequence_rows.is_empty() {
            return vec![Line::styled(
                "No session logs calibrated yet; saving records preset and timestamp only.",
                self.theme.muted(),
            )];
        }
        let mut rows = Vec::new();
        for row in consequence_rows {
            let style = if row.preserved_manual {
                self.theme.muted()
            } else {
                self.theme.ink()
            };
            let summary_text = row.summary.replace("->", "→");
            let key_cell = format!("  {}  ", row.model_key);
            if display_width(&key_cell) + display_width(&summary_text) <= diff_w {
                rows.push(Line::from(vec![
                    Span::styled(key_cell, self.theme.heading()),
                    Span::styled(summary_text, style),
                ]));
            } else {
                rows.push(Line::styled(
                    format!("  {}", row.model_key),
                    self.theme.heading(),
                ));
                rows.push(Line::styled(format!("    {summary_text}"), style));
            }
            if !row.impact.is_empty() {
                rows.push(Line::styled(
                    format!("    {}", row.impact),
                    self.theme.muted(),
                ));
            }
        }
        rows
    }
}

/// Fits `<name> (<provider>)` inside `width` while keeping the provider name readable.
fn fit_tool_cell_label(name: &str, provider: toly_core::ProviderKind, width: usize) -> String {
    let suffix = format!(" ({provider})");
    let suffix_w = display_width(&suffix);
    if display_width(name) + suffix_w <= width {
        return format!("{name}{suffix}");
    }
    let name_budget = width.saturating_sub(suffix_w).max(1);
    format!("{}{suffix}", fit_cells(name, name_budget))
}

/// Maps a context token value in `[0, window]` onto a chart column in `0..cols`.
fn token_to_col(tokens: u64, window: u64, cols: usize) -> usize {
    let num = u128::from(tokens.min(window)) * u128::try_from(cols.saturating_sub(1)).unwrap_or(0);
    let den = u128::from(window.max(1));
    usize::try_from((num + den / 2) / den)
        .unwrap_or(cols.saturating_sub(1))
        .min(cols.saturating_sub(1))
}

/// Formats one Y-axis tick label (`$0.18` / `$0.013` when USD pricing is known, else `24k`).
fn format_y_tick(val: f64, usd_mode: bool) -> String {
    if usd_mode {
        if val >= 1.0 {
            format!("${val:.1}")
        } else if val > 0.0 && val < 0.05 {
            format!("${val:.3}")
        } else {
            format!("${val:.2}")
        }
    } else if val < 0.5 {
        "0".to_owned()
    } else {
        format!("{val:.0}k")
    }
}

/// Places evenly spaced X-axis tick labels (`0`, `50k`, `100k`, `150k`, `200k`) without collisions.
/// Wraps a provider update command on spaces with hanging indentation aligned to the command column.
fn format_provider_command_lines(provider: &str, detail: &str, width: usize) -> Vec<String> {
    let prefix = format!("  {provider:<10} ");
    let avail = width.saturating_sub(PROVIDER_CMD_INDENT);
    if avail == 0 || detail.chars().count() <= avail {
        return vec![format!("{prefix}{detail}")];
    }
    let indent = " ".repeat(PROVIDER_CMD_INDENT);
    let mut lines = Vec::new();
    let mut current = String::new();
    for word in detail.split_whitespace() {
        let needed = if current.is_empty() {
            word.chars().count()
        } else {
            current.chars().count() + 1 + word.chars().count()
        };
        if !current.is_empty() && needed > avail {
            lines.push(std::mem::replace(&mut current, word.to_owned()));
        } else {
            if !current.is_empty() {
                current.push(' ');
            }
            current.push_str(word);
        }
    }
    if !current.is_empty() {
        lines.push(current);
    }
    lines
        .into_iter()
        .enumerate()
        .map(|(idx, part)| {
            let lead = if idx == 0 {
                prefix.as_str()
            } else {
                indent.as_str()
            };
            format!("{lead}{part}")
        })
        .collect()
}

fn chart_x_tick_labels(window_k: u64, cols: usize) -> String {
    let total = CHART_Y_GUTTER + cols;
    let mut buf = vec![' '; total];
    for tick in 0..CHART_X_TICKS {
        let val_k = (window_k * u64::try_from(tick).unwrap_or(0))
            / u64::try_from(CHART_X_TICKS - 1).unwrap_or(1);
        let label = if val_k == 0 {
            "0".to_owned()
        } else {
            format!("{val_k}k")
        };
        let label_len = label.len();
        let col = tick * cols.saturating_sub(1) / (CHART_X_TICKS - 1);
        let start = if tick == 0 {
            CHART_Y_GUTTER
        } else if tick == CHART_X_TICKS - 1 {
            total.saturating_sub(label_len)
        } else {
            (CHART_Y_GUTTER + col)
                .saturating_sub(label_len / 2)
                .min(total.saturating_sub(label_len))
        };
        let left_clear = start == 0 || buf[start - 1] == ' ';
        let span_clear = buf[start..(start + label_len).min(total)]
            .iter()
            .all(|&c| c == ' ');
        if left_clear && span_clear {
            for (offset, ch) in label.chars().enumerate() {
                if start + offset < total {
                    buf[start + offset] = ch;
                }
            }
        }
    }
    let line: String = buf.into_iter().collect();
    line.trim_end().to_owned()
}

/// Computes per-column cost-per-turn samples across `[0, window]` and returns `(costs, max, usd)`.
fn sample_cost_curve(
    report: &ModelCalibrationReport,
    floor: u64,
    window: u64,
    growth_k: f64,
    cols: usize,
) -> (Vec<f64>, f64, bool) {
    let floor_k = f64::from(u32::try_from(floor / 1_000).unwrap_or(u32::MAX));
    let window_k = f64::from(u32::try_from(window.max(1_000) / 1_000).unwrap_or(u32::MAX));
    let read_w = report.metrics.effective_read_weight.max(0.05);
    let write_w = report.metrics.effective_write_weight.max(0.5);
    let cliff_k = report
        .base_profile
        .long_context_cliff
        .map(|c| f64::from(u32::try_from(c / 1_000).unwrap_or(u32::MAX)));
    let cliff_mult = report.base_profile.long_context_input_mult.max(1.0);
    let usd_per_ktok = report.base_profile.input_usd_per_mtok / 1_000.0;
    let usd_mode = usd_per_ktok > 0.0;
    let denom = f64::from(u32::try_from(cols.saturating_sub(1).max(1)).unwrap_or(1));
    let mut costs = Vec::with_capacity(cols);
    for i in 0..cols {
        let frac = f64::from(u32::try_from(i).unwrap_or(0)) / denom;
        let ctx_k = frac * window_k;
        if ctx_k < floor_k {
            costs.push(0.0);
            continue;
        }
        let mult = if cliff_k.is_some_and(|c| ctx_k >= c) {
            cliff_mult
        } else {
            1.0
        };
        let eq_ktok = (ctx_k * read_w + growth_k * write_w) * mult;
        costs.push(if usd_mode {
            eq_ktok * usd_per_ktok
        } else {
            eq_ktok
        });
    }
    let max_cost = costs.iter().copied().fold(0.001_f64, f64::max);
    (costs, max_cost, usd_mode)
}

/// Estimates how many visual rows `line` occupies when word-wrapped at `width`.
fn wrapped_rows(line: &Line<'_>, width: usize) -> usize {
    if width == 0 {
        return 1;
    }
    let text: String = line
        .spans
        .iter()
        .map(|span| span.content.as_ref())
        .collect();
    if text.is_empty() {
        return 1;
    }
    let mut rows = 1;
    let mut col = 0;
    for chunk in text.split_inclusive(char::is_whitespace) {
        let len = chunk.chars().count();
        if col > 0 && col + len > width {
            rows += 1;
            col = len;
        } else {
            col += len;
        }
        while col > width {
            rows += 1;
            col -= width;
        }
    }
    rows
}

/// Returns the sub-slice of pre-measured `rendered` lines that fits `visible_rows` around `cursor`,
/// adding `↑ N above` / `↓ N more` indicators when rows are scrolled off-screen.
fn visible_window(
    rendered: Vec<(Line<'static>, usize)>,
    cursor: usize,
    visible_rows: usize,
    theme: &Theme,
) -> Vec<Line<'static>> {
    let total_items = rendered.len();
    if total_items == 0 {
        return Vec::new();
    }
    let total_rows: usize = rendered.iter().map(|(_, r)| *r).sum();
    if total_rows <= visible_rows {
        return rendered.into_iter().map(|(line, _)| line).collect();
    }
    let selected = cursor.min(total_items - 1);
    let mut start = selected;
    let mut used = rendered[selected].1;
    let budget = visible_rows.saturating_sub(1);
    while start > 0 && used + rendered[start - 1].1 + usize::from(start - 1 > 0) <= budget {
        start -= 1;
        used += rendered[start].1;
    }
    let has_top = start > 0;
    let avail = visible_rows.saturating_sub(usize::from(has_top));
    let mut end = start;
    let mut acc = 0usize;
    while end < total_items {
        let rows = rendered[end].1;
        let need_bottom = usize::from(end + 1 < total_items);
        if end > start && acc + rows + need_bottom > avail {
            break;
        }
        acc += rows;
        end += 1;
    }
    let mut out = Vec::new();
    if has_top {
        out.push(Line::styled(format!("  ↑ {start} above"), theme.muted()));
    }
    for (line, _) in rendered.into_iter().skip(start).take(end - start) {
        out.push(line);
    }
    if end < total_items {
        out.push(Line::styled(
            format!("  ↓ {} more", total_items - end),
            theme.muted(),
        ));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tui::settings::{Preferences, SettingsState, Tab};

    #[test]
    fn advanced_metric_rows_keep_gap_between_name_and_columns() {
        let state = SettingsState {
            tab: Tab::Advanced,
            ..SettingsState::default()
        };
        let theme = Theme::default();
        let frame = SettingsFrame {
            state: &state,
            theme: &theme,
        };
        let prefs = Preferences::of(&toly_store::AppConfig::default());
        let lines = frame.setting_lines(&prefs, 40, 90);
        let rendered: Vec<String> = lines
            .iter()
            .map(|line| line.spans.iter().map(|s| s.content.as_ref()).collect())
            .collect();
        let metric_line = rendered
            .iter()
            .find(|line| line.contains("First-token latency"))
            .expect("First-token latency line");
        assert!(
            metric_line.contains("First-token latency")
                && metric_line.contains("‹ default (off) ›"),
            "expected clean row without overlap, got `{metric_line}`"
        );
    }

    #[test]
    fn wrapped_provider_update_command_uses_hanging_indent() {
        let cmd = "/home/user/.local/share/mise/installs/opencode/latest/node_modules/.bin/opencode upgrade";
        let lines = format_provider_command_lines("opencode", cmd, 96);
        assert_eq!(
            lines,
            vec![
                "  opencode   /home/user/.local/share/mise/installs/opencode/latest/node_modules/.bin/opencode",
                "             upgrade",
            ]
        );
        let short = format_provider_command_lines("claude", "claude update", 80);
        assert_eq!(short, vec!["  claude     claude update"]);
    }

    #[test]
    fn chart_x_axis_omits_tick_adjacent_to_origin_corner() {
        let state = SettingsState::default();
        let theme = Theme::default();
        let frame = SettingsFrame {
            state: &state,
            theme: &theme,
        };
        let line: String = frame
            .chart_x_axis_line(41)
            .spans
            .iter()
            .map(|s| s.content.as_ref())
            .collect();
        assert!(
            line.contains("└─"),
            "expected horizontal rule after origin corner, got `{line}`"
        );
        assert!(
            !line.contains("└┴"),
            "unexpected tick glued to origin corner in `{line}`"
        );
        assert_eq!(line.matches('┴').count(), CHART_X_TICKS - 1);
    }
}
