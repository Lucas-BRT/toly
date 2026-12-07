//! Drawing the home inside the 80x24 minimum.

use super::HomeState;
use super::herd::{self, HERD_ROWS, Herd};
use super::model::{Action, AlertLevel, Entry, HomeModel};
use crate::tui::theme::Theme;
use crate::tui::view::{MainTab, render_keys, render_tab_bar, stage, truncate_project_line};
use ratatui::Frame;
use ratatui::layout::{Alignment, Constraint, Layout, Rect};
use ratatui::style::Modifier;
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, BorderType, Borders, Paragraph, Wrap};
use std::time::Duration;
use toly_mascot::Mascot;

/// Blank columns left of the prompt and the suggestions.
const INDENT: u16 = 6;
/// Width of a line's label before its detail.
const LABEL_WIDTH: usize = 29;
/// Rows of the prompt box.
const PROMPT_ROWS: u16 = 3;
/// Rows for the answer to a choice or the progress of a probe.
const NOTICE_ROWS: u16 = 2;
/// Rows above the project line at the minimum size, which larger terminals centre.
const STAGE_ROWS: u16 = 17;
/// Rows of the project line, the rule above the footer and the footer.
const BOTTOM_ROWS: u16 = 3;
/// Minimum rows needed before drawing top/bottom scroll indicators.
const MIN_INDICATOR_ROWS: usize = 3;

/// Every key of the home.
const HELP_KEYS: &[(&str, &str)] = &[
    ("1-6", "jump to a top tab"),
    ("↑↓ / j k", "choose an action"),
    ("enter", "do the selected action"),
    ("←→ / h l", "select an account"),
    ("tab", "search accounts, actions and commands"),
    ("/", "command palette (tab completes)"),
    ("a / i", "add account / import installed CLIs"),
    ("o / r", "run options / probe quotas"),
    ("esc", "close search, reset account, or focus top tabs"),
    ("? / esc", "close this help"),
    ("q / ctrl+c", "quit"),
];

/// Everything one frame of the home is drawn from.
pub(in crate::tui) struct HomeFrame<'a> {
    pub(in crate::tui) state: &'a HomeState,
    pub(in crate::tui) model: &'a HomeModel,
    pub(in crate::tui) theme: &'a Theme,
    pub(in crate::tui) mascot: Mascot,
    /// Where routing is being asked from.
    pub(in crate::tui) project: &'a str,
    /// Progress or result of a probe.
    pub(in crate::tui) status: Option<&'a str>,
    /// Time since the interface opened, which the animations follow.
    pub(in crate::tui) elapsed: Duration,
}

impl HomeFrame<'_> {
    fn herd(&self) -> Herd<'_> {
        Herd {
            members: &self.model.herd,
            selected: self.state.member(self.model),
            scroll: self.state.scroll,
            mascot: self.mascot,
            now: self.elapsed,
        }
    }

    /// How long until the home changes by itself; `None` while the armadillos are hidden.
    pub(in crate::tui) fn next_change(&self) -> Option<Duration> {
        if self.state.typing || self.state.help {
            None
        } else {
            self.herd().next_change()
        }
    }

    pub(in crate::tui) fn render(&self, frame: &mut Frame<'_>, area: Rect) {
        let block = Block::default()
            .borders(Borders::ALL)
            .border_type(BorderType::Rounded)
            .border_style(self.theme.line())
            .title(Span::styled(" toly ", self.theme.heading()))
            .title(Line::raw(format!(" {} ", self.model.summary)).alignment(Alignment::Right));
        let inner = render_tab_bar(frame, block.inner(area), MainTab::Home, self.theme);
        frame.render_widget(block, area);
        // The lines take the rows of the notice while there is nothing to say.
        let notice_rows = if self.state.notice.is_none() && self.status.is_none() {
            0
        } else {
            NOTICE_ROWS
        };
        let [content, bottom] =
            Layout::vertical([Constraint::Min(0), Constraint::Length(BOTTOM_ROWS)]).areas(inner);
        let mut middle = stage(content, STAGE_ROWS);
        if self.state.typing {
            // The prompt stays where the screen starts, and the matches get every row below.
            middle.height = content.bottom().saturating_sub(middle.y);
        }
        let [body, notice] =
            Layout::vertical([Constraint::Min(0), Constraint::Length(notice_rows)]).areas(middle);
        if self.state.typing {
            self.render_search(frame, body);
        } else {
            self.render_rest(frame, body);
        }
        self.render_notice(frame, notice);
        self.render_bottom(frame, bottom);
        if self.state.help {
            render_keys(frame, area, HELP_KEYS, self.theme);
        }
    }

    /// The armadillos and the grouped action menu (RECOMMENDED / PROBLEM / ACCOUNTS).
    fn render_rest(&self, frame: &mut Frame<'_>, area: Rect) {
        let selected = self.state.member(self.model);
        let raw_banner = self.model.banner(selected, self.state.account.is_some());
        // Avoid repeating a problem alert in the top banner when the dedicated problem line
        // already displays it below the mascots.
        let banner = raw_banner
            .filter(|(level, _)| !(self.model.problem.is_some() && *level >= AlertLevel::Warn));
        let alert_rows = u16::from(banner.is_some());
        let sprites_rows = if self.model.herd.is_empty() {
            0
        } else {
            HERD_ROWS
        };
        let [alert, sprites, lines] = Layout::vertical([
            Constraint::Length(alert_rows),
            Constraint::Length(sprites_rows),
            Constraint::Min(0),
        ])
        .areas(area);
        if let Some((level, text)) = banner {
            let (formatted, style) = match level {
                AlertLevel::Danger => (
                    format!("! {text}"),
                    self.theme.danger().add_modifier(Modifier::BOLD),
                ),
                AlertLevel::Warn => (
                    format!("! {text}"),
                    self.theme.warn().add_modifier(Modifier::BOLD),
                ),
                AlertLevel::Notice => (format!("( {text} )"), self.theme.accent()),
                AlertLevel::Info => (format!("( {text} )"), self.theme.muted()),
            };
            frame.render_widget(
                Paragraph::new(Line::styled(formatted, style)).centered(),
                alert,
            );
        }
        if !self.model.herd.is_empty() {
            self.herd().render(sprites, self.theme, frame.buffer_mut());
        }
        let entries = self.state.lines(self.model);
        if self.model.herd.is_empty() {
            self.render_lines(frame, lines, &entries, false);
        } else {
            self.render_home_body(frame, lines, &entries);
        }
    }

    /// Highlighted recommendation line with inline actions, one problem line with fix button,
    /// and compact secondary account actions.
    fn render_home_body(&self, frame: &mut Frame<'_>, area: Rect, entries: &[&Entry]) {
        let list_area = indented(area);
        let list_width = usize::from(list_area.width);
        let selected = self.state.member(self.model);
        let mut lines: Vec<Line<'static>> = Vec::new();
        let mut selected_row = 0usize;

        // 1. Highlighted recommendation line (`★ RUN <id> · <quota>` or `no account ready`).
        let primary_count = entries
            .iter()
            .take_while(|e| e.section == "RECOMMENDED")
            .count();
        lines.push(self.recommendation_line(selected, primary_count > 0, list_width));

        // 2. Inline primary actions (`[ Run ]  [ Continue last ]  [ Options… ]`).
        if primary_count > 0 {
            if self.state.selected < primary_count {
                selected_row = lines.len();
            }
            lines.push(self.inline_primary_buttons(&entries[..primary_count]));
        }

        // 3. Single problem line with inline fix button (shown once here, never duplicated).
        let mut skip_index: Option<usize> = None;
        if let Some(problem) = &self.model.problem {
            let matching_idx = entries
                .iter()
                .enumerate()
                .find(|(_, e)| e.section == "PROBLEM")
                .map(|(i, _)| i);
            let is_sel = matching_idx.is_some_and(|i| i == self.state.selected);
            if is_sel {
                selected_row = lines.len();
            }
            skip_index = matching_idx;
            lines.push(self.problem_line(problem, is_sel));
        }

        // 4. Compact remaining ACCOUNTS actions below.
        let mut printed_accounts_hdr = false;
        for (index, entry) in entries.iter().enumerate().skip(primary_count) {
            if skip_index == Some(index) || entry.section == "PROBLEM" {
                continue;
            }
            if !printed_accounts_hdr {
                printed_accounts_hdr = true;
                lines.push(Line::styled("  ACCOUNTS", self.theme.muted()));
            }
            let is_sel = index == self.state.selected;
            if is_sel {
                selected_row = lines.len();
            }
            let marker = if is_sel { "> " } else { "  " };
            let label: String = entry.label.chars().take(LABEL_WIDTH).collect();
            let prefix = format!("{marker}{label:<LABEL_WIDTH$} ");
            let detail_room = list_width.saturating_sub(prefix.chars().count());
            let detail = truncate(&entry.detail, detail_room);
            if is_sel {
                let text = format!("{prefix}{detail}");
                let pad = list_width.saturating_sub(text.chars().count());
                lines.push(Line::styled(
                    format!("{text}{}", " ".repeat(pad)),
                    self.theme.selected(),
                ));
            } else {
                lines.push(Line::from(vec![
                    Span::raw(prefix),
                    Span::styled(detail, self.theme.muted()),
                ]));
            }
        }

        let rows = usize::from(list_area.height);
        let shown = windowed_lines(lines, selected_row, rows, self.theme);
        frame.render_widget(Paragraph::new(shown), list_area);
    }

    fn recommendation_line(
        &self,
        selected: usize,
        has_run_action: bool,
        width: usize,
    ) -> Line<'static> {
        let Some(member) = self.model.herd.get(selected) else {
            return Line::raw("");
        };
        let total_pages = herd::pages(self.model.herd.len());
        let page_tag = if total_pages > 1 {
            format!(" [{}/{}]", self.state.scroll.page() + 1, total_pages)
        } else {
            String::new()
        };
        if !has_run_action {
            let mut spans = vec![
                Span::styled("  ★ RUN ", self.theme.muted().add_modifier(Modifier::BOLD)),
                Span::styled("no account ready", self.theme.muted()),
            ];
            if !page_tag.is_empty() {
                spans.push(Span::styled(page_tag, self.theme.muted()));
            }
            return Line::from(spans);
        }
        let detail = member
            .detail_extra
            .as_deref()
            .filter(|s| !s.is_empty())
            .unwrap_or(member.state);
        let prefix = format!("  ★ RUN {} · ", member.id);
        let detail_room = width
            .saturating_sub(prefix.chars().count() + page_tag.chars().count())
            .max(8);
        let mut spans = vec![
            Span::styled("  ★ RUN ", self.theme.leaf().add_modifier(Modifier::BOLD)),
            Span::styled(
                member.id.to_string(),
                self.theme.ink().add_modifier(Modifier::BOLD),
            ),
            Span::styled(" · ", self.theme.muted()),
            Span::styled(truncate(detail, detail_room), self.theme.ink()),
        ];
        if !page_tag.is_empty() {
            spans.push(Span::styled(page_tag, self.theme.muted()));
        }
        Line::from(spans)
    }

    fn inline_primary_buttons(&self, primary: &[&Entry]) -> Line<'static> {
        let mut spans = vec![Span::raw("  ")];
        for (idx, entry) in primary.iter().enumerate() {
            if idx > 0 {
                spans.push(Span::raw("  "));
            }
            let short = match &entry.action {
                Action::Login(_) => "Log in",
                Action::ResumeLast(_) => "Continue last",
                Action::Options(_) => "Options…",
                Action::Run(_) | Action::RunOn(_) => "Run",
                _ => entry.label.as_str(),
            };
            let selected = idx == self.state.selected;
            let text = if selected {
                format!("[ > {short} ]")
            } else {
                format!("[ {short} ]")
            };
            let style = if selected {
                self.theme.selected()
            } else if idx == 0 {
                self.theme.accent()
            } else {
                self.theme.ink()
            };
            spans.push(Span::styled(text, style));
        }
        Line::from(spans)
    }

    fn problem_line(&self, problem: &super::model::HomeProblem, selected: bool) -> Line<'static> {
        let btn = if selected {
            format!("[ > {} ]", problem.button)
        } else {
            format!("[ {} ]", problem.button)
        };
        let btn_style = if selected {
            self.theme.selected()
        } else {
            self.theme.warn().add_modifier(Modifier::BOLD)
        };
        Line::from(vec![
            Span::styled(
                format!("  ! {}  ", problem.text),
                self.theme.warn().add_modifier(Modifier::BOLD),
            ),
            Span::styled(btn, btn_style),
        ])
    }

    /// The prompt on top and every match under it.
    fn render_search(&self, frame: &mut Frame<'_>, area: Rect) {
        let [_, prompt, lines] = Layout::vertical([
            Constraint::Length(1),
            Constraint::Length(PROMPT_ROWS),
            Constraint::Min(0),
        ])
        .areas(area);
        self.render_prompt(frame, prompt);
        let found = self.model.search(&self.state.query);
        if found.is_empty() {
            let nothing = Line::styled("Nothing matches. esc clears.", self.theme.muted());
            frame.render_widget(Paragraph::new(nothing), indented(lines));
        } else {
            // The palette lists only commands, so it needs no section names.
            let sections = !self.state.query.starts_with('/');
            self.render_lines(frame, lines, &found, sections);
        }
    }

    /// Heading line for search results.
    fn recommended_heading(&self) -> Line<'static> {
        Line::styled("  RECOMMENDED", self.theme.heading())
    }

    fn render_prompt(&self, frame: &mut Frame<'_>, area: Rect) {
        let boxed = indented(area);
        let mut block = Block::default()
            .borders(Borders::ALL)
            .border_type(BorderType::Rounded)
            .border_style(if self.state.typing {
                self.theme.accent()
            } else {
                self.theme.line()
            });
        if self.state.typing {
            let label = if self.state.query.starts_with('/') {
                " Commands "
            } else {
                " Search "
            };
            block = block.title(Span::styled(label, self.theme.heading()));
        }
        let text = if self.state.typing {
            Line::styled(
                format!("> {}_", self.state.query),
                self.theme.ink().add_modifier(Modifier::BOLD),
            )
        } else {
            Line::styled("> press Tab to search, / for commands", self.theme.muted())
        };
        frame.render_widget(Paragraph::new(text).block(block), boxed);
    }

    /// Draws `entries`, with section names when `sections`, keeping the selection in view and
    /// indicating when more rows exist above or below so no action is silently clipped.
    fn render_lines(&self, frame: &mut Frame<'_>, area: Rect, entries: &[&Entry], sections: bool) {
        // Search results use the whole width; suggestions line up with the prompt.
        let list_area = if self.state.typing {
            Rect::new(
                area.x + 1,
                area.y,
                area.width.saturating_sub(1),
                area.height,
            )
        } else {
            indented(area)
        };
        let list_width = usize::from(list_area.width);
        let mut lines = Vec::new();
        let mut selected_row = 0;
        let mut section = "";
        for (index, entry) in entries.iter().enumerate() {
            if sections && entry.section != section {
                section = entry.section;
                if !self.state.typing && section == "RECOMMENDED" {
                    lines.push(self.recommended_heading());
                } else {
                    lines.push(Line::styled(format!("  {section}"), self.theme.muted()));
                }
            }
            let selected = index == self.state.selected;
            if selected {
                selected_row = lines.len();
            }
            let marker = if selected { "> " } else { "  " };
            let label: String = entry.label.chars().take(LABEL_WIDTH).collect();
            let prefix = format!("{marker}{label:<LABEL_WIDTH$} ");
            let detail_room = list_width.saturating_sub(prefix.chars().count());
            let detail = truncate(&entry.detail, detail_room);
            if selected {
                let text = format!("{prefix}{detail}");
                let pad = list_width.saturating_sub(text.chars().count());
                lines.push(Line::styled(
                    format!("{text}{}", " ".repeat(pad)),
                    self.theme.selected(),
                ));
            } else {
                lines.push(Line::from(vec![
                    Span::raw(prefix),
                    Span::styled(detail, self.theme.muted()),
                ]));
            }
        }
        let rows = usize::from(list_area.height);
        let shown = windowed_lines(lines, selected_row, rows, self.theme);
        frame.render_widget(Paragraph::new(shown), list_area);
    }

    fn render_notice(&self, frame: &mut Frame<'_>, area: Rect) {
        let Some(text) = self.state.notice.as_deref().or(self.status) else {
            return;
        };
        let paragraph = Paragraph::new(Line::styled(text.to_owned(), self.theme.ink()))
            .wrap(Wrap { trim: true });
        let padded = Rect::new(
            area.x + 1,
            area.y,
            area.width.saturating_sub(2),
            area.height,
        );
        frame.render_widget(paragraph, padded);
    }

    fn render_bottom(&self, frame: &mut Frame<'_>, area: Rect) {
        let [project, rule, footer] = Layout::vertical([
            Constraint::Length(1),
            Constraint::Length(1),
            Constraint::Length(1),
        ])
        .areas(area);
        frame.render_widget(
            Paragraph::new(Line::styled(
                format!(
                    " {}",
                    truncate_project_line(
                        self.project,
                        usize::from(project.width).saturating_sub(1)
                    )
                ),
                self.theme.muted(),
            )),
            project,
        );
        frame.render_widget(
            Block::default()
                .borders(Borders::TOP)
                .border_style(self.theme.line()),
            rule,
        );
        let enter_verb = self
            .state
            .lines(self.model)
            .get(self.state.selected)
            .map_or("open", |entry| entry.action.enter_label());
        let mut keys = if self.state.typing {
            let mut k = vec![("↑↓", "choose"), ("enter", enter_verb)];
            if self.state.query.starts_with('/') {
                k.push(("tab", "complete"));
            }
            k.push(("esc", "close"));
            k
        } else {
            let mut k = vec![("1-6", "tabs"), ("↑↓", "choose"), ("enter", enter_verb)];
            if self.model.herd.is_empty() {
                k.push(("a", "add"));
                k.push(("i", "import"));
            } else {
                k.push(("o", "options"));
            }
            k.extend([("/", "commands"), ("?", "help"), ("q", "quit")]);
            k
        };
        let spans: Vec<_> = keys
            .drain(..)
            .flat_map(|(key, action)| {
                [
                    Span::styled(format!(" {key} "), self.theme.heading()),
                    Span::raw(format!("{action} ")),
                ]
            })
            .collect();
        frame.render_widget(Paragraph::new(Line::from(spans)), footer);
    }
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
        out.push(Line::styled(format!("  ↓ {below} more"), theme.muted()));
    } else if selected_row >= total - edge_cap {
        let start = total - edge_cap;
        out.push(Line::styled(format!("  ↑ {start} above"), theme.muted()));
        out.extend(lines.into_iter().skip(start));
    } else {
        let content = rows - 2;
        let start = (selected_row + 1).saturating_sub(content);
        let end = start + content;
        out.push(Line::styled(format!("  ↑ {start} above"), theme.muted()));
        out.extend(lines.into_iter().skip(start).take(content));
        out.push(Line::styled(
            format!("  ↓ {} more", total - end),
            theme.muted(),
        ));
    }
    out
}

fn truncate(text: &str, max_chars: usize) -> String {
    if max_chars == 0 {
        return String::new();
    }
    if text.chars().count() > max_chars && max_chars > 1 {
        let mut out: String = text.chars().take(max_chars - 1).collect();
        out.push('\u{2026}');
        out
    } else {
        text.chars().take(max_chars).collect()
    }
}

/// `area` without the margin on both sides of the prompt.
fn indented(area: Rect) -> Rect {
    Rect::new(
        area.x.saturating_add(INDENT),
        area.y,
        area.width.saturating_sub(INDENT * 2),
        area.height,
    )
}
