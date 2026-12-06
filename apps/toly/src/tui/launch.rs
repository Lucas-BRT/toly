//! One run started from the interface: what it reported, how it ended, and the choices
//! offered afterwards.

pub(super) mod flow;
#[cfg(test)]
mod tests;
pub(super) mod view;

use crate::run::decision::Selection;
use crate::run::spawn::AgentExit;
use chrono::{DateTime, Utc};
use crossterm::event::KeyCode;
use std::time::Duration;
use toly_core::{AccountId, ProviderKind};

/// The rate limit a run stopped at.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Limit {
    pub(super) account: AccountId,
    pub(super) resets_at: DateTime<Utc>,
}

/// What a run reported while it happened.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(super) struct SessionRecord {
    /// The account the agent ran on, once it was launched.
    pub(super) launch: Option<(AccountId, ProviderKind)>,
    pub(super) limit: Option<Limit>,
}

impl SessionRecord {
    pub(super) fn launched(&mut self, selection: &Selection) {
        self.launch = Some((selection.account.id.clone(), selection.account.provider));
    }

    /// The account the agent ran on.
    pub(super) fn account(&self) -> Option<&AccountId> {
        self.launch.as_ref().map(|(account, _)| account)
    }
}

/// How a run ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Outcome {
    Completed,
    RateLimited,
    /// The agent ended with this status for a reason other than a limit.
    Failed(i32),
    /// Toly failed; carries why.
    Error(String),
}

/// A finished run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct SessionEnd {
    /// What was asked for, as the user calls it.
    pub(super) asked: String,
    pub(super) record: SessionRecord,
    pub(super) result: Result<AgentExit, String>,
    pub(super) took: Duration,
}

impl SessionEnd {
    pub(super) fn outcome(&self) -> Outcome {
        match &self.result {
            Err(error) => Outcome::Error(error.clone()),
            Ok(exit) if *exit == AgentExit::SUCCESS => Outcome::Completed,
            Ok(_) if self.record.limit.is_some() => Outcome::RateLimited,
            Ok(exit) => Outcome::Failed(exit.code()),
        }
    }

    /// The agent that ran, or what was asked for when none did.
    pub(super) fn agent(&self) -> String {
        self.record
            .launch
            .as_ref()
            .map_or_else(|| self.asked.clone(), |(_, provider)| provider.to_string())
    }

    pub(super) fn headline(&self) -> String {
        let agent = self.agent();
        match self.outcome() {
            Outcome::Completed => format!("{agent} exited normally"),
            Outcome::RateLimited => format!("{agent} stopped at a usage limit"),
            Outcome::Failed(code) => format!("{agent} exited with status {code}"),
            Outcome::Error(_) if self.record.launch.is_none() => {
                format!("{agent} did not start")
            }
            Outcome::Error(_) => format!("{agent}: toly could not finish the run"),
        }
    }

    /// Why the run ended as it did, when the headline is not enough.
    pub(super) fn explanation(&self) -> Vec<String> {
        match self.outcome() {
            Outcome::Completed => Vec::new(),
            Outcome::Error(error) => vec![error],
            Outcome::Failed(_) => vec![
                "No usage limit was detected, so nothing was retried.".to_owned(),
                "What the agent printed is on the shell screen.".to_owned(),
            ],
            // toly does not move a run to another account (yet): the saved cooldown steers
            // the next one.
            Outcome::RateLimited => vec![
                "Its cooldown is saved, so the next run goes to another account.".to_owned(),
                "Nothing else was started.".to_owned(),
            ],
        }
    }
}

/// What the summary offers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum SummaryAction {
    Home,
    RunAgain,
    /// The accounts screen, on an account when one is worth a look.
    Accounts(Option<AccountId>),
}

/// The choices of the summary. Going home always comes first.
#[derive(Debug, Clone, Default)]
pub(super) struct SummaryState {
    selected: usize,
}

impl SummaryState {
    pub(super) fn actions(end: &SessionEnd) -> [(String, SummaryAction); 3] {
        let limited = end.record.limit.as_ref();
        let accounts = match limited {
            Some(_) => "View cooldown",
            None => "View accounts",
        };
        let focus = limited
            .map(|limit| limit.account.clone())
            .or_else(|| end.record.account().cloned());
        [
            ("Back to home".to_owned(), SummaryAction::Home),
            (format!("Run {} again", end.asked), SummaryAction::RunAgain),
            (accounts.to_owned(), SummaryAction::Accounts(focus)),
        ]
    }

    /// Handles one key; an action ends the summary.
    pub(super) fn handle_key(&mut self, code: KeyCode, end: &SessionEnd) -> Option<SummaryAction> {
        let actions = Self::actions(end);
        let count = actions.len();
        match code {
            KeyCode::Down | KeyCode::Right | KeyCode::Char('j' | 'l') => {
                self.selected = (self.selected + 1) % count;
            }
            KeyCode::Up | KeyCode::Left | KeyCode::Char('k' | 'h') => {
                self.selected = (self.selected + count - 1) % count;
            }
            KeyCode::Esc => return Some(SummaryAction::Home),
            KeyCode::Enter => return actions.into_iter().nth(self.selected).map(|(_, a)| a),
            _ => {}
        }
        None
    }

    pub(super) const fn selected(&self) -> usize {
        self.selected
    }
}
