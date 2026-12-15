//! Drawing the doctor screen inside the 80x24 minimum.

use super::{DoctorFocus, DoctorState};
use crate::doctor::{CheckItem, CheckLevel};
use crate::tui::theme::Theme;
use crate::tui::view::{
    MainTab, TWO_TRACK_MIN_WIDTH, choice_line, format_updated_ago, panel, render_footer,
    render_keys, render_tab_bar, truncate_end, wrapped_line_count,
};
use ratatui::Frame;
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::style::Style;
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Borders, Paragraph, Wrap};

/// Minimum/maximum rows of the stacked detail pane below the findings list.
const MIN_DETAIL_ROWS: u16 = 8;
const MAX_DETAIL_ROWS: u16 = 16;
/// Rows of the rule above the footer and the footer.
const BOTTOM_ROWS: u16 = 2;
/// Columns of what a finding is about.
const SUBJECT_WIDTH: usize = 16;

/// Every key of the screen.
const KEYS: &[(&str, &str)] = &[
    ("1-6", "jump to a top tab"),
    ("↑↓ / j k", "select finding (or scroll focused detail)"),
    ("→ / enter", "focus detail pane"),
    ("← / esc", "back to findings, or focus top tabs"),
    ("J K, PgUp/Dn", "scroll detail pane"),
    ("Tab", "switch section"),
    ("Home / End", "first or last finding / top or bottom"),
    ("r", "check again"),
    ("/", "command palette"),
    ("? / esc", "close this help"),
    ("q / ctrl+c", "quit"),
];

/// Everything one frame of the doctor screen is drawn from.
pub(in crate::tui) struct DoctorFrame<'a> {
    pub(in crate::tui) state: &'a DoctorState,
    pub(in crate::tui) theme: &'a Theme,
}

const fn tag(level: CheckLevel) -> &'static str {
    match level {
        CheckLevel::Error => "error",
        CheckLevel::Warn => "warn",
        CheckLevel::Ok => "ok",
    }
}

impl DoctorFrame<'_> {
    pub(in crate::tui) fn render(&self, frame: &mut Frame<'_>, area: Rect) {
        let block = panel(String::new(), true, self.theme).border_style(self.theme.line());
        let inner = render_tab_bar(frame, block.inner(area), MainTab::Doctor, self.theme);
        frame.render_widget(block, area);
        let [body, bottom] =
            Layout::vertical([Constraint::Min(0), Constraint::Length(BOTTOM_ROWS)]).areas(inner);
        let padded = |rect: Rect| {
            let [_, mid, _] = Layout::horizontal([
                Constraint::Length(2),
                Constraint::Fill(1),
                Constraint::Length(1),
            ])
            .areas(rect);
            mid
        };
        let findings = self.state.findings.as_deref();
        if let Some(findings) = findings {
            let (list, detail) = if area.width >= TWO_TRACK_MIN_WIDTH {
                let [list, _, detail] = Layout::horizontal([
                    Constraint::Percentage(48),
                    Constraint::Length(1),
                    Constraint::Min(0),
                ])
                .areas(body);
                (list, detail)
            } else {
                let detail_rows = (body.height / 2).clamp(MIN_DETAIL_ROWS, MAX_DETAIL_ROWS);
                let [list, detail] =
                    Layout::vertical([Constraint::Min(0), Constraint::Length(detail_rows)])
                        .areas(body);
                (list, detail)
            };
            let list_area = padded(list);
            let rows = usize::from(list_area.height).max(1);
            let width = usize::from(list_area.width);
            frame.render_widget(Paragraph::new(self.lines(findings, rows, width)), list_area);
            if let Some(finding) = findings.get(self.state.line) {
                self.render_detail(frame, detail, finding);
            }
        }
        let keys: &[(&str, &str)] = match self.state.focus {
            DoctorFocus::List => &[
                ("Enter", "Read finding"),
                ("Tab", "Section"),
                ("r", "Recheck"),
            ],
            DoctorFocus::Detail => &[("↑↓", "Scroll"), ("Tab", "Section"), ("r", "Recheck")],
        };
        render_footer(frame, bottom, keys, self.theme);
        if self.state.help {
            render_keys(frame, area, KEYS, self.theme);
        }
    }

    fn style_of(&self, level: CheckLevel) -> Style {
        match level {
            CheckLevel::Error => self.theme.danger(),
            CheckLevel::Warn => self.theme.warn(),
            CheckLevel::Ok => self.theme.leaf(),
        }
    }

    /// The findings around the selected one, as many as `rows` hold.
    fn lines(&self, findings: &[CheckItem], rows: usize, width: usize) -> Vec<Line<'static>> {
        let passed = findings
            .iter()
            .filter(|finding| finding.level == CheckLevel::Ok)
            .count();
        let passed_start = findings
            .iter()
            .position(|finding| finding.level == CheckLevel::Ok);
        let mut entries: Vec<(usize, Option<&CheckItem>)> = Vec::new();
        for (at, finding) in findings.iter().enumerate() {
            if Some(at) == passed_start {
                entries.push((at, None));
            }
            if finding.level != CheckLevel::Ok || self.state.passed_expanded {
                entries.push((at, Some(finding)));
            }
        }
        let selected_pos = entries
            .iter()
            .position(|(at, _)| *at == self.state.line)
            .unwrap_or(0);
        let first = selected_pos.saturating_sub(rows.saturating_sub(1));
        entries
            .into_iter()
            .enumerate()
            .skip(first)
            .take(rows)
            .map(|(_, (at, finding))| {
                if finding.is_none() {
                    let marker = if at == self.state.line { "▾" } else { "▸" };
                    let label = format!("{marker} ✓ {passed} checks passed");
                    return choice_line(self.theme, at == self.state.line, &label);
                }
                let finding = finding.expect("ordinary finding");
                let selected = at == self.state.line;
                let subject = if finding.subject.chars().count() > SUBJECT_WIDTH {
                    let mut clipped: String = finding
                        .subject
                        .chars()
                        .take(SUBJECT_WIDTH.saturating_sub(1))
                        .collect();
                    clipped.push('…');
                    clipped
                } else {
                    finding.subject.clone()
                };
                let full = format!(
                    "{:<6}{:<SUBJECT_WIDTH$} {}",
                    tag(finding.level),
                    subject,
                    finding.message
                );
                let text = if width > 2 {
                    truncate_end(&full, width.saturating_sub(2))
                } else {
                    full
                };
                let line = choice_line(self.theme, selected, &text);
                if selected {
                    line
                } else {
                    line.style(self.style_of(finding.level))
                }
            })
            .collect()
    }

    /// The selected finding in full, scrollable when its wrapped text exceeds the detail pane.
    fn render_detail(&self, frame: &mut Frame<'_>, area: Rect, finding: &CheckItem) {
        let [rule, body] =
            Layout::vertical([Constraint::Length(1), Constraint::Min(0)]).areas(area);
        let mut lines = Vec::new();
        if let Some(updated_at) = self.state.updated_at {
            lines.push(Line::styled(
                format!(
                    "Checked {}",
                    format_updated_ago(updated_at, self.state.refreshing)
                ),
                self.theme.muted(),
            ));
        }
        lines.push(Line::from(vec![
            Span::styled(
                format!("{} ", tag(finding.level)),
                self.style_of(finding.level),
            ),
            Span::styled(finding.subject.clone(), self.theme.heading()),
        ]));
        for part in finding.message.split('\n') {
            lines.push(Line::raw(part.to_owned()));
        }
        if let Some(advice) = finding.advice {
            for part in advice.split('\n') {
                lines.push(Line::styled(part.to_owned(), self.theme.accent()));
            }
        }
        let [_, padded, _] = Layout::horizontal([
            Constraint::Length(2),
            Constraint::Fill(1),
            Constraint::Length(1),
        ])
        .areas(body);
        let total_rows = wrapped_line_count(&lines, padded.width);
        let paragraph = Paragraph::new(lines).wrap(Wrap { trim: false });
        let visible_rows = usize::from(padded.height);
        let max_scroll = total_rows.saturating_sub(visible_rows);
        self.state.detail_max_scroll.set(Some(max_scroll));
        let clamped_scroll = self.state.detail_scroll.get().min(max_scroll);
        self.state.detail_scroll.set(clamped_scroll);
        let scroll = u16::try_from(clamped_scroll).unwrap_or(u16::MAX);

        let detail_focused = self.state.focus == DoctorFocus::Detail;
        let rule_style = if detail_focused {
            self.theme.accent()
        } else {
            self.theme.line()
        };
        let mut divider = Block::default()
            .borders(Borders::TOP)
            .border_style(rule_style);
        if max_scroll > 0 {
            let start_row = clamped_scroll + 1;
            let end_row = (clamped_scroll + visible_rows).min(total_rows);
            let focus_tag = if detail_focused { " [focused]" } else { "" };
            divider = divider.title(Span::styled(
                format!(" detail{focus_tag} {start_row}-{end_row}/{total_rows} (J/K or PgUp/Dn) "),
                if detail_focused {
                    self.theme.heading()
                } else {
                    self.theme.muted()
                },
            ));
        } else if detail_focused {
            divider = divider.title(Span::styled(" detail [focused] ", self.theme.heading()));
        }
        frame.render_widget(divider, rule);
        frame.render_widget(paragraph.scroll((scroll, 0)), padded);
    }
}
