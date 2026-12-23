//! What a run reports while it happens, and the say its host has before it launches.

use crate::run::decision::Selection;
use crate::run::handover::HandoverQuestion;
use crate::run::paid_usage::PaidQuestion;
use anyhow::Result;
use toly_core::{AccountId, CooldownEntry};

/// Follows a run. The defaults suit the command line: nothing is kept.
pub(crate) trait RunObserver {
    /// Validates the actual route before questions or process launch.
    ///
    /// # Errors
    ///
    /// Returns an error when the route is no longer acceptable to the caller.
    fn validate_selection(&mut self, _selection: &Selection) -> Result<()> {
        Ok(())
    }

    /// Validates running with the host's own configuration rather than an account.
    fn validate_host_configuration(&mut self) -> Result<()> {
        Ok(())
    }

    /// The agent is about to be launched.
    fn launching(&mut self, _selection: &Selection) {}

    /// The agent stopped at a rate limit and the cooldown is saved.
    fn rate_limited(&mut self, _account: &AccountId, _cooldown: &CooldownEntry) {}

    /// Whether to run an account that would go on at the user's cost. Nothing of it is
    /// touched before.
    ///
    /// # Errors
    ///
    /// Returns an error if the answer cannot be asked for; the run then fails.
    fn confirm_paid_usage(&mut self, question: &PaidQuestion) -> Result<bool> {
        question.ask()
    }

    /// Whether to go on to an account whose CLI cannot be given all that was asked.
    /// Nothing of the account is touched before.
    ///
    /// # Errors
    ///
    /// Returns an error if the answer cannot be asked for; the run then fails.
    fn confirm_handover(&mut self, question: &HandoverQuestion) -> Result<bool> {
        question.ask()
    }
}

/// A run nobody follows.
pub(crate) struct Unattended;

impl RunObserver for Unattended {}
