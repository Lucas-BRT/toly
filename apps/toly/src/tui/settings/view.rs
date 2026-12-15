//! Drawing the settings index and category pages across responsive tiers.

use super::{
    CalibrationChangeRow, CalibrationPreviewState, LockedSelector, Preferences, ReleaseStatus,
    STATUSLINE_PROVIDERS, Setting, SettingsOverlay, SettingsPane, SettingsState, Tab,
    statusline_metric_enabled_choices, statusline_metric_style_choices,
};
use crate::ops::tools::{ToolCell, ToolKind};
use crate::tui::theme::{Theme, ThemeRole};
use crate::tui::view::{
    BodyTracks, FooterBehavior, ResponsiveShellSpec, SELECTION_PREFIX, ShellHints, ShellRegions,
    ShellStatus, SpanningBands, TWO_TRACK_MIN_WIDTH, TrackOrder, UNSELECTED_PREFIX, action_prefix,
    clip_line_cells, display_width, fit_cells, group_gap, locked_options_line,
    locked_selector_text, render_responsive_shell, wrap_prose, wrapped_line_count,
};
use ratatui::Frame;
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::style::Modifier;
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Borders, Paragraph, Wrap};
use toly_core::{CalibrationRecommendation, ModelCalibrationReport};
use toly_store::{StatuslineDirection, TelemetryMetric};

/// Eighths-block glyphs for the inline cost-per-turn vs context-size chart.
/// Bounds of the name column in the Tools category, in characters.
const TOOL_NAME_MIN: usize = 12;
const TOOL_NAME_MAX: usize = 28;
/// Width of a `[x]` cell.
const TOOL_CELL_WIDTH: usize = 3;

const UP_EIGHTHS: [&str; 8] = ["▁", "▂", "▃", "▄", "▅", "▆", "▇", "█"];
/// Minimum body height needed to show the inline autocompact chart or diff below the policy rows.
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
/// Native provider compaction ceiling percentage of the context window.
const NATIVE_COMPACT_PCT: u64 = 92;
/// Width of the category index column on `Laptop` and `FullScreen`.
const INDEX_LIST_WIDTH: u16 = 20;
/// Blank columns between the category index list and its live preview column.
const INDEX_GUTTER_WIDTH: u16 = 6;
/// Minimum right-pane width to show the full `Show for` label ahead of all 5 provider checkboxes.
const WIDE_PROVIDERS_WIDTH: usize = 65;
/// Minimum list width where `For ` + all 5 provider checkboxes fit on one line without wrapping.
const COMPACT_PROVIDERS_WIDTH: usize = 59;
/// Provider chips placed on the first line when wrapping at narrow track widths.
const PROVIDERS_FIRST_LINE_COUNT: usize = 3;
/// Minimum columns of the name of a setting in wide lists.
const NAME_WIDTH: usize = 22;
/// Compact columns of the name of a setting in narrow `44`-cell category tracks.
const COMPACT_NAME_WIDTH: usize = 20;
/// Column width for the `shown` column in Advanced status-line metrics.
const METRIC_SHOWN_WIDTH: usize = 19;
/// Width of the key column in the Help view.
const HELP_KEY_COL_WIDTH: usize = 16;

/// Local shortcuts shown under "Here" in Help.
const HERE_KEYS: &[(&str, &str)] = &[
    ("Up/Down", "Move between categories or settings"),
    ("Right / Enter", "Open category or edit focused setting"),
    ("Left / Esc", "Return to categories or previous screen"),
    ("Space", "Toggle checkbox or open choices"),
    (
        "Left/Right (locked)",
        "Cycle options; Enter saves, Esc restores",
    ),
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
            SettingsOverlay::Locked(_) => Some(&[
                ("Left/Right", "Cycle"),
                ("Enter", "Save"),
                ("Esc", "Cancel"),
            ]),
            SettingsOverlay::CalibrationInline(_) => Some(&[
                ("Up/Down", "Scroll"),
                ("Left/Right", "Save/Discard"),
                ("Enter", "Confirm"),
                ("Esc", "Discard"),
            ]),
            SettingsOverlay::UpdateConfirm { .. } => Some(&[
                ("Left/Right", "Choose"),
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
            Setting::StatuslineProvidersRow => {
                let enabled = STATUSLINE_PROVIDERS
                    .into_iter()
                    .filter(|p| preferences.statusline.providers.enabled_for(*p))
                    .count();
                format!("{enabled} of {} agents", STATUSLINE_PROVIDERS.len())
            }
            Setting::StatuslineMetricRow(metric) => {
                let shown = statusline_metric_enabled_choices(metric, preferences)
                    .into_iter()
                    .find_map(|(l, _, on)| on.then_some(l))
                    .unwrap_or_default();
                let style = statusline_metric_style_choices(metric, preferences)
                    .into_iter()
                    .find_map(|(l, _, on)| on.then_some(l))
                    .unwrap_or_default();
                format!("{shown}, {style}")
            }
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
        let tracks = if self.state.tab == Tab::Tools {
            BodyTracks::TwoTracks(TrackOrder::WiderFirst)
        } else {
            BodyTracks::TwoTracks(TrackOrder::NarrowerFirst)
        };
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
        let mut left_rows = if self.state.tab == Tab::Tools {
            count + 8
        } else if count == 0 {
            1
        } else {
            count * 2 - 1
        };
        if self.state.tab == Tab::Statusline {
            left_rows += 1;
        }
        let right_rows = match self.state.tab {
            Tab::Autocompact => {
                let has_chart = preferences
                    .calibration_reports
                    .iter()
                    .any(|r| r.metrics.clean_sessions >= MIN_CALIBRATION_SESSIONS);
                if has_chart { 18 } else { 14 }
            }
            Tab::Statusline => 7,
            _ => 8,
        };
        let mut total = left_rows.max(right_rows);
        if self.state.tab == Tab::Updates {
            total = total.max(count * 2 + self.state.maintenance.providers.len() + 4);
        }
        u16::try_from(total).unwrap_or(u16::MAX)
    }

    fn render_category_body(
        &self,
        frame: &mut Frame<'_>,
        regions: ShellRegions,
        preferences: &Preferences,
    ) {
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
            if let SettingsOverlay::CalibrationInline(inline) = &self.state.overlay {
                self.render_inline_calibration_diff(frame, low, preferences, inline);
            } else {
                self.render_autocompact_chart(frame, low, preferences, true);
            }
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
        let selected = match &self.state.overlay {
            SettingsOverlay::Locked(locked) => Some(locked.setting),
            _ => self.state.visible_settings().get(self.state.line).copied(),
        };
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

        let title = if self.state.tab == Tab::Statusline {
            "Status line preview"
        } else {
            "Scope"
        };
        let mut lines = vec![self.section_heading(title, width), Line::raw("")];
        if self.state.tab == Tab::Statusline {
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
                    "Profile: claude-work",
                    self.theme.role(ThemeRole::Supporting),
                ));
            } else {
                lines.push(Line::styled("Bridge disabled", self.theme.muted()));
            }
        } else {
            for part in wrap_prose(self.state.tab.description(), width) {
                lines.push(Line::styled(part, self.theme.role(ThemeRole::Supporting)));
            }
            lines.push(Line::raw(""));
            lines.push(Line::styled(
                "User configuration: config.toml",
                self.theme.role(ThemeRole::Supporting),
            ));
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
                self.push_group_heading(
                    setting,
                    group,
                    first_group,
                    list_width,
                    name_width,
                    &mut rendered,
                );
            }
            if idx > 0 && !matches!(setting, Setting::ToolServer(_) | Setting::ToolSkill(_)) {
                rendered.push((Line::raw(""), 1));
            }
            self.push_pre_row_info(setting, list_width, &mut rendered);
            let selected = idx == self.state.line;
            if selected {
                selected_display_row = rendered.len();
            }
            let locked = match &self.state.overlay {
                SettingsOverlay::Locked(locked) if selected && locked.setting == setting => {
                    Some(locked)
                }
                _ => None,
            };
            let ctx = RowContext {
                selected,
                active: selected && items_focused,
                inactive: SettingsState::is_setting_inactive(setting, preferences),
                list_width,
                name_width,
            };
            if setting == Setting::StatuslineProvidersRow {
                for line in self.render_providers_lines(preferences, ctx) {
                    rendered.push((line, 1));
                }
            } else {
                let line = self.render_setting_row(setting, preferences, ctx, locked);
                rendered.push((line, 1));
            }
            self.push_post_row_info(setting, locked, list_width, &mut rendered);
        }

        visible_window(rendered, selected_display_row, body_height, self.theme)
    }

    fn push_group_heading(
        &self,
        setting: Setting,
        group: &'static str,
        first_group: bool,
        list_width: usize,
        name_width: usize,
        rendered: &mut Vec<(Line<'static>, usize)>,
    ) {
        if matches!(setting, Setting::ToolServer(_) | Setting::ToolSkill(_)) {
            if !first_group {
                rendered.push((Line::raw(""), 1));
            }
            let heading = self.tool_heading(group);
            rendered.push((heading, 1));
            rendered.push((Line::raw(""), 1));
        } else if group == "METRICS IN STATUS LINE" && list_width >= 60 {
            if !first_group {
                rendered.push((Line::raw(""), 1));
            }
            let heading = Line::from(vec![
                Span::styled(
                    format!("{:<w$}", "METRICS IN STATUS LINE", w = name_width + 2),
                    self.theme.heading(),
                ),
                Span::styled(
                    format!("{:<METRIC_SHOWN_WIDTH$}", "shown"),
                    self.theme.muted(),
                ),
                Span::styled("style", self.theme.muted()),
            ]);
            rendered.push((heading, 1));
        }
    }

    fn push_post_row_info(
        &self,
        setting: Setting,
        locked: Option<&LockedSelector>,
        list_width: usize,
        rendered: &mut Vec<(Line<'static>, usize)>,
    ) {
        if let Some(locked) = locked {
            let labels: Vec<&str> = locked.choices.iter().map(|(l, ..)| l.as_str()).collect();
            let opts = locked_options_line(&labels, locked.cursor, 4, list_width, self.theme);
            let opt_rows = wrapped_rows(&opts, list_width);
            rendered.push((opts, opt_rows));
        }
        if setting == Setting::UpdatesActionsRow
            && let SettingsOverlay::UpdateConfirm { tag, confirm } = &self.state.overlay
        {
            let cancel_span = if *confirm {
                Span::styled("[ Cancel ]", self.theme.muted())
            } else {
                Span::styled("[ > Cancel ]", self.theme.selected())
            };
            let install_span = if *confirm {
                Span::styled(format!("[ > Install {tag} ]"), self.theme.selected())
            } else {
                Span::styled(format!("[ Install {tag} ]"), self.theme.accent())
            };
            let confirm_line = Line::from(vec![
                Span::styled(format!("  Update to {tag}?  "), self.theme.heading()),
                cancel_span,
                Span::raw("  "),
                install_span,
            ]);
            let c_rows = wrapped_rows(&confirm_line, list_width);
            rendered.push((confirm_line, c_rows));
        }
        if setting == Setting::ToolsActionsRow {
            for line in self.tool_notes() {
                let rows = wrapped_rows(&line, list_width);
                rendered.push((line, rows));
            }
        }
        if setting == Setting::ProviderUpdatesRow {
            let note = Line::styled(
                "  Uninstall: CLI only — run `toly uninstall` in your shell.",
                self.theme.muted(),
            );
            let n_rows = wrapped_rows(&note, list_width);
            rendered.push((note, n_rows));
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
            Setting::PrivacyActionsRow => push(Line::styled(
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
                        push(Line::styled(
                            format!("  {:<10} {detail}", target.provider.as_str()),
                            self.theme.muted(),
                        ));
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
            Setting::BackgroundShellRow => {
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
        locked: Option<&LockedSelector>,
    ) -> Line<'static> {
        let RowContext {
            selected, active, ..
        } = ctx;
        match setting {
            Setting::StatuslineProvidersRow => self
                .render_providers_lines(preferences, ctx)
                .into_iter()
                .next()
                .unwrap_or_default(),
            Setting::StatuslineMetricRow(metric) => {
                self.render_metric_row(metric, preferences, ctx, locked)
            }
            Setting::ToolsActionsRow => self.render_button_row(
                &["Add server…", "Add skill…", "Sync profiles"],
                selected,
                active,
            ),
            Setting::ToolServer(_) | Setting::ToolSkill(_) => {
                self.render_tool_row(setting, selected, active)
            }
            Setting::AutocompactActionsRow => {
                let cal_label = if preferences.calibration_reports.is_empty() {
                    "Calibrate".to_owned()
                } else {
                    format!("Calibrate ({})", preferences.calibration_reports.len())
                };
                self.render_button_row(&[&cal_label], selected, active)
            }
            Setting::PrivacyActionsRow => self.render_button_row(
                &["View what is sent", "View local ledger"],
                selected,
                active,
            ),
            Setting::RoutingOpenRow => {
                self.render_button_row(&["Open Routing queues & chains"], selected, active)
            }
            Setting::UpdatesActionsRow => {
                let label = match &self.state.maintenance.release {
                    ReleaseStatus::Available(tag) => format!("Install {tag}"),
                    ReleaseStatus::Checking => "Checking...".to_owned(),
                    _ => "Check now".to_owned(),
                };
                self.render_button_row(&[&label], selected, active)
            }
            Setting::ProviderUpdatesRow => {
                self.render_button_row(&["Update all"], selected, active)
            }
            Setting::BackgroundTimerRow => {
                let mins = self.state.maintenance.selected_timer_minutes();
                let install = format!("Install timer ({mins}m)");
                self.render_button_row(&[&install, "Enable timer"], selected, active)
            }
            Setting::BackgroundShellRow => self.render_button_row(
                &["Install wrappers", "Install completion"],
                selected,
                active,
            ),
            _ => self.render_standard_setting_row(setting, preferences, ctx, locked),
        }
    }

    fn render_standard_setting_row(
        &self,
        setting: Setting,
        preferences: &Preferences,
        ctx: RowContext,
        locked: Option<&LockedSelector>,
    ) -> Line<'static> {
        let marker = if ctx.selected {
            SELECTION_PREFIX
        } else {
            UNSELECTED_PREFIX
        };
        let name = setting.name(Some(preferences));
        let value_text = if let Some(locked) = locked {
            let preview = locked
                .choices
                .get(locked.cursor)
                .map_or("", |(label, ..)| label.as_str());
            locked_selector_text(preview)
        } else if let Some(on) = setting.bool_value(preferences) {
            if on { "[x] on" } else { "[ ] off" }.to_owned()
        } else if setting == Setting::ModelReset {
            "[ reset to defaults ]".to_owned()
        } else {
            let val = self.state.setting_value(setting, preferences);
            format!("‹ {val} ›")
        };
        let note = setting.inline_note(preferences);
        let name_width = ctx.name_width;
        let mut spans = vec![
            Span::raw(format!("{marker}{name:<name_width$} ")),
            Span::raw(value_text),
        ];
        if let Some(note_text) = note
            && locked.is_none()
        {
            spans.push(Span::styled(format!("   {note_text}"), self.theme.muted()));
        }
        let text_len: usize = spans.iter().map(|s| s.content.chars().count()).sum();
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

    fn render_providers_lines(
        &self,
        preferences: &Preferences,
        ctx: RowContext,
    ) -> Vec<Line<'static>> {
        let marker = if ctx.selected { "> " } else { "  " };
        let label_style = if ctx.active {
            self.theme.heading()
        } else if ctx.inactive {
            self.theme.muted()
        } else {
            self.theme.ink()
        };
        let label = if ctx.list_width >= WIDE_PROVIDERS_WIDTH {
            format!("{marker}Show for  ")
        } else {
            format!("{marker}For ")
        };
        let indent = " ".repeat(display_width(&label));
        let focused_idx = self.state.sub_cursor % STATUSLINE_PROVIDERS.len();
        let make_line = |prefix: String, prefix_style, range: std::ops::Range<usize>| {
            let mut spans = vec![Span::styled(prefix, prefix_style)];
            for (offset, idx) in range.enumerate() {
                let provider = STATUSLINE_PROVIDERS[idx];
                if offset > 0 {
                    spans.push(Span::raw(" "));
                }
                let on = preferences.statusline.providers.enabled_for(provider);
                let box_str = if on { "[x]" } else { "[ ]" };
                let chip = format!("{box_str} {provider}");
                let style = if ctx.active && idx == focused_idx {
                    self.theme.selected()
                } else if ctx.inactive {
                    self.theme.muted()
                } else {
                    self.theme.ink()
                };
                spans.push(Span::styled(chip, style));
            }
            Line::from(spans)
        };
        if ctx.list_width >= COMPACT_PROVIDERS_WIDTH {
            vec![make_line(label, label_style, 0..STATUSLINE_PROVIDERS.len())]
        } else {
            vec![
                make_line(label, label_style, 0..PROVIDERS_FIRST_LINE_COUNT),
                make_line(
                    indent,
                    self.theme.ink(),
                    PROVIDERS_FIRST_LINE_COUNT..STATUSLINE_PROVIDERS.len(),
                ),
            ]
        }
    }

    fn render_metric_row(
        &self,
        metric: TelemetryMetric,
        preferences: &Preferences,
        ctx: RowContext,
        locked: Option<&LockedSelector>,
    ) -> Line<'static> {
        let marker = if ctx.selected { "> " } else { "  " };
        let name = Setting::StatuslineMetricRow(metric).name(Some(preferences));
        let shown_val = statusline_metric_enabled_choices(metric, preferences)
            .into_iter()
            .find_map(|(label, _, in_force)| in_force.then_some(label))
            .unwrap_or_default();
        let style_val = statusline_metric_style_choices(metric, preferences)
            .into_iter()
            .find_map(|(label, _, in_force)| in_force.then_some(label))
            .unwrap_or_default();
        let col = self.state.sub_cursor % 2;
        let base_style = if ctx.inactive {
            self.theme.muted()
        } else {
            self.theme.ink()
        };
        let name_style = if ctx.active {
            self.theme.heading()
        } else {
            base_style
        };
        let shown_chip = match locked {
            Some(l) if l.column == 0 => locked_selector_text(
                l.choices
                    .get(l.cursor)
                    .map_or(shown_val.as_str(), |(label, ..)| label.as_str()),
            ),
            _ => format!("‹ {shown_val} ›"),
        };
        let shown_pad = METRIC_SHOWN_WIDTH.saturating_sub(shown_chip.chars().count());
        let style_chip = match locked {
            Some(l) if l.column == 1 => locked_selector_text(
                l.choices
                    .get(l.cursor)
                    .map_or(style_val.as_str(), |(label, ..)| label.as_str()),
            ),
            _ => format!("‹ {style_val} ›"),
        };
        let shown_style = if ctx.active && col == 0 {
            self.theme.selected()
        } else {
            base_style
        };
        let style_col_style = if ctx.active && col == 1 {
            self.theme.selected()
        } else {
            base_style
        };
        let name_width = ctx.name_width;
        Line::from(vec![
            Span::styled(format!("{marker}{name:<name_width$}"), name_style),
            Span::styled(shown_chip, shown_style),
            Span::raw(" ".repeat(shown_pad)),
            Span::styled(style_chip, style_col_style),
        ])
    }

    /// Width of the name column in the Tools category, marker included.
    fn tool_name_width(&self) -> usize {
        let tools = &self.state.tools;
        tools
            .servers
            .iter()
            .chain(&tools.skills)
            .map(|row| row.name.chars().count())
            .max()
            .unwrap_or_default()
            .clamp(TOOL_NAME_MIN, TOOL_NAME_MAX)
            + 4
    }

    /// Width of one CLI's column in the Tools category.
    fn tool_column_width(provider: toly_core::ProviderKind) -> usize {
        provider.to_string().len().max(TOOL_CELL_WIDTH) + 2
    }

    /// `MCP SERVERS` or `SKILLS`, with each CLI's name above its column.
    fn tool_heading(&self, group: &'static str) -> Line<'static> {
        let mut spans = vec![Span::styled(
            format!("{group:<w$}", w = self.tool_name_width()),
            self.theme.heading(),
        )];
        for provider in &self.state.tools.providers {
            spans.push(Span::styled(
                format!(
                    "{:<w$}",
                    provider.to_string(),
                    w = Self::tool_column_width(*provider)
                ),
                self.theme.muted(),
            ));
        }
        Line::from(spans)
    }

    /// What goes under the Tools buttons: the words being typed, or why the lists are empty.
    fn tool_notes(&self) -> Vec<Line<'static>> {
        if let SettingsOverlay::ToolInput { kind, input } = &self.state.overlay {
            let text = input.as_str();
            let (before, after) = text
                .char_indices()
                .nth(input.cursor_chars())
                .map_or((text, ""), |(at, _)| text.split_at(at));
            return vec![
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
            ];
        }
        let tools = &self.state.tools;
        if tools.providers.is_empty() {
            return vec![Line::styled(
                "  Add an account first: there is a column for each CLI you have one for.",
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

    /// One server or skill: its name, then a checkbox under each CLI.
    fn render_tool_row(&self, setting: Setting, selected: bool, active: bool) -> Line<'static> {
        let Some((_, row)) = self.state.tool_row(setting) else {
            return Line::default();
        };
        let marker = if selected { "> " } else { "  " };
        let width = self.tool_name_width();
        let name: String = row.name.chars().take(width - 4).collect();
        let label_style = if active {
            self.theme.heading()
        } else {
            self.theme.ink()
        };
        let mut spans = vec![Span::styled(
            format!("{marker}{name:<w$}", w = width - 2),
            label_style,
        )];
        for (idx, (provider, cell)) in self
            .state
            .tools
            .providers
            .iter()
            .zip(&row.cells)
            .enumerate()
        {
            let (text, style) = match cell {
                ToolCell::On => ("[x]", self.theme.ink()),
                ToolCell::Off => ("[ ]", self.theme.ink()),
                ToolCell::Own => ("own", self.theme.muted()),
            };
            let style = if active && idx == self.state.sub_cursor {
                self.theme.selected()
            } else {
                style
            };
            spans.push(Span::styled(text, style));
            spans.push(Span::raw(
                " ".repeat(Self::tool_column_width(*provider) - TOOL_CELL_WIDTH),
            ));
        }
        Line::from(spans)
    }

    fn render_button_row(&self, labels: &[&str], selected: bool, active: bool) -> Line<'static> {
        let marker = if selected { "> " } else { "  " };
        let focused_idx = self.state.sub_cursor % labels.len().max(1);
        let mut spans = vec![Span::raw(marker)];
        for (idx, label) in labels.iter().enumerate() {
            if idx > 0 {
                spans.push(Span::raw("   "));
            }
            let style = if active && idx == focused_idx {
                self.theme.selected()
            } else {
                self.theme.heading().add_modifier(Modifier::BOLD)
            };
            spans.push(Span::styled(format!("[ {label} ]"), style));
        }
        Line::from(spans)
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
        for tick in 0..CHART_X_TICKS {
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

        let save_span = if inline.confirm {
            Span::styled(
                "[ Save ]",
                self.theme.selected().add_modifier(Modifier::BOLD),
            )
        } else {
            Span::styled("[ Save ]", self.theme.heading())
        };
        let discard_span = if inline.confirm {
            Span::styled("[ Discard ]", self.theme.muted())
        } else {
            Span::styled(
                "[ Discard ]",
                self.theme.selected().add_modifier(Modifier::BOLD),
            )
        };
        frame.render_widget(
            Paragraph::new(Line::from(vec![
                Span::raw("  "),
                save_span,
                Span::raw("   "),
                discard_span,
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
            metric_line.contains("First-token latency   ‹ default (off) ›"),
            "expected gap after long metric name, got `{metric_line}`"
        );
    }
}
