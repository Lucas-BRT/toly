//! Responsive first-run checklist.
use super::WelcomeState;
use crate::ops::import::ImportSource;
use crate::tui::accounts::import::FormRow;
use crate::tui::theme::{Theme, ThemeRole};
use crate::tui::view::{
    BodyTracks, FooterBehavior, ResponsiveShellSpec, ShellHints, ShellStatus, SpanningBands,
    TrackOrder, render_responsive_shell,
};
use ratatui::{
    Frame,
    layout::Rect,
    text::Line,
    widgets::{Paragraph, Wrap},
};
use std::time::Duration;
use toly_mascot::Mascot;

pub(in crate::tui) struct WelcomeFrame<'a> {
    pub(in crate::tui) state: &'a WelcomeState,
    pub(in crate::tui) theme: &'a Theme,
    pub(in crate::tui) mascot: Mascot,
    pub(in crate::tui) elapsed: Duration,
}

impl WelcomeFrame<'_> {
    pub(in crate::tui) fn render(&self, frame: &mut Frame<'_>, area: Rect) {
        let _ = (self.mascot, self.elapsed);
        let status = self.state.notice.as_deref().map(|text| ShellStatus {
            text,
            role: ThemeRole::Attention,
        });
        let spec = ResponsiveShellSpec {
            title: "Toly / Welcome",
            title_right: None,
            context: "First-run setup",
            selected_action: Some(if self.state.scan_failed {
                if self.state.failure_add {
                    "Add"
                } else {
                    "Retry"
                }
            } else {
                match self.state.list.selected_form_row() {
                    FormRow::Submit => "Import",
                    FormRow::Candidate(_) => "Mark",
                    FormRow::AddAccount => "Add",
                    FormRow::Cancel => "Skip",
                }
            }),
            hints: ShellHints {
                esc_label: Some("Skip"),
                menu: false,
                help: false,
                secondary: &[("Ctrl-G", "Import"), ("Space", "Mark")],
                override_mode: None,
            },
            status,
            tracks: BodyTracks::TwoTracks(TrackOrder::NarrowerFirst),
            bands: SpanningBands::default(),
            footer: FooterBehavior::Responsive { content_rows: 16 },
        };
        let Some(regions) = render_responsive_shell(frame, area, &spec, self.theme) else {
            return;
        };
        let (left, right) = self.lines(regions.tracks.is_none());
        let left_area = regions.tracks.map_or(regions.primary, |t| t.left);
        frame.render_widget(Paragraph::new(left).wrap(Wrap { trim: false }), left_area);
        if let Some(tracks) = regions.tracks {
            frame.render_widget(
                Paragraph::new(right).wrap(Wrap { trim: false }),
                tracks.right,
            );
        }
    }
    fn lines(&self, single_column: bool) -> (Vec<Line<'static>>, Vec<Line<'static>>) {
        let mut left = Vec::new();
        let mut right = Vec::new();
        let selected = self.state.list.selected_form_row();
        let row = |selected: bool, text: String| {
            Line::styled(
                format!("{} {text}", if selected { "▸" } else { " " }),
                if selected {
                    self.theme.selected()
                } else {
                    self.theme.ink()
                },
            )
        };
        left.push(Line::raw("Copies credentials into isolated toly profiles."));
        left.push(Line::raw("Original CLI logins stay untouched."));
        left.push(Line::raw(""));
        if self.state.scan_failed {
            left.push(row(!self.state.failure_add, "Retry discovery".into()));
            left.push(row(self.state.failure_add, "Add account manually".into()));
        } else if let Some(items) = &self.state.list.items {
            if items
                .iter()
                .any(|item| item.candidate.source.can_be_imported())
            {
                left.push(row(
                    selected == FormRow::Submit,
                    format!("Import selected ({})", self.state.list.marked_count()),
                ));
                left.push(Line::raw(""));
            }
            if items.is_empty() {
                left.push(Line::raw("No supported agent CLI found."));
            }
            for (index, item) in items.iter().enumerate() {
                let candidate = &item.candidate;
                let mark = if !candidate.source.can_be_imported() {
                    " "
                } else if item.marked {
                    "●"
                } else {
                    "○"
                };
                let effect = if candidate.replaces_login {
                    "replaces saved login".to_owned()
                } else {
                    match candidate.source {
                        ImportSource::Files(_) | ImportSource::Export => "copies login".into(),
                        ImportSource::Nothing => "registers; log in later".into(),
                        ImportSource::Registered => "already imported".into(),
                        ImportSource::NameTaken(_) => "name already in use".into(),
                    }
                };
                left.push(row(
                    selected == FormRow::Candidate(index),
                    format!("{mark} {}  {}", candidate.provider, candidate.id),
                ));
                right.push(Line::raw(format!(
                    "{}  {}  {effect}",
                    candidate.provider, candidate.id
                )));
                if single_column {
                    left.push(Line::raw(format!("    {effect}")));
                }
            }
            left.push(Line::raw(""));
            left.push(row(
                selected == FormRow::AddAccount,
                "Add account manually".into(),
            ));
            left.push(row(selected == FormRow::Cancel, "Skip setup".into()));
        } else {
            left.push(Line::raw("Looking for installed CLIs..."));
            left.push(row(
                selected == FormRow::AddAccount,
                "Add account manually".into(),
            ));
            left.push(row(selected == FormRow::Cancel, "Skip setup".into()));
        }
        if !self.state.imported.is_empty() {
            let names = self
                .state
                .imported
                .iter()
                .map(|i| i.id.as_str())
                .collect::<Vec<_>>()
                .join(", ");
            left.push(Line::raw(format!("Imported: {names}")));
            left.push(Line::raw(format!("Log in: {names} (Accounts).")));
        }
        right.insert(
            0,
            Line::raw("Saved logins are replaced only if explicitly marked."),
        );
        (left, right)
    }
}
