//! Drawing the first-run setup flow across responsive tiers.

use super::{Step, WelcomeState};
use crate::ops::import::Imported;
use crate::tui::accounts::import::render_list;
use crate::tui::theme::{Theme, ThemeRole};
use crate::tui::view::{
    BodyTracks, FooterBehavior, ResponsiveShellSpec, ShellHints, ShellStatus, SpanningBands,
    choice_line, render_responsive_shell,
};
use ratatui::Frame;
use ratatui::layout::{Alignment, Constraint, Layout, Rect};
use ratatui::style::Modifier;
use ratatui::text::{Line, Span};
use ratatui::widgets::{Paragraph, Wrap};
use std::time::Duration;
use toly_mascot::{Armadillo, Coat, MAIN_COLUMNS, Mascot, Posture, SPRITE_ROWS, SpriteSize};

/// Everything one frame of the setup is drawn from.
pub(in crate::tui) struct WelcomeFrame<'a> {
    pub(in crate::tui) state: &'a WelcomeState,
    pub(in crate::tui) theme: &'a Theme,
    pub(in crate::tui) mascot: Mascot,
    pub(in crate::tui) elapsed: Duration,
}

struct StepChrome {
    selected_action: Option<&'static str>,
    esc_label: Option<&'static str>,
    secondary: &'static [(&'static str, &'static str)],
    content_rows: u16,
}

impl WelcomeFrame<'_> {
    fn step_chrome(&self) -> StepChrome {
        match &self.state.step {
            Step::Import(list) if list.has_nothing_to_import() => StepChrome {
                selected_action: Some("Next"),
                esc_label: Some("Skip"),
                secondary: &[("s", "Skip step")],
                content_rows: 8,
            },
            Step::Import(_) => StepChrome {
                selected_action: Some("Import"),
                esc_label: Some("Skip"),
                secondary: &[("Space", "Mark"), ("s", "Skip step")],
                content_rows: 12,
            },
            Step::Share { .. } => StepChrome {
                selected_action: Some("Next"),
                esc_label: Some("Skip"),
                secondary: &[("s", "Skip step")],
                content_rows: 12,
            },
            Step::Armadillo { .. } => StepChrome {
                selected_action: Some("Next"),
                esc_label: Some("Skip"),
                secondary: &[("s", "Skip step")],
                content_rows: SPRITE_ROWS + 9,
            },
            Step::Summary { imported, .. } => {
                let has_login = imported.iter().any(|a| a.needs_login);
                let verb = if has_login { "Continue" } else { "Home" };
                StepChrome {
                    selected_action: Some(verb),
                    esc_label: Some("Home"),
                    secondary: &[],
                    content_rows: 12,
                }
            }
            Step::Done => StepChrome {
                selected_action: None,
                esc_label: None,
                secondary: &[],
                content_rows: 1,
            },
        }
    }

    pub(in crate::tui) fn render(&self, frame: &mut Frame<'_>, area: Rect) {
        let StepChrome {
            selected_action,
            esc_label,
            secondary,
            content_rows,
        } = self.step_chrome();
        let status = self.state.notice.as_deref().map(|text| ShellStatus {
            text,
            role: ThemeRole::Attention,
        });
        let spec = ResponsiveShellSpec {
            title: "Toly / Welcome",
            title_right: None,
            context: "First-run setup",
            selected_action,
            hints: ShellHints {
                esc_label,
                menu: false,
                help: false,
                secondary,
                override_mode: None,
            },
            status,
            tracks: BodyTracks::SingleColumn,
            bands: SpanningBands::default(),
            footer: FooterBehavior::Responsive { content_rows },
        };
        let Some(regions) = render_responsive_shell(frame, area, &spec, self.theme) else {
            return;
        };

        match &self.state.step {
            Step::Share { share } => {
                self.render_share(frame, regions.primary, *share);
            }
            Step::Armadillo { text_only } => {
                self.render_armadillo(frame, regions.primary, *text_only);
            }
            Step::Import(list) => {
                render_list(
                    self.theme,
                    list,
                    frame,
                    regions.primary,
                    "Press Enter or s to continue; you can add accounts on Home.",
                );
            }
            Step::Summary { imported, button } => {
                let lines = self.summary_lines(imported, *button);
                frame.render_widget(
                    Paragraph::new(lines).wrap(Wrap { trim: false }),
                    regions.primary,
                );
            }
            Step::Done => {}
        }
    }

    /// What sharing sends and what it never sends, with the choice.
    fn render_share(&self, frame: &mut Frame<'_>, area: Rect, share: bool) {
        let lines = vec![
            Line::styled(
                "Share anonymous usage with the community?",
                self.theme.heading(),
            ),
            Line::raw(""),
            Line::raw(
                "It measures how much a 5-hour or weekly limit really holds, per model, \
                 and shows when a provider quietly starts giving less.",
            ),
            Line::raw(""),
            Line::styled(
                "Sent: token counts, quota drops, model, effort and plan tier.",
                self.theme.muted(),
            ),
            Line::styled(
                "Never sent: prompts, code, file names, account names or times of day.",
                self.theme.muted(),
            ),
            Line::raw(""),
            choice_line(self.theme, share, "yes, share anonymously"),
            choice_line(self.theme, !share, "no, keep everything on this computer"),
            Line::raw(""),
            Line::styled(
                "Your own usage is always recorded locally. 5 Settings changes this later.",
                self.theme.muted(),
            ),
        ];
        frame.render_widget(Paragraph::new(lines).wrap(Wrap { trim: false }), area);
    }

    /// The armadillo as it is drawn everywhere, with the question about it.
    fn render_armadillo(&self, frame: &mut Frame<'_>, area: Rect, text_only: bool) {
        let [sprite, _, question] = Layout::vertical([
            Constraint::Length(SPRITE_ROWS),
            Constraint::Length(1),
            Constraint::Min(0),
        ])
        .areas(area);
        let [_, place, _] = Layout::horizontal([
            Constraint::Fill(1),
            Constraint::Length(MAIN_COLUMNS.min(sprite.width)),
            Constraint::Fill(1),
        ])
        .areas(sprite);
        let coat = Coat::for_connected(&[toly_core::ProviderKind::Claude])[0];
        let armadillo = Armadillo::new(SpriteSize::Main, Posture::Open);
        frame.render_widget(self.mascot.widget(&armadillo, coat, self.elapsed), place);
        let lines = vec![
            Line::styled("Does the armadillo look right?", self.theme.heading()),
            Line::styled(
                "It should be a clear shape, with no gaps or stray characters.",
                self.theme.muted(),
            ),
            Line::raw(""),
            choice_line(self.theme, !text_only, "yes, keep it"),
            choice_line(self.theme, text_only, "no, use text only"),
            Line::raw(""),
            Line::styled("5 Settings changes it later.", self.theme.muted()),
        ];
        frame.render_widget(Paragraph::new(lines).alignment(Alignment::Left), question);
    }

    fn summary_lines(&self, imported: &[Imported], button: usize) -> Vec<Line<'static>> {
        let mut lines = vec![Line::styled("Ready", self.theme.heading()), Line::raw("")];
        if imported.is_empty() {
            lines.push(Line::raw(
                "Nothing was imported yet. You can add or import accounts on Home.",
            ));
        } else {
            for account in imported {
                if account.needs_login {
                    lines.push(Line::styled(
                        format!("  ! {} — needs login before running", account.id),
                        self.theme.warn(),
                    ));
                } else {
                    lines.push(Line::styled(
                        format!("  ✓ {} — imported into isolated profile", account.id),
                        self.theme.leaf(),
                    ));
                }
            }
        }
        lines.push(Line::raw(""));
        let first_unauthed = imported.iter().find(|a| a.needs_login);
        let mut btn_spans = vec![Span::raw("  ")];
        if let Some(account) = first_unauthed {
            let primary_style = if button == 0 {
                self.theme.selected().add_modifier(Modifier::BOLD)
            } else {
                self.theme.heading()
            };
            let home_style = if button == 1 {
                self.theme.selected().add_modifier(Modifier::BOLD)
            } else {
                self.theme.ink()
            };
            btn_spans.push(Span::styled(
                format!("[ Log in to {} now ]", account.id),
                primary_style,
            ));
            btn_spans.push(Span::raw("   "));
            btn_spans.push(Span::styled("[ Go to Home ]", home_style));
        } else {
            btn_spans.push(Span::styled(
                "[ Go to Home ]",
                self.theme.selected().add_modifier(Modifier::BOLD),
            ));
        }
        lines.push(Line::from(btn_spans));
        lines.extend([
            Line::raw(""),
            Line::styled("Top tabs (press 1-6 anytime):", self.theme.muted()),
            Line::raw("  1 Home   2 Accounts   3 Sessions   4 Usage   5 Settings   6 Doctor"),
        ]);
        lines
    }
}
