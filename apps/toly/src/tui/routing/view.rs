//! Drawing the routing screen inside the 80x24 minimum.

use super::editor::ChainEditor;
use super::{LockedRoutingSelector, ProviderQueue, RoutingRow, RoutingState, RoutingView};
use crate::tui::theme::Theme;
use crate::tui::view::{
    MainTab, choice_line, locked_options_line, locked_selector_text, padded, panel, render_footer,
    render_keys, render_tab_bar, scroll_offset, truncate_middle_path,
};
use ratatui::Frame;
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::style::Modifier;
use ratatui::text::{Line, Span};
use ratatui::widgets::{Paragraph, Wrap};

/// Rows of the answer to a choice.
const NOTICE_ROWS: u16 = 2;
/// Rows of the rule above the footer and the footer.
const BOTTOM_ROWS: u16 = 2;
/// Columns of the name of a setting.
const NAME_WIDTH: usize = 18;
/// Maximum columns shown for the chain name text field.
const CHAIN_NAME_INPUT_WIDTH: usize = 36;
/// Maximum inline options shown horizontally before switching to a compact vertical slice.
const MAX_INLINE_OPTIONS: usize = 6;
/// Visible rows in a vertical option slice when a selector has many choices (e.g. many accounts).
const VERTICAL_OPTIONS_WINDOW: usize = 5;

/// Every key of the screen.
const KEYS: &[(&str, &str)] = &[
    ("1-6", "jump to a top tab"),
    ("↑↓ / j k", "move between rows"),
    ("enter / space", "lock selector or edit custom chain"),
    (
        "←→ / h l",
        "cycle locked selector options (← backs out when unlocked)",
    ),
    ("n / d", "new global chain / delete custom chain"),
    ("Home / End", "first / last row"),
    ("? / esc", "close help or go back"),
    ("q / ctrl+c", "quit"),
];

/// Everything one frame of the routing screen is drawn from.
pub(in crate::tui) struct RoutingFrame<'a> {
    pub(in crate::tui) state: &'a RoutingState,
    pub(in crate::tui) theme: &'a Theme,
}

impl RoutingFrame<'_> {
    pub(in crate::tui) fn render(&self, frame: &mut Frame<'_>, area: Rect) {
        let block = panel(" Routing ".to_owned(), true, self.theme).border_style(self.theme.line());
        let inner = render_tab_bar(frame, block.inner(area), MainTab::Settings, self.theme);
        frame.render_widget(block, area);
        let [body, notice, bottom] = Layout::vertical([
            Constraint::Min(0),
            Constraint::Length(NOTICE_ROWS),
            Constraint::Length(BOTTOM_ROWS),
        ])
        .areas(inner);
        let body_area = padded(body);
        let lines = match &self.state.view {
            None => Vec::new(),
            Some(view) if self.state.editor.is_some() || self.state.deletion.is_some() => {
                self.overlay_lines(view, usize::from(body_area.height))
            }
            Some(view) => self.unified_lines(
                view,
                usize::from(body_area.height),
                usize::from(body_area.width),
            ),
        };
        frame.render_widget(Paragraph::new(lines), body_area);
        if let Some(text) = &self.state.notice {
            let paragraph = Paragraph::new(Line::styled(text.clone(), self.theme.ink()))
                .wrap(Wrap { trim: true });
            frame.render_widget(paragraph, padded(notice));
        }
        self.render_footer(frame, bottom);
        if self.state.help {
            render_keys(frame, area, KEYS, self.theme);
        }
    }

    fn unified_lines(&self, view: &RoutingView, height: usize, width: usize) -> Vec<Line<'static>> {
        let named = |prefix: &str, path: &str| {
            let room = width.saturating_sub(prefix.chars().count());
            format!("{prefix}{}", truncate_middle_path(path, room))
        };
        let mut lines: Vec<Line<'static>> = vec![
            Line::styled(
                named("PROJECT (this folder)  ", &view.directory),
                self.theme.heading(),
            ),
            Line::styled(
                named(
                    if view.file_exists {
                        "writes .toly.toml: "
                    } else {
                        "creates .toly.toml: "
                    },
                    &view.file,
                ),
                self.theme.muted(),
            ),
        ];

        let rows = view.rows();
        let mut selected_line = 0usize;
        let mut printed_queues_heading = false;
        let mut printed_chains_heading = false;

        for (idx, &row) in rows.iter().enumerate() {
            let selected = idx == self.state.cursor;
            let locked = self.state.locked.as_ref().filter(|l| l.row == row);

            match row {
                RoutingRow::GlobalPolicy => {
                    lines.push(Line::raw(""));
                    lines.push(Line::styled(
                        "GLOBAL (every project · config.toml)",
                        self.theme.heading(),
                    ));
                }
                RoutingRow::Preferred(_) if !printed_queues_heading => {
                    printed_queues_heading = true;
                    lines.push(Line::raw(""));
                    lines.push(Line::styled(
                        "SELECTION QUEUES (live order · project prefer writes .toly.toml)",
                        self.theme.heading(),
                    ));
                }
                RoutingRow::Chain(_) | RoutingRow::NewChain if !printed_chains_heading => {
                    printed_chains_heading = true;
                    lines.push(Line::raw(""));
                    lines.push(Line::styled(
                        "FALLBACK CHAINS (global · config.toml)",
                        self.theme.heading(),
                    ));
                }
                _ => {}
            }

            if selected {
                selected_line = lines.len();
            }
            lines.push(self.render_row(view, row, selected, locked));

            if let Some(locked) = locked {
                self.push_locked_options(&mut lines, locked, width);
            }
            if let RoutingRow::Preferred(pref_idx) = row
                && let Some(pref) = view.preferences.get(pref_idx)
                && let Some(queue) = view.queue_for(pref.provider)
            {
                lines.push(self.queue_line(queue, width));
            }
        }

        if view.file_exists {
            lines.push(Line::raw(""));
            lines.push(Line::styled(
                "Project edits rewrite .toly.toml; global edits write config.toml.",
                self.theme.muted(),
            ));
        }

        let shown = height.max(1);
        let first = scroll_offset(selected_line, shown);
        lines.into_iter().skip(first).take(shown).collect()
    }

    fn render_row(
        &self,
        view: &RoutingView,
        row: RoutingRow,
        selected: bool,
        locked: Option<&LockedRoutingSelector>,
    ) -> Line<'static> {
        let marker = if selected { "> " } else { "  " };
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
                let style = if locked.is_some() {
                    self.theme.accent().add_modifier(Modifier::BOLD)
                } else if selected {
                    self.theme.selected()
                } else {
                    self.theme.ink()
                };
                Line::from(vec![
                    Span::styled(
                        format!("{marker}{name:<NAME_WIDTH$}"),
                        if selected {
                            self.theme.selected()
                        } else {
                            self.theme.ink()
                        },
                    ),
                    Span::styled(sel, style),
                ])
            }
            RoutingRow::Chain(idx) => {
                let Some(chain) = view.chains.get(idx) else {
                    return Line::raw("");
                };
                let targets = if chain.targets.is_empty() {
                    "no enabled account".to_owned()
                } else {
                    chain.targets.join(" ▶ ")
                };
                let badge = if chain.built_in {
                    " (built-in)"
                } else {
                    "  [ Edit ]"
                };
                let badge_style = if chain.built_in {
                    self.theme.muted()
                } else if selected {
                    self.theme.selected()
                } else {
                    self.theme.accent()
                };
                let base_style = if selected {
                    self.theme.selected()
                } else {
                    self.theme.ink()
                };
                Line::from(vec![
                    Span::styled(format!("{marker}{}: ", chain.name), base_style),
                    Span::styled(targets, base_style),
                    Span::styled(badge, badge_style),
                ])
            }
            RoutingRow::NewChain => {
                let style = if selected {
                    self.theme.selected()
                } else {
                    self.theme.accent()
                };
                Line::styled(format!("{marker}[ + New global chain ]"), style)
            }
        }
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
            let mark = if at == locked.cursor { "> " } else { "  " };
            let style = if at == locked.cursor {
                self.theme.selected()
            } else {
                self.theme.muted()
            };
            lines.push(Line::styled(format!("    {mark}{label}{now}"), style));
        }
    }

    fn queue_line(&self, queue: &ProviderQueue, width: usize) -> Line<'static> {
        if queue.entries.is_empty() {
            return Line::styled("    (no accounts)", self.theme.muted());
        }
        let mut spans = vec![Span::raw("    ")];
        let mut used = 4usize;
        for (idx, entry) in queue.entries.iter().enumerate() {
            if idx > 0 {
                let sep = " ──▶ ";
                if used + sep.chars().count() + 8 > width {
                    spans.push(Span::styled(
                        format!(" (+{} more)", queue.entries.len() - idx),
                        self.theme.muted(),
                    ));
                    break;
                }
                spans.push(Span::styled(sep, self.theme.muted()));
                used += sep.chars().count();
            }
            let star = if entry.preferred { "★" } else { "" };
            let chunk = format!("{} {star}{} {}", idx + 1, entry.id, entry.status);
            let style = if entry.available {
                if idx == 0 {
                    self.theme.leaf()
                } else {
                    self.theme.ink()
                }
            } else {
                self.theme.danger()
            };
            used += chunk.chars().count();
            spans.push(Span::styled(chunk, style));
        }
        Line::from(spans)
    }

    /// The chain editor or the question about deleting a chain.
    fn overlay_lines(&self, view: &RoutingView, rows: usize) -> Vec<Line<'static>> {
        if let Some(editor) = &self.state.editor {
            return self.editor_lines(editor, rows);
        }
        let Some((name, delete)) = &self.state.deletion else {
            return Vec::new();
        };
        let mut lines = vec![
            Line::styled(
                format!("Delete global chain: {name}  (config.toml)"),
                self.theme.heading(),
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
            *delete,
            "Delete global chain from config.toml",
        ));
        lines
    }

    fn editor_lines(&self, editor: &ChainEditor, rows: usize) -> Vec<Line<'static>> {
        let title = if editor.new {
            "New global chain (config.toml)"
        } else {
            "Edit global chain (config.toml)"
        };
        if editor.naming {
            let shown = editor.name.visible_window(CHAIN_NAME_INPUT_WIDTH, true);
            return vec![
                Line::styled(title, self.theme.heading()),
                Line::styled(
                    "Global edit: saved under fallback_chains in config.toml.",
                    self.theme.muted(),
                ),
                Line::raw(""),
                Line::raw(format!("name  [{shown}]")).style(self.theme.selected()),
            ];
        }
        let mut lines = vec![
            Line::styled(
                format!("{title}: {}", editor.name.as_str()),
                self.theme.heading(),
            ),
            Line::raw(""),
        ];
        let shown = rows.saturating_sub(lines.len()).max(1);
        if let Some(cursor) = editor.adding {
            lines[1] = Line::styled("Add a target (global chain)", self.theme.muted());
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
        } else if editor.targets.is_empty() {
            lines.push(Line::raw("No target yet. Press a to add one."));
        } else {
            let first = scroll_offset(editor.cursor, shown);
            lines.extend(
                editor
                    .targets
                    .iter()
                    .enumerate()
                    .skip(first)
                    .take(shown)
                    .map(|(at, target)| {
                        choice_line(
                            self.theme,
                            at == editor.cursor,
                            &format!("{}  {target}", at + 1),
                        )
                    }),
            );
        }
        lines
    }

    fn render_footer(&self, frame: &mut Frame<'_>, area: Rect) {
        let editor_keys = self.state.editor.as_ref().map(|editor| {
            let keys: &[(&str, &str)] = if editor.naming {
                &[
                    ("type", "name"),
                    ("ctrl+u", "clear"),
                    ("enter", "next"),
                    ("esc", "discard"),
                ]
            } else if editor.adding.is_some() {
                &[("↑↓", "choose"), ("enter", "add"), ("esc", "cancel")]
            } else {
                &[
                    ("a", "add"),
                    ("d", "remove"),
                    ("K/J", "move"),
                    ("enter", "save global"),
                    ("esc", "discard"),
                ]
            };
            keys
        });
        let keys: &[(&str, &str)] = if let Some(keys) = editor_keys {
            keys
        } else if let Some((_, delete)) = self.state.deletion {
            if delete {
                &[
                    ("↑↓", "choose"),
                    ("enter", "delete global"),
                    ("esc", "cancel"),
                ]
            } else {
                &[("↑↓", "choose"), ("enter", "cancel"), ("esc", "cancel")]
            }
        } else if let Some(locked) = &self.state.locked {
            if locked.row.is_global() {
                &[
                    ("←→", "cycle"),
                    ("enter", "save global"),
                    ("esc", "restore"),
                ]
            } else {
                &[
                    ("←→", "cycle"),
                    ("enter", "save project"),
                    ("esc", "restore"),
                ]
            }
        } else {
            &[
                ("↑↓", "move"),
                ("enter", "edit"),
                ("n", "new chain"),
                ("d", "delete chain"),
                ("?", "help"),
                ("←/esc", "back"),
            ]
        };
        render_footer(frame, area, keys, self.theme);
    }
}

/// The name of a selector row and its current value.
fn described(view: &RoutingView, row: RoutingRow) -> (String, String) {
    match row {
        RoutingRow::ProjectPolicy => (
            "policy".to_owned(),
            view.project_policy.map_or_else(
                || format!("inherit ({})", view.global_policy),
                |policy| policy.to_string(),
            ),
        ),
        RoutingRow::ProjectChain => (
            "chain".to_owned(),
            view.project_chain
                .as_ref()
                .map_or_else(|| "none".to_owned(), ToString::to_string),
        ),
        RoutingRow::Preferred(at) => {
            view.preferences
                .get(at)
                .map_or_else(Default::default, |preference| {
                    (
                        format!("prefer {}", preference.provider),
                        preference
                            .current
                            .as_ref()
                            .map_or_else(|| "none".to_owned(), ToString::to_string),
                    )
                })
        }
        RoutingRow::GlobalPolicy => ("global policy".to_owned(), view.global_policy.to_string()),
        RoutingRow::Chain(_) | RoutingRow::NewChain => Default::default(),
    }
}
