//! Drawing the routing screen and chain editor across responsive tiers.

use super::editor::ChainEditor;
use super::{
    AddPreferencePicker, LockedRoutingSelector, QueueEntry, RoutingRow, RoutingState, RoutingView,
};
use crate::tui::theme::{Theme, ThemeRole};
use crate::tui::view::{
    BodyTracks, FooterBehavior, ResponsiveShellSpec, ShellHints, ShellStatus, SpanningBands,
    TrackOrder, UNSELECTED_PREFIX, action_prefix, choice_line, clip_line_cells, display_width,
    fit_cells, fit_right, group_gap, locked_options_line, locked_selector_text,
    render_responsive_shell, scroll_offset, thin_meter_spans, wrap_prose,
};
use ratatui::Frame;
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::style::Modifier;
use ratatui::text::{Line, Span};
use ratatui::widgets::Paragraph;
use toly_core::ProviderKind;

/// Width of field labels in the Routing left column.
const FIELD_LABEL_WIDTH: usize = 30;
/// Width of the leading mark + space in the Selection queue.
const QUEUE_MARK_WIDTH: u16 = 2;
/// Minimum/maximum width of the Selection queue quota meter in cells.
const QUEUE_METER_MIN_WIDTH: u16 = 6;
const QUEUE_METER_MAX_WIDTH: u16 = 24;
/// Fixed width of `" 100%"` right-aligned percentage column in the Selection queue.
const QUEUE_PCT_WIDTH: u16 = 5;
/// Proportion of Selection queue width allocated to the meter (`width / div`).
const QUEUE_METER_DIVISOR: usize = 4;
/// Maximum columns shown for the chain name text field.
const CHAIN_NAME_INPUT_WIDTH: usize = 36;
/// Maximum inline options shown horizontally before switching to a compact vertical slice.
const MAX_INLINE_OPTIONS: usize = 6;
/// Visible rows in a vertical option slice when a selector has many choices.
const VERTICAL_OPTIONS_WINDOW: usize = 5;
/// Width of the key column in the Help view.
const HELP_KEY_COL_WIDTH: usize = 16;

/// Local shortcuts shown under "Here" in Help.
const HERE_KEYS: &[(&str, &str)] = &[
    ("Up/Down", "Move between rows"),
    (
        "Enter / Space",
        "Change value, add preference, or edit chain",
    ),
    (
        "Left/Right (locked)",
        "Cycle options; Enter saves, Esc restores",
    ),
    ("n", "Create new fallback chain"),
    ("x / d", "Delete selected user fallback chain"),
    ("K / J (editor)", "Move chain member up or down"),
    ("Ctrl+G (editor)", "Save fallback chain"),
];

/// Global shortcuts shown under "Everywhere" in Help.
const EVERYWHERE_KEYS: &[(&str, &str)] = &[
    (
        "1-6",
        "Jump to Launch, Accounts, Sessions, Usage, Settings, Doctor",
    ),
    ("/", "Open Menu and search"),
    ("Esc", "Go back one level"),
    ("?", "Close this help"),
    ("q / Ctrl+C", "Quit"),
];

/// Everything one frame of the routing screen is drawn from.
pub(in crate::tui) struct RoutingFrame<'a> {
    pub(in crate::tui) state: &'a RoutingState,
    pub(in crate::tui) theme: &'a Theme,
}

impl RoutingFrame<'_> {
    pub(in crate::tui) fn render(&self, frame: &mut Frame<'_>, area: Rect) {
        if self.state.help {
            self.render_help(frame, area);
            return;
        }
        let status = self
            .state
            .notice
            .as_deref()
            .map(|text| ShellStatus {
                text,
                role: ThemeRole::Attention,
            })
            .or_else(|| {
                let rewriting_project = self
                    .state
                    .view
                    .as_ref()
                    .is_some_and(|view| view.file_exists)
                    && (self.state.adding_preference.is_some()
                        || self
                            .state
                            .locked
                            .as_ref()
                            .is_some_and(|l| !l.row.is_global()));
                rewriting_project.then_some(ShellStatus {
                    text: "Note: rewriting .toly.toml removes comments.",
                    role: ThemeRole::Supporting,
                })
            });

        let Some(view) = &self.state.view else {
            let spec = ResponsiveShellSpec {
                title: "Toly / Routing",
                title_right: None,
                context: "Routing",
                selected_action: None,
                hints: ShellHints {
                    esc_label: Some("Back"),
                    menu: true,
                    help: true,
                    secondary: &[],
                    override_mode: None,
                },
                status,
                tracks: BodyTracks::SingleColumn,
                bands: SpanningBands::default(),
                footer: FooterBehavior::Responsive { content_rows: 1 },
            };
            let _ = render_responsive_shell(frame, area, &spec, self.theme);
            return;
        };

        if let Some(picker) = &self.state.adding_preference {
            self.render_add_preference(frame, area, picker, status);
            return;
        }
        if let Some(editor) = &self.state.editor {
            self.render_editor(frame, area, editor, status);
            return;
        }
        if let Some((name, delete)) = &self.state.deletion {
            self.render_deletion(frame, area, view, name, *delete, status);
            return;
        }

        self.render_main(frame, area, view, status);
    }

    fn render_main(
        &self,
        frame: &mut Frame<'_>,
        area: Rect,
        view: &RoutingView,
        status: Option<ShellStatus<'_>>,
    ) {
        let override_mode: Option<&[(&str, &str)]> = self.state.locked.as_ref().map(|locked| {
            if locked.row.is_global() {
                &[
                    ("Left/Right", "Cycle"),
                    ("Enter", "Save global"),
                    ("Esc", "Restore"),
                ][..]
            } else {
                &[
                    ("Left/Right", "Cycle"),
                    ("Enter", "Save project"),
                    ("Esc", "Restore"),
                ][..]
            }
        });
        let queue_rows = Self::queue_entry_count(view) * 2 + 2;
        let left_rows = self.left_row_estimate(view);
        let content_rows = u16::try_from(left_rows.max(queue_rows)).unwrap_or(u16::MAX);
        let spec = ResponsiveShellSpec {
            title: "Toly / Settings / Routing",
            title_right: None,
            context: &view.directory,
            selected_action: Some(self.state.selected_action()),
            hints: ShellHints {
                esc_label: Some("Back"),
                menu: true,
                help: true,
                secondary: &[("n", "New chain")],
                override_mode,
            },
            status,
            tracks: BodyTracks::TwoTracks(TrackOrder::WiderFirst),
            bands: SpanningBands::default(),
            footer: FooterBehavior::Responsive { content_rows },
        };
        let Some(regions) = render_responsive_shell(frame, area, &spec, self.theme) else {
            return;
        };

        let left_w = usize::from(regions.primary.width);
        let left_h = usize::from(regions.primary.height).max(1);
        let left_lines = self.main_left_lines(view, left_h, left_w, regions.preview.is_none());
        let clipped_left: Vec<Line<'static>> = left_lines
            .into_iter()
            .take(left_h)
            .map(|l| clip_line_cells(&l, left_w))
            .collect();
        frame.render_widget(Paragraph::new(clipped_left), regions.primary);

        if let Some(preview) = regions.preview {
            let right_w = usize::from(preview.width);
            let right_h = usize::from(preview.height).max(1);
            let queue_lines: Vec<Line<'static>> = self
                .selection_queue_lines(view, right_w, right_h)
                .into_iter()
                .take(right_h)
                .map(|l| clip_line_cells(&l, right_w))
                .collect();
            frame.render_widget(Paragraph::new(queue_lines), preview);
        }
    }

    fn queue_entry_count(view: &RoutingView) -> usize {
        view.queues
            .iter()
            .map(|q| q.entries.len())
            .sum::<usize>()
            .max(1)
    }

    fn left_row_estimate(&self, view: &RoutingView) -> usize {
        let project_prefs = view
            .preferences
            .iter()
            .filter(|p| p.current.is_some())
            .count();
        let locked_extra = usize::from(self.state.locked.is_some()) * 6;
        // Project heading(2) + Policy/Chain/AddPref(6) + Prefs(2*n) + Global heading(3) + GlobalPolicy(2) + Chains heading(3) + Chains(m)
        16 + project_prefs * 2 + view.chains.len() + locked_extra
    }

    fn main_left_lines(
        &self,
        view: &RoutingView,
        height: usize,
        width: usize,
        include_queue: bool,
    ) -> Vec<Line<'static>> {
        let rows = view.rows();
        let mut lines: Vec<Line<'static>> = vec![
            self.section_heading("Project (.toly.toml)", width),
            Line::raw(""),
        ];
        let mut selected_line = 0usize;
        let mut printed_global = false;
        let mut printed_chains = false;

        for (idx, &row) in rows.iter().enumerate() {
            let selected = idx == self.state.cursor;
            let locked = self.state.locked.as_ref().filter(|l| l.row == row);

            match row {
                RoutingRow::GlobalPolicy if !printed_global => {
                    printed_global = true;
                    lines.push(Line::raw(""));
                    lines.push(self.section_heading("Global (config.toml)", width));
                    lines.push(Line::raw(""));
                }
                RoutingRow::Chain(_) if !printed_chains => {
                    printed_chains = true;
                    lines.push(Line::raw(""));
                    lines.push(self.section_heading("Fallback chains", width));
                    lines.push(Line::raw(""));
                }
                _ => {}
            }

            if selected {
                selected_line = lines.len();
            }
            lines.push(self.render_row(view, row, selected, locked, width));

            if let Some(locked) = locked {
                self.push_locked_options(&mut lines, locked, width);
                if selected {
                    selected_line = lines.len().saturating_sub(1);
                }
            }
            if !matches!(row, RoutingRow::Chain(_)) {
                lines.push(Line::raw(""));
            }
        }

        if include_queue {
            lines.push(Line::raw(""));
            lines.extend(self.selection_queue_lines(view, width, height));
        }

        let first = scroll_offset(selected_line, height);
        lines.into_iter().skip(first).take(height).collect()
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

    fn render_row(
        &self,
        view: &RoutingView,
        row: RoutingRow,
        selected: bool,
        locked: Option<&LockedRoutingSelector>,
        width: usize,
    ) -> Line<'static> {
        let marker = action_prefix(selected);
        match row {
            RoutingRow::ProjectPolicy
            | RoutingRow::ProjectChain
            | RoutingRow::GlobalPolicy
            | RoutingRow::Preferred(_) => {
                let (name, current_val) = described(view, row);
                let display_val = locked
                    .and_then(|l| l.choices.get(l.cursor))
                    .map_or(current_val, |(label, _)| label.clone());
                let sel = if locked.is_some() {
                    locked_selector_text(&display_val)
                } else {
                    format!("‹ {display_val} ›")
                };
                let label_w = FIELD_LABEL_WIDTH.min(width / 2);
                let label = fit_cells(&name, label_w.saturating_sub(1));
                let pad = label_w.saturating_sub(display_width(&label));
                let name_style = if selected {
                    self.theme.selected()
                } else {
                    self.theme.ink()
                };
                let val_style = if locked.is_some() {
                    self.theme.accent().add_modifier(Modifier::BOLD)
                } else if selected {
                    self.theme.selected()
                } else {
                    self.theme.ink()
                };
                Line::from(vec![
                    Span::styled(format!("{marker}{label}{}", " ".repeat(pad)), name_style),
                    Span::styled(sel, val_style),
                ])
            }
            RoutingRow::AddPreference => {
                let style = if selected {
                    self.theme.selected()
                } else {
                    self.theme.muted()
                };
                Line::styled(format!("{marker}+ Add preference"), style)
            }
            RoutingRow::Chain(idx) => {
                let Some(chain) = view.chains.get(idx) else {
                    return Line::raw("");
                };
                let base_style = if selected {
                    self.theme.selected()
                } else {
                    self.theme.ink()
                };
                let mut spans = vec![Span::styled(format!("{marker}{}", chain.name), base_style)];
                if chain.built_in {
                    let badge_style = if selected {
                        self.theme.selected()
                    } else {
                        self.theme.muted()
                    };
                    spans.push(Span::styled("  (built-in)", badge_style));
                }
                Line::from(spans)
            }
        }
    }

    fn selection_queue_lines(
        &self,
        view: &RoutingView,
        width: usize,
        max_height: usize,
    ) -> Vec<Line<'static>> {
        let mut lines = vec![
            self.section_heading("Selection queue", width),
            Line::raw(""),
        ];
        let entries: Vec<&QueueEntry> = view.queues.iter().flat_map(|q| &q.entries).collect();
        if entries.is_empty() {
            lines.push(Line::styled("(no accounts)", self.theme.muted()));
            return lines;
        }
        let gapped = entries.len().saturating_mul(2).saturating_add(1) <= max_height;
        for (idx, entry) in entries.iter().enumerate() {
            if idx > 0 && gapped {
                lines.push(Line::raw(""));
            }
            lines.push(self.queue_entry_line(entry, width));
        }
        lines
    }

    fn queue_entry_line(&self, entry: &QueueEntry, width: usize) -> Line<'static> {
        let (mark, mark_role, pct_opt, state_word) = classify_queue_entry(entry);
        let mark_style = self.theme.role(mark_role);
        let row_w = u16::try_from(width).unwrap_or(u16::MAX);
        let meter_w = u16::try_from(width / QUEUE_METER_DIVISOR)
            .unwrap_or(QUEUE_METER_MAX_WIDTH)
            .clamp(QUEUE_METER_MIN_WIDTH, QUEUE_METER_MAX_WIDTH);
        let [_, id_area, _, meter_area, pct_area] = Layout::horizontal([
            Constraint::Length(QUEUE_MARK_WIDTH),
            Constraint::Fill(1),
            Constraint::Length(1),
            Constraint::Length(meter_w),
            Constraint::Length(QUEUE_PCT_WIDTH),
        ])
        .areas(Rect::new(0, 0, row_w, 1));
        let id_w = usize::from(id_area.width);
        let id_fit = fit_cells(entry.id.as_str(), id_w);
        let id_pad = id_w.saturating_sub(display_width(&id_fit));
        let mut spans = vec![
            Span::styled(format!("{mark} "), mark_style),
            Span::styled(format!("{id_fit}{}", " ".repeat(id_pad)), self.theme.ink()),
            Span::raw(" "),
        ];
        if let Some(pct) = pct_opt {
            let meter_cells = usize::from(meter_area.width);
            let meter_role = if pct == 0 || !entry.available {
                ThemeRole::Attention
            } else {
                ThemeRole::Healthy
            };
            let pct_text = fit_right(&format!("{pct}%"), usize::from(pct_area.width));
            spans.extend(thin_meter_spans(
                meter_cells,
                pct,
                meter_role,
                ThemeRole::Boundary,
                false,
                self.theme,
            ));
            spans.push(Span::styled(pct_text, self.theme.ink()));
        } else {
            let right_w = usize::from(meter_area.width + pct_area.width);
            let state_fit = fit_cells(&state_word, right_w);
            spans.push(Span::styled(state_fit, mark_style));
        }
        Line::from(spans)
    }

    fn push_locked_options(
        &self,
        lines: &mut Vec<Line<'static>>,
        locked: &LockedRoutingSelector,
        width: usize,
    ) {
        if locked.choices.len() <= MAX_INLINE_OPTIONS {
            let labels: Vec<&str> = locked.choices.iter().map(|(l, _)| l.as_str()).collect();
            lines.push(locked_options_line(
                &labels,
                locked.cursor,
                4,
                width,
                self.theme,
            ));
            return;
        }
        let first = scroll_offset(locked.cursor, VERTICAL_OPTIONS_WINDOW);
        for (at, (label, _)) in locked
            .choices
            .iter()
            .enumerate()
            .skip(first)
            .take(VERTICAL_OPTIONS_WINDOW)
        {
            let now = if at == locked.current { " (now)" } else { "" };
            let mark = action_prefix(at == locked.cursor);
            let style = if at == locked.cursor {
                self.theme.selected()
            } else {
                self.theme.muted()
            };
            lines.push(Line::styled(format!("    {mark}{label}{now}"), style));
        }
    }

    fn render_add_preference(
        &self,
        frame: &mut Frame<'_>,
        area: Rect,
        picker: &AddPreferencePicker,
        status: Option<ShellStatus<'_>>,
    ) {
        let mut lines: Vec<Line<'static>> = Vec::new();
        if let Some(provider_idx) = picker.chosen_provider {
            if let Some((provider, accounts)) = picker.providers.get(provider_idx) {
                lines.push(Line::styled(
                    format!("Preferred {} account", provider_title(*provider)),
                    self.theme.heading().add_modifier(Modifier::BOLD),
                ));
                lines.push(Line::raw(""));
                for (idx, account) in accounts.iter().enumerate() {
                    lines.push(choice_line(
                        self.theme,
                        idx == picker.account_cursor,
                        account.as_str(),
                    ));
                }
            }
        } else {
            lines.push(Line::styled(
                "Choose agent",
                self.theme.heading().add_modifier(Modifier::BOLD),
            ));
            lines.push(Line::raw(""));
            for (idx, (provider, _)) in picker.providers.iter().enumerate() {
                lines.push(choice_line(
                    self.theme,
                    idx == picker.provider_cursor,
                    provider_title(*provider),
                ));
            }
        }
        let content_rows = u16::try_from(lines.len()).unwrap_or(u16::MAX);
        let spec = ResponsiveShellSpec {
            title: "Toly / Routing / Add preference",
            title_right: None,
            context: "Project (.toly.toml)",
            selected_action: Some("Choose"),
            hints: ShellHints {
                esc_label: Some("Cancel"),
                menu: false,
                help: false,
                secondary: &[],
                override_mode: Some(&[
                    ("Up/Down", "Choose"),
                    ("Enter", "Select"),
                    ("Esc", "Cancel"),
                ]),
            },
            status,
            tracks: BodyTracks::SingleColumn,
            bands: SpanningBands::default(),
            footer: FooterBehavior::Responsive { content_rows },
        };
        let Some(regions) = render_responsive_shell(frame, area, &spec, self.theme) else {
            return;
        };
        frame.render_widget(Paragraph::new(lines), regions.primary);
    }

    fn render_editor(
        &self,
        frame: &mut Frame<'_>,
        area: Rect,
        editor: &ChainEditor,
        status: Option<ShellStatus<'_>>,
    ) {
        let override_keys: &[(&str, &str)] = if editor.naming {
            &[
                ("Type", "Name"),
                ("Ctrl+U", "Clear"),
                ("Enter", "Next"),
                ("Esc", "Discard"),
            ]
        } else if editor.adding.is_some() {
            &[("Up/Down", "Choose"), ("Enter", "Add"), ("Esc", "Cancel")]
        } else {
            &[
                ("a", "Add"),
                ("d", "Remove"),
                ("K/J", "Move"),
                ("Ctrl-G", "Save"),
                ("Esc", "Back"),
            ]
        };
        let width = usize::from(area.width.saturating_sub(4));
        let lines = self.editor_lines(editor, width, usize::from(area.height.saturating_sub(4)));
        let content_rows = u16::try_from(lines.len()).unwrap_or(u16::MAX);
        let spec = ResponsiveShellSpec {
            title: "Toly / Routing / Chain editor",
            title_right: None,
            context: "Draft, config.toml",
            selected_action: Some("Change"),
            hints: ShellHints {
                esc_label: Some("Back"),
                menu: false,
                help: true,
                secondary: &[("Ctrl-G", "Save")],
                override_mode: Some(override_keys),
            },
            status,
            tracks: BodyTracks::SingleColumn,
            bands: SpanningBands::default(),
            footer: FooterBehavior::Responsive { content_rows },
        };
        let Some(regions) = render_responsive_shell(frame, area, &spec, self.theme) else {
            return;
        };
        let height = usize::from(regions.primary.height).max(1);
        let rendered: Vec<Line<'static>> = lines
            .into_iter()
            .take(height)
            .map(|l| clip_line_cells(&l, usize::from(regions.primary.width)))
            .collect();
        frame.render_widget(Paragraph::new(rendered), regions.primary);
    }

    fn editor_lines(&self, editor: &ChainEditor, width: usize, rows: usize) -> Vec<Line<'static>> {
        if editor.naming {
            let shown = editor.name.visible_window(CHAIN_NAME_INPUT_WIDTH, true);
            return vec![
                Line::raw(format!("Chain name: name [{shown}]")).style(self.theme.selected()),
                Line::raw(""),
                Line::styled(
                    "Global edit saved under fallback_chains in config.toml.",
                    self.theme.muted(),
                ),
            ];
        }
        let label_w = FIELD_LABEL_WIDTH.min(width / 2);
        let name_label = fit_cells("Chain name", label_w.saturating_sub(1));
        let pad = label_w.saturating_sub(display_width(&name_label));
        let mut lines = vec![
            Line::from(vec![
                Span::styled(
                    format!("{UNSELECTED_PREFIX}{name_label}{}", " ".repeat(pad)),
                    self.theme.ink(),
                ),
                Span::styled(editor.name.as_str().to_owned(), self.theme.ink()),
            ]),
            Line::raw(""),
            self.section_heading("Fallback order", width),
            Line::raw(""),
        ];
        if let Some(cursor) = editor.adding {
            lines.push(Line::styled("Add a target", self.theme.muted()));
            let shown = rows.saturating_sub(lines.len()).max(1);
            let first = scroll_offset(cursor, shown);
            lines.extend(
                editor
                    .addable()
                    .into_iter()
                    .enumerate()
                    .skip(first)
                    .take(shown)
                    .map(|(at, target)| choice_line(self.theme, at == cursor, target)),
            );
            return lines;
        }
        if editor.targets.is_empty() {
            lines.push(Line::raw("No target yet. Press a to add one."));
        } else {
            let shown = rows.saturating_sub(lines.len() + 3).max(1);
            let first = scroll_offset(editor.cursor, shown);
            for (at, target) in editor.targets.iter().enumerate().skip(first).take(shown) {
                if at > first {
                    lines.push(Line::raw(""));
                }
                lines.push(choice_line(
                    self.theme,
                    at == editor.cursor,
                    &format!("{}  {target}", at + 1),
                ));
            }
        }
        lines.push(Line::raw(""));
        lines.push(Line::styled(
            format!("{UNSELECTED_PREFIX}Add member"),
            self.theme.ink(),
        ));
        lines.push(Line::raw(""));
        lines.push(Line::styled(
            format!("{UNSELECTED_PREFIX}Save chain"),
            self.theme.accent(),
        ));
        lines
    }

    fn render_deletion(
        &self,
        frame: &mut Frame<'_>,
        area: Rect,
        view: &RoutingView,
        name: &toly_core::ChainName,
        delete: bool,
        status: Option<ShellStatus<'_>>,
    ) {
        let mut lines = vec![
            Line::styled(
                format!("Delete global chain: {name} (config.toml)"),
                self.theme.heading().add_modifier(Modifier::BOLD),
            ),
            Line::raw(""),
        ];
        if view.project_chain.as_ref() == Some(name) {
            lines.push(Line::styled(
                "This project uses it, so its runs will fail until you change that.",
                self.theme.danger(),
            ));
        }
        lines.push(Line::styled(
            "Removes this chain from global config.toml; other projects using it are not checked.",
            self.theme.muted(),
        ));
        lines.push(Line::raw(""));
        lines.push(choice_line(self.theme, !delete, "Cancel"));
        lines.push(choice_line(
            self.theme,
            delete,
            "Delete global chain from config.toml",
        ));
        let override_keys: &[(&str, &str)] = if delete {
            &[
                ("Up/Down", "Choose"),
                ("Enter", "Delete global"),
                ("Esc", "Cancel"),
            ]
        } else {
            &[
                ("Up/Down", "Choose"),
                ("Enter", "Cancel"),
                ("Esc", "Cancel"),
            ]
        };
        let content_rows = u16::try_from(lines.len()).unwrap_or(u16::MAX);
        let spec = ResponsiveShellSpec {
            title: "Toly / Routing / Delete",
            title_right: None,
            context: "Confirm deletion",
            selected_action: None,
            hints: ShellHints {
                esc_label: Some("Cancel"),
                menu: false,
                help: false,
                secondary: &[],
                override_mode: Some(override_keys),
            },
            status,
            tracks: BodyTracks::SingleColumn,
            bands: SpanningBands::default(),
            footer: FooterBehavior::Responsive { content_rows },
        };
        let Some(regions) = render_responsive_shell(frame, area, &spec, self.theme) else {
            return;
        };
        frame.render_widget(Paragraph::new(lines), regions.primary);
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
            title: "Toly / Routing / Help",
            title_right: None,
            context: "Routing shortcuts",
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
}

fn provider_title(provider: ProviderKind) -> &'static str {
    match provider {
        ProviderKind::Agy => "Antigravity",
        ProviderKind::Claude => "Claude Code",
        ProviderKind::Codex => "Codex",
        ProviderKind::Copilot => "Copilot",
        ProviderKind::Opencode => "OpenCode",
    }
}

/// The name of a selector row and its current value.
fn described(view: &RoutingView, row: RoutingRow) -> (String, String) {
    match row {
        RoutingRow::ProjectPolicy => (
            "Project policy".to_owned(),
            view.project_policy.map_or_else(
                || format!("inherit ({})", view.global_policy),
                |policy| policy.to_string(),
            ),
        ),
        RoutingRow::ProjectChain => (
            "Default chain".to_owned(),
            view.project_chain
                .as_ref()
                .map_or_else(|| "None".to_owned(), ToString::to_string),
        ),
        RoutingRow::Preferred(at) => {
            view.preferences
                .get(at)
                .map_or_else(Default::default, |preference| {
                    (
                        format!("Preferred {} account", provider_title(preference.provider)),
                        preference
                            .current
                            .as_ref()
                            .map_or_else(|| "None".to_owned(), ToString::to_string),
                    )
                })
        }
        RoutingRow::GlobalPolicy => ("Global policy".to_owned(), view.global_policy.to_string()),
        RoutingRow::Chain(_) | RoutingRow::AddPreference => Default::default(),
    }
}

fn parse_percent(status: &str) -> Option<u8> {
    let trimmed = status.trim();
    let pct_end = trimmed.find('%')?;
    trimmed[..pct_end].trim().parse::<u8>().ok()
}

fn classify_queue_entry(entry: &QueueEntry) -> (&'static str, ThemeRole, Option<u8>, String) {
    let pct = parse_percent(&entry.status);
    if let Some(val) = pct {
        let (mark, role) = if entry.preferred && entry.available {
            ("★", ThemeRole::Healthy)
        } else if entry.available {
            ("●", ThemeRole::Healthy)
        } else if val == 0 {
            ("×", ThemeRole::Failure)
        } else {
            ("×", ThemeRole::Attention)
        };
        return (mark, role, Some(val), String::new());
    }
    let clean = entry.status.trim_end_matches('✗').trim();
    if clean.eq_ignore_ascii_case("ready") {
        let mark = if entry.preferred { "★" } else { "●" };
        (mark, ThemeRole::Healthy, None, "Ready".to_owned())
    } else if clean.eq_ignore_ascii_case("login needed") {
        ("!", ThemeRole::Attention, None, "Login required".to_owned())
    } else if clean.eq_ignore_ascii_case("off") {
        ("–", ThemeRole::Supporting, None, "Disabled".to_owned())
    } else if clean.eq_ignore_ascii_case("unknown") {
        ("○", ThemeRole::Supporting, None, "Unknown".to_owned())
    } else if clean.eq_ignore_ascii_case("unmeasured") {
        ("○", ThemeRole::Supporting, None, "Never checked".to_owned())
    } else if clean.to_ascii_lowercase().starts_with("cooldown") {
        let rest = clean["cooldown".len()..].trim();
        let word = if rest.is_empty() {
            "Cooldown".to_owned()
        } else {
            format!("Cooldown {rest}")
        };
        ("◷", ThemeRole::Attention, None, word)
    } else {
        ("○", ThemeRole::Supporting, None, clean.to_owned())
    }
}
