//! Lending the terminal to a run and taking it back immediately.

use super::view::HandoffFrame;
use super::{Limit, SessionEnd, SessionRecord};
use crate::run::decision::Selection;
use crate::run::handover::HandoverQuestion;
use crate::run::observer::RunObserver;
use crate::run::paid_usage::PaidQuestion;
use crate::run::routing::RunRequest;
use crate::run::session::INTERRUPTS;
use crate::tui::run::Host;
use crate::tui::terminal::{TerminalGuard, TerminalSession};
use crate::tui::theme::Theme;
use crate::tui::view::render_backdrop;
use anyhow::Result;
use ratatui::Frame;
use std::time::{Duration, Instant};
use toly_core::{AccountId, CooldownEntry};
use toly_mascot::Mascot;
use toly_store::RuntimeState;

/// How the screens of a run look.
#[derive(Debug, Clone, Copy)]
pub(in crate::tui) struct Look {
    pub(in crate::tui) theme: Theme,
    pub(in crate::tui) mascot: Mascot,
}

/// A run about to start.
#[derive(Debug, Clone)]
pub(in crate::tui) struct Handoff {
    pub(in crate::tui) asked: String,
    /// The account routing is expected to pick, if one is known.
    pub(in crate::tui) account: Option<AccountId>,
    pub(in crate::tui) request: RunRequest,
}

impl Handoff {
    /// The handoff of `request`, naming the account routing is expected to pick. A run
    /// that measures quota first may choose another one, so none is named for it.
    pub(in crate::tui) fn planned(
        host: &impl Host,
        state: &RuntimeState,
        asked: String,
        request: RunRequest,
    ) -> Self {
        let plan = (!request.require_quota)
            .then(|| {
                let dry_run = RunRequest {
                    dry_run: true,
                    ..request.clone()
                };
                host.plan(&dry_run, state).ok()
            })
            .flatten();
        Self {
            asked,
            account: plan.map(|plan| plan.decision.selection.account.id),
            request,
        }
    }
}

fn draw<T: TerminalSession>(
    guard: &mut T,
    theme: &Theme,
    render: impl FnOnce(&mut Frame<'_>),
) -> Result<()> {
    guard.draw_frame(|frame| {
        if render_backdrop(frame, theme) {
            render(frame);
        }
    })
}

/// Takes the terminal back from a command that had it. `Ctrl-C` is a key again from here
/// on, so a pending signal was meant for that command, not for the interface.
pub(in crate::tui) fn take_back<T: TerminalSession>(guard: &mut T) -> Result<()> {
    guard.reclaim()?;
    INTERRUPTS.clear();
    guard.discard_typed_ahead()
}

/// Follows a run, taking the terminal back for the questions asked before it starts.
struct Following<'a, T: TerminalSession> {
    guard: &'a mut T,
    record: SessionRecord,
    expected_account: Option<AccountId>,
    changed_account: Option<AccountId>,
}

impl<T: TerminalSession> RunObserver for Following<'_, T> {
    fn validate_host_configuration(&mut self) -> Result<()> {
        anyhow::ensure!(
            self.expected_account.is_none(),
            "the displayed account is no longer available"
        );
        Ok(())
    }
    fn validate_selection(&mut self, selection: &Selection) -> Result<()> {
        if let Some(expected) = &self.expected_account {
            if &selection.account.id != expected {
                self.changed_account = Some(selection.account.id.clone());
            }
            anyhow::ensure!(
                &selection.account.id == expected,
                "launch target changed from '{expected}' to '{}'; review the new choice",
                selection.account.id
            );
        }
        Ok(())
    }

    fn launching(&mut self, selection: &Selection) {
        self.record.launched(selection);
    }

    fn rate_limited(&mut self, account: &AccountId, cooldown: &CooldownEntry) {
        self.record.limit = Some(Limit {
            account: account.clone(),
            resets_at: cooldown.resets_at,
        });
    }

    /// Nothing is counted down: leaving the questions at no keeps the run where it is.
    fn confirm_handover(&mut self, question: &HandoverQuestion) -> Result<bool> {
        take_back(self.guard)?;
        self.guard.release();
        question.ask()
    }

    /// The question is asked on the shell screen, which the run has anyway.
    fn confirm_paid_usage(&mut self, question: &PaidQuestion) -> Result<bool> {
        take_back(self.guard)?;
        self.guard.release();
        question.ask()
    }
}

/// Draws at most one pre-release handoff frame for a resolved account, with zero timed delay.
fn hand_off<T: TerminalSession>(guard: &mut T, look: Look, handoff: &Handoff) -> Result<()> {
    let Some(account) = &handoff.account else {
        return Ok(());
    };
    let view = HandoffFrame {
        theme: &look.theme,
        mascot: look.mascot,
        asked: &handoff.asked,
        account,
        elapsed: Duration::ZERO,
    };
    draw(guard, &look.theme, |frame| view.render(frame))
}

/// Runs the agent on the shell screen and returns to the interface when it ends.
///
/// # Errors
///
/// Fails only if the terminal cannot be used; a run that fails is reported in the result.
pub(in crate::tui) fn run_session(
    guard: &mut TerminalGuard,
    look: Look,
    host: &mut impl Host,
    handoff: Handoff,
) -> Result<SessionEnd> {
    run_session_with(guard, look, host, handoff)
}

/// Runs a request using the readings produced by its preflight.
pub(in crate::tui) fn run_measured_session(
    guard: &mut TerminalGuard,
    look: Look,
    host: &mut impl Host,
    handoff: Handoff,
    query: crate::run::routing::measured::MeasuredQuery,
    readings: crate::run::routing::measured::MeasuredReadings,
) -> Result<(SessionEnd, Option<AccountId>)> {
    run_session_inner(guard, look, host, handoff, Some((query, readings)))
}

/// Returns a changed routing owner so the dashboard can ask for a new activation.
pub(in crate::tui) fn run_checked_session(
    guard: &mut TerminalGuard,
    look: Look,
    host: &mut impl Host,
    handoff: Handoff,
) -> Result<(SessionEnd, Option<AccountId>)> {
    run_session_inner(guard, look, host, handoff, None)
}

/// Testable session handoff over [`TerminalSession`].
pub(in crate::tui) fn run_session_with<T: TerminalSession>(
    guard: &mut T,
    look: Look,
    host: &mut impl Host,
    handoff: Handoff,
) -> Result<SessionEnd> {
    run_session_inner(guard, look, host, handoff, None).map(|(end, _)| end)
}

fn run_session_inner<T: TerminalSession>(
    guard: &mut T,
    look: Look,
    host: &mut impl Host,
    handoff: Handoff,
    measured: Option<(
        crate::run::routing::measured::MeasuredQuery,
        crate::run::routing::measured::MeasuredReadings,
    )>,
) -> Result<(SessionEnd, Option<AccountId>)> {
    hand_off(guard, look, &handoff)?;
    guard.release();
    let started = Instant::now();
    let mut following = Following {
        guard: &mut *guard,
        record: SessionRecord::default(),
        expected_account: handoff.account.clone(),
        changed_account: None,
    };
    let result = match measured {
        Some((query, readings)) => {
            host.run_measured(&handoff.request, &mut following, query, readings)
        }
        None => host.run_agent(&handoff.request, &mut following),
    }
    .map_err(|error| format!("{error:#}"));
    let record = following.record;
    let changed = following.changed_account;
    let took = started.elapsed();
    take_back(guard)?;
    Ok((
        SessionEnd {
            asked: handoff.asked,
            record,
            result,
            took,
        },
        changed,
    ))
}
