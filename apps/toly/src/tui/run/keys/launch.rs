//! Input routing and legacy effect adapter for the post-run Launch Result (`Summary`) screen.

use crate::tui::launch::SummaryAction;
use crate::tui::launch::view::SummaryFrame;
use crate::tui::run::Interface;
use crate::tui::run::screen::{
    ActionHint, CaptureMode, Ended, Screen, Shown, Step, SubjectId, Visit, ordered_browse_hints,
};
use crossterm::event::{KeyCode, KeyModifiers};
use std::time::Duration;
use toly_core::StatusLookup;

/// Local key binding descriptions owned by Launch Result.
const BINDINGS: &[ActionHint] = &[
    ActionHint::new("Enter", "Confirm"),
    ActionHint::new("Esc", "Back to Launch"),
    ActionHint::new("q", "Quit"),
];

/// Returns local binding descriptions for Launch Result.
pub(super) const fn bindings() -> &'static [ActionHint] {
    BINDINGS
}

/// Classifies input ownership for Launch Result (always normal browse).
pub(super) const fn capture_mode(_: &Interface) -> CaptureMode {
    CaptureMode::Browse
}

/// Returns ordered contextual action hints for Launch Result.
pub(super) fn hints(interface: &Interface) -> Vec<ActionHint> {
    let limited = interface
        .ended
        .as_ref()
        .is_some_and(|e| e.end.record.limit.is_some());
    let primary = match interface.ended.as_ref().map(|e| e.choice.selected()) {
        Some(1) => ActionHint::new("Enter", "Run again"),
        Some(2) => ActionHint::new(
            "Enter",
            if limited {
                "View cooldown"
            } else {
                "View account"
            },
        ),
        _ => ActionHint::new("Enter", "Back to Launch"),
    };
    ordered_browse_hints(primary, &[], true, true)
}

/// Builds the [`SummaryFrame`] for `ended`.
pub(in crate::tui::run) fn summary<'a>(
    interface: &'a Interface,
    ended: &'a Ended,
    shown: Shown<'a>,
    elapsed: Duration,
) -> SummaryFrame<'a> {
    let account = ended.end.record.account();
    let limited_account = ended.end.record.limit.as_ref().map(|limit| &limit.account);
    let next_run = (!ended.request.require_quota)
        .then(|| {
            if let Some(explicit) = &ended.request.account {
                if limited_account == Some(explicit) {
                    return None;
                }
                return shown
                    .data
                    .accounts
                    .iter()
                    .find(|acc| &acc.id == explicit && acc.enabled)
                    .map(|acc| (acc.provider, acc.id.clone()));
            }
            shown.routes.iter().find_map(|route| {
                let target_matches =
                    match (&route.target, ended.request.provider, &ended.request.chain) {
                        (crate::run::agents::AgentTarget::Provider(p), Some(req_p), None) => {
                            *p == req_p
                        }
                        (crate::run::agents::AgentTarget::Chain(c), None, Some(req_c)) => {
                            c == req_c
                        }
                        (_, None, None) => true,
                        _ => false,
                    };
                if !target_matches {
                    return None;
                }
                route.selection.as_ref().ok().and_then(|sel| {
                    (limited_account != Some(&sel.account.id))
                        .then(|| (sel.account.provider, sel.account.id.clone()))
                })
            })
        })
        .flatten();
    SummaryFrame {
        state: &ended.choice,
        end: &ended.end,
        theme: &interface.theme,
        mascot: interface.mascot,
        status: account.and_then(|id| shown.data.statuses.status_for(id)),
        checking: shown
            .probed
            .zip(account)
            .is_some_and(|(done, id)| !done.contains(id)),
        next_run,
        now: shown.data.now,
        elapsed,
    }
}

/// Handles one key on Launch Result via [`SummaryState::handle_key`].
pub(super) fn handle_key(
    interface: &mut Interface,
    code: KeyCode,
    modifiers: KeyModifiers,
) -> Step {
    if modifiers.contains(KeyModifiers::CONTROL) {
        return if code == KeyCode::Char('c') {
            Step::Quit
        } else {
            Step::Stay
        };
    }
    let Some(ended) = &mut interface.ended else {
        return interface.pop_visit();
    };
    match ended.choice.handle_key(code, &ended.end) {
        None => Step::Stay,
        Some(SummaryAction::Home) => {
            interface
                .visits
                .reset_to_root(Visit::new(Screen::Home, None));
            interface.screen = Screen::Home;
            Step::Stay
        }
        Some(SummaryAction::RunAgain) => {
            let unresolved = ended.request.require_quota
                || ended.end.record.limit.is_some()
                || ended.end.record.launch.is_none();
            if unresolved && interface.options.is_some() {
                interface.push_visit(None, Screen::Options, None);
                return Step::Stay;
            }
            Step::Launch(Box::new((ended.end.asked.clone(), ended.request.clone())))
        }
        Some(SummaryAction::Accounts(account)) => {
            let subject = account.clone().map(SubjectId::Account);
            interface.accounts_selected.clone_from(&account);
            interface.accounts.open(account);
            interface.push_visit(None, Screen::Accounts, subject);
            Step::Stay
        }
    }
}
