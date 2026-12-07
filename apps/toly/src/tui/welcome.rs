//! The first run: the logins already on the computer, whether to share anonymous usage,
//! whether the armadillo draws well, and what there is to run with. Each step can be
//! skipped, and so can the whole of it.

#[cfg(test)]
mod tests;
mod view;

use crate::ops::import::{ImportCandidate, Imported};
use crate::tui::accounts::import::{ImportList, Picked};
use crossterm::event::{KeyCode, KeyModifiers};
use toly_core::{AccountId, ProviderKind};

pub(super) use view::WelcomeFrame;

/// Where the setup is.
#[derive(Debug, Clone, Default)]
enum Step {
    Import(ImportList),
    /// Whether the cursor is on sharing.
    Share {
        share: bool,
    },
    /// Whether the cursor is on using text only.
    Armadillo {
        text_only: bool,
    },
    /// What was imported, if anything, plus which button is focused (`0` = primary, `1` = secondary).
    Summary {
        imported: Vec<Imported>,
        button: usize,
    },
    #[default]
    Done,
}

/// What a key on the setup asks the event loop to do.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum WelcomeEffect {
    None,
    Quit,
    /// Keep the armadillo, or use text only; then the summary.
    Choose {
        text_only: bool,
    },
    /// Share anonymous usage or not; then the armadillo.
    Share {
        share: bool,
    },
    Import(Vec<ProviderKind>),
    /// Leave the setup for the home, and do not open it again.
    Finish,
    /// Finish setup and immediately run login for an imported account that needs sign-in.
    Login(AccountId),
}

/// What the user has chosen during the setup.
#[derive(Debug, Clone, Default)]
pub(super) struct WelcomeState {
    step: Step,
    notice: Option<String>,
    /// What the import step brought in, shown in the summary.
    imported: Vec<Imported>,
}

impl WelcomeState {
    /// The setup at its first step, the logins to import (still being looked for).
    pub(super) fn start() -> Self {
        Self {
            step: Step::Import(ImportList::default()),
            notice: None,
            imported: Vec::new(),
        }
    }

    /// Shows what was found to import.
    pub(super) fn found(&mut self, candidates: Vec<ImportCandidate>) {
        if let Step::Import(list) = &mut self.step {
            list.found(candidates);
        }
    }

    /// Keeps what was imported and asks about sharing.
    pub(super) fn imported(&mut self, imported: Vec<Imported>) {
        self.notice = None;
        self.imported = imported;
        self.step = Step::Share { share: true };
    }

    /// Goes on to the armadillo.
    pub(super) fn go_to_armadillo(&mut self) {
        self.notice = None;
        self.step = Step::Armadillo { text_only: false };
    }

    /// Goes on to the summary.
    pub(super) fn go_to_summary(&mut self) {
        self.notice = None;
        self.step = Step::Summary {
            imported: std::mem::take(&mut self.imported),
            button: 0,
        };
    }

    /// Replaces the answer to the last choice.
    pub(super) fn set_notice(&mut self, notice: impl Into<String>) {
        self.notice = Some(notice.into());
    }

    /// Handles one key.
    pub(super) fn handle_key(&mut self, code: KeyCode, modifiers: KeyModifiers) -> WelcomeEffect {
        if modifiers.contains(KeyModifiers::CONTROL) {
            // Quitting is not an answer: the setup comes back next time.
            return if code == KeyCode::Char('c') {
                WelcomeEffect::Quit
            } else {
                WelcomeEffect::None
            };
        }
        if matches!(code, KeyCode::Esc | KeyCode::Char('q')) {
            return WelcomeEffect::Finish;
        }
        match &mut self.step {
            Step::Share { share } => match code {
                KeyCode::Up | KeyCode::Down | KeyCode::Char('j' | 'k') => {
                    *share = !*share;
                    WelcomeEffect::None
                }
                KeyCode::Enter => WelcomeEffect::Share { share: *share },
                // Skipping leaves sharing off, which is the default.
                KeyCode::Char('s') => {
                    self.go_to_armadillo();
                    WelcomeEffect::None
                }
                _ => WelcomeEffect::None,
            },
            Step::Armadillo { text_only } => match code {
                KeyCode::Up | KeyCode::Down | KeyCode::Char('j' | 'k') => {
                    *text_only = !*text_only;
                    WelcomeEffect::None
                }
                KeyCode::Enter => WelcomeEffect::Choose {
                    text_only: *text_only,
                },
                // Skipping keeps the armadillo, which is the default.
                KeyCode::Char('s') => {
                    self.go_to_summary();
                    WelcomeEffect::None
                }
                _ => WelcomeEffect::None,
            },
            Step::Import(list) => {
                // With nothing to mark, `enter` only goes on.
                let nothing = list.has_nothing_to_import();
                if code == KeyCode::Char('s') || (nothing && code == KeyCode::Enter) {
                    self.imported(Vec::new());
                    return WelcomeEffect::None;
                }
                self.notice = None;
                match list.handle_key(code) {
                    Picked::Import(providers) => WelcomeEffect::Import(providers),
                    Picked::Refused(_) => {
                        self.set_notice("Mark one with space, or press s to skip this step.");
                        WelcomeEffect::None
                    }
                    Picked::Open | Picked::Cancelled => WelcomeEffect::None,
                }
            }
            Step::Summary { imported, button } => {
                let first_unauthed = imported
                    .iter()
                    .find(|a| a.needs_login)
                    .map(|a| a.id.clone());
                let count = if first_unauthed.is_some() { 2 } else { 1 };
                match code {
                    KeyCode::Left
                    | KeyCode::Right
                    | KeyCode::Up
                    | KeyCode::Down
                    | KeyCode::Tab
                    | KeyCode::BackTab
                    | KeyCode::Char('h' | 'l' | 'j' | 'k')
                        if count > 1 =>
                    {
                        *button = (*button + 1) % count;
                        WelcomeEffect::None
                    }
                    KeyCode::Enter => {
                        if let Some(id) = first_unauthed
                            && *button == 0
                        {
                            WelcomeEffect::Login(id)
                        } else {
                            WelcomeEffect::Finish
                        }
                    }
                    _ => WelcomeEffect::None,
                }
            }
            Step::Done => WelcomeEffect::None,
        }
    }
}
