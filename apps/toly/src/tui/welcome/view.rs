//! Drawing the first run inside the 80x24 minimum.

use super::{Step, WelcomeState};
use crate::ops::import::Imported;
use crate::tui::accounts::import::render_list;
use crate::tui::theme::Theme;
use crate::tui::view::{choice_line, panel, render_footer};
use ratatui::Frame;
use ratatui::layout::{Alignment, Constraint, Layout, Rect};
use ratatui::style::Modifier;
use ratatui::text::{Line, Span};
use ratatui::widgets::{Paragraph, Wrap};
use std::time::Duration;
use toly_mascot::{Armadillo, Coat, MAIN_COLUMNS, Mascot, Posture, SPRITE_ROWS, SpriteSize};

/// Rows of the answer to a choice.
const NOTICE_ROWS: u16 = 2;
/// Rows of the rule above the footer and the footer.
const BOTTOM_ROWS: u16 = 2;
/// How many steps there are.
const STEPS: u8 = 4;

/// Everything one frame of the setup is drawn from.
pub(in crate::tui) struct WelcomeFrame<'a> {
    pub(in crate::tui) state: &'a WelcomeState,
    pub(in crate::tui) theme: &'a Theme,
    pub(in crate::tui) mascot: Mascot,
    pub(in crate::tui) elapsed: Duration,
}

impl WelcomeFrame<'_> {
    pub(in crate::tui) fn render(&self, frame: &mut Frame<'_>, area: Rect) {
        let number = match self.state.step {
            Step::Import(_) => 1,
            Step::Share { .. } => 2,
            Step::Armadillo { .. } => 3,
            Step::Summary { .. } | Step::Done => STEPS,
        };
        let title = format!(" Welcome to toly, step {number} of {STEPS} ");
        let block = panel(title, true, self.theme).border_style(self.theme.line());
        let inner = block.inner(area);
        frame.render_widget(block, area);
        let [_, body, notice, bottom] = Layout::vertical([
            Constraint::Length(1),
            Constraint::Min(0),
            Constraint::Length(NOTICE_ROWS),
            Constraint::Length(BOTTOM_ROWS),
        ])
        .areas(inner);
        let padded = |area: Rect| {
            Rect::new(
                area.x + 2,
                area.y,
                area.width.saturating_sub(3),
                area.height,
            )
        };
        let keys: &[(&str, &str)] = match &self.state.step {
            Step::Share { share } => {
                self.render_share(frame, padded(body), *share);
                &[
                    ("↑↓", "choose"),
                    ("enter", "next"),
                    ("s", "skip (no sharing)"),
                    ("esc", "skip setup"),
                ]
            }
            Step::Armadillo { text_only } => {
                self.render_armadillo(frame, padded(body), *text_only);
                &[
                    ("↑↓", "choose"),
                    ("enter", "next"),
                    ("s", "skip step"),
                    ("esc", "skip setup"),
                ]
            }
            Step::Import(list) => {
                render_list(
                    self.theme,
                    list,
                    frame,
                    padded(body),
                    "Press enter or s to continue; you can add accounts on Home.",
                );
                if list.has_nothing_to_import() {
                    &[("enter", "next"), ("s", "skip step"), ("esc", "skip setup")]
                } else {
                    &[
                        ("↑↓", "move"),
                        ("space", "mark"),
                        ("enter", "import"),
                        ("s", "skip step"),
                        ("esc", "skip setup"),
                    ]
                }
            }
            Step::Summary { imported, button } => {
                let lines = self.summary_lines(imported, *button);
                frame.render_widget(
                    Paragraph::new(lines).wrap(Wrap { trim: false }),
                    padded(body),
                );
                let has_login = imported.iter().any(|a| a.needs_login);
                if has_login {
                    &[("←→", "choose"), ("enter", "continue"), ("esc", "home")]
                } else {
                    &[("enter", "go to home"), ("esc", "home")]
                }
            }
            Step::Done => &[],
        };
        if let Some(text) = &self.state.notice {
            let paragraph = Paragraph::new(Line::styled(text.clone(), self.theme.ink()))
                .wrap(Wrap { trim: true });
            frame.render_widget(paragraph, padded(notice));
        }
        render_footer(frame, bottom, keys, self.theme);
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
        let column = sprite.x + sprite.width.saturating_sub(MAIN_COLUMNS) / 2;
        let place = Rect::new(column, sprite.y, MAIN_COLUMNS, SPRITE_ROWS).intersection(sprite);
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
            Line::raw("  1 Home · 2 Accounts · 3 Sessions · 4 Usage · 5 Settings · 6 Doctor"),
        ]);
        lines
    }
}
