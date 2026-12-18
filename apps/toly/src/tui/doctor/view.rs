//! Drawing the doctor screen across responsive terminal sizes.

use super::{DoctorFocus, DoctorRow, DoctorState};
use crate::doctor::{CheckItem, CheckLevel};
use crate::tui::theme::{Theme, ThemeRole};
use crate::tui::view::{
    BodyTracks, FooterBehavior, ResponsiveShellSpec, ShellHints, ShellStatus, SpanningBands,
    TWO_TRACK_MIN_WIDTH, TrackOrder, choice_line, clip_line_cells, display_width, fit_cells,
    format_updated_ago, render_keys, render_responsive_shell, wrap_prose, wrapped_line_count,
};
use ratatui::Frame;
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::style::Style;
use ratatui::text::{Line, Span};
use ratatui::widgets::{Paragraph, Wrap};

/// Columns of what a finding is about.
const SUBJECT_WIDTH: usize = 16;

/// Every key of the screen.
const KEYS: &[(&str, &str)] = &[
    ("1-6", "jump to a top tab"),
    ("↑↓ / j k", "select finding (or scroll focused detail)"),
    ("→ / enter", "read finding or expand passed checks"),
    ("← / esc", "back to findings, or back to previous screen"),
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
        let rows = self.state.visible_rows();
        let on_toggle = matches!(rows.get(self.state.line), Some(DoctorRow::PassedToggle(_)));
        let has_findings = self.state.findings.is_some();
        let compact = area.width < TWO_TRACK_MIN_WIDTH;
        let selected_action =
            if !has_findings || (compact && self.state.focus == DoctorFocus::Detail) {
                None
            } else if on_toggle {
                Some(if self.state.passed_expanded {
                    "Collapse"
                } else {
                    "Expand"
                })
            } else {
                Some("Read finding")
            };
        let secondary: &[(&str, &str)] = match (has_findings, self.state.focus) {
            (true, DoctorFocus::List) if !compact => &[("Tab", "Section"), ("r", "Recheck")],
            (true, DoctorFocus::Detail) => &[("↑↓", "Scroll"), ("r", "Recheck")],
            _ => &[("r", "Recheck")],
        };
        let status = if self.state.refreshing && has_findings {
            Some(ShellStatus {
                text: "Checked refreshing...",
                role: ThemeRole::Supporting,
            })
        } else {
            None
        };
        let content_rows = u16::try_from(rows.len().max(1) * 2).unwrap_or(u16::MAX);
        let spec = ResponsiveShellSpec {
            title: "Toly / Settings / Doctor",
            title_right: None,
            context: "Local checks, cached",
            selected_action,
            hints: ShellHints {
                esc_label: Some("Back"),
                menu: true,
                help: true,
                secondary,
                override_mode: None,
            },
            status,
            tracks: BodyTracks::TwoTracks(TrackOrder::WiderFirst),
            bands: SpanningBands::default(),
            footer: FooterBehavior::Responsive { content_rows },
        };
        let Some(regions) = render_responsive_shell(frame, area, &spec, self.theme) else {
            return;
        };

        if self.state.findings.is_none() {
            let line = Line::styled("  Checking...", self.theme.muted());
            frame.render_widget(Paragraph::new(vec![line]), regions.primary);
        } else if let Some(preview) = regions.preview {
            let list_rows = usize::from(regions.primary.height).max(1);
            let list_width = usize::from(regions.primary.width);
            frame.render_widget(
                Paragraph::new(self.lines(&rows, list_rows, list_width)),
                regions.primary,
            );
            if let Some(finding) = self.state.selected_finding() {
                self.render_detail(frame, preview, finding);
            }
        } else if self.state.focus == DoctorFocus::Detail {
            if let Some(finding) = self.state.selected_finding() {
                self.render_detail(frame, regions.primary, finding);
            }
        } else {
            let list_rows = usize::from(regions.primary.height).max(1);
            let list_width = usize::from(regions.primary.width);
            frame.render_widget(
                Paragraph::new(self.lines(&rows, list_rows, list_width)),
                regions.primary,
            );
        }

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

    /// The visible findings around the selected one, spaced cleanly when height allows.
    fn lines(&self, rows: &[DoctorRow<'_>], max_rows: usize, width: usize) -> Vec<Line<'static>> {
        let has_problems = rows.iter().any(|row| {
            matches!(
                row,
                DoctorRow::Item(item) if item.level != CheckLevel::Ok
            )
        });
        let spaced = rows.len() * 2 <= max_rows;
        let capacity = if spaced {
            max_rows.div_ceil(2)
        } else {
            max_rows
        }
        .max(1);
        let first = self.state.line.saturating_sub(capacity.saturating_sub(1));
        let mut out = Vec::new();
        if !has_problems && first == 0 {
            out.push(Line::styled("  No problems found.", self.theme.leaf()));
            if spaced {
                out.push(Line::raw(""));
            }
        }
        for (idx, row) in rows.iter().enumerate().skip(first).take(capacity) {
            let selected = idx == self.state.line;
            let line = match row {
                DoctorRow::PassedToggle(passed) => {
                    let chevron = if self.state.passed_expanded {
                        "▾"
                    } else {
                        "▸"
                    };
                    let label = format!("{chevron} ✓ {passed} checks passed");
                    let rendered = choice_line(self.theme, selected, &label);
                    if selected {
                        rendered
                    } else {
                        rendered.style(self.theme.leaf())
                    }
                }
                DoctorRow::Item(finding) => {
                    let subject = fit_cells(&finding.subject, SUBJECT_WIDTH);
                    let full = format!(
                        "{:<6}{:<SUBJECT_WIDTH$} {}",
                        tag(finding.level),
                        subject,
                        finding.message
                    );
                    let text = if width > 2 {
                        fit_cells(&full, width.saturating_sub(2))
                    } else {
                        full
                    };
                    let rendered = choice_line(self.theme, selected, &text);
                    if selected {
                        rendered
                    } else {
                        rendered.style(self.style_of(finding.level))
                    }
                }
            };
            out.push(clip_line_cells(&line, width));
            if spaced && out.len() < max_rows {
                out.push(Line::raw(""));
            }
        }
        out.truncate(max_rows);
        out
    }

    /// The selected finding in full, scrollable when its wrapped text exceeds the detail pane.
    fn render_detail(&self, frame: &mut Frame<'_>, area: Rect, finding: &CheckItem) {
        if area.width == 0 || area.height == 0 {
            return;
        }
        let [header_area, body_area] =
            Layout::vertical([Constraint::Length(1), Constraint::Min(0)]).areas(area);
        let width = usize::from(area.width);
        let detail_focused = self.state.focus == DoctorFocus::Detail;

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
        lines.push(Line::raw(""));
        for part in finding.message.split('\n') {
            for wrapped in wrap_prose(part, width) {
                lines.push(Line::raw(wrapped));
            }
        }
        if let Some(advice) = finding.advice {
            lines.push(Line::raw(""));
            for part in advice.split('\n') {
                for wrapped in wrap_prose(part, width) {
                    lines.push(Line::styled(wrapped, self.theme.accent()));
                }
            }
        }

        let total_rows = wrapped_line_count(&lines, body_area.width);
        let visible_rows = usize::from(body_area.height);
        let max_scroll = total_rows.saturating_sub(visible_rows);
        self.state.detail_max_scroll.set(Some(max_scroll));
        let clamped_scroll = self.state.detail_scroll.get().min(max_scroll);
        self.state.detail_scroll.set(clamped_scroll);
        let scroll = u16::try_from(clamped_scroll).unwrap_or(u16::MAX);

        let heading_suffix = if max_scroll > 0 {
            let start_row = clamped_scroll + 1;
            let end_row = (clamped_scroll + visible_rows).min(total_rows);
            let focus_tag = if detail_focused { " [focused]" } else { "" };
            format!(" detail{focus_tag} {start_row}-{end_row}/{total_rows}")
        } else if detail_focused {
            " detail [focused]".to_owned()
        } else {
            String::new()
        };
        let title = fit_cells(&finding.subject, width.saturating_sub(4));
        let rule_len =
            width.saturating_sub(display_width(&title) + display_width(&heading_suffix) + 2);
        let header_line = Line::from(vec![
            Span::styled(title, self.theme.heading()),
            Span::raw("  "),
            Span::styled(
                "─".repeat(rule_len),
                if detail_focused {
                    self.theme.accent()
                } else {
                    self.theme.line()
                },
            ),
            Span::styled(
                heading_suffix,
                if detail_focused {
                    self.theme.heading()
                } else {
                    self.theme.muted()
                },
            ),
        ]);
        frame.render_widget(
            Paragraph::new(clip_line_cells(&header_line, width)),
            header_area,
        );
        let paragraph = Paragraph::new(lines).wrap(Wrap { trim: false });
        frame.render_widget(paragraph.scroll((scroll, 0)), body_area);
    }
}
