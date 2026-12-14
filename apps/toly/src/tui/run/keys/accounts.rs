//! Input routing and legacy effect adapter for the Accounts screen.

use crate::tui::accounts::{AccountsData, AccountsEffect};
use crate::tui::run::Interface;
use crate::tui::run::screen::{
    ActionHint, CaptureMode, Manage, Screen, Shown, Step, SubjectId, Visit, ordered_browse_hints,
    run_on,
};
use crossterm::event::{KeyCode, KeyModifiers};
use toly_core::{AccountConfig, AccountId};

/// Local key binding descriptions owned by Accounts.
const BINDINGS: &[ActionHint] = &[
    ActionHint::new("Enter", "Details"),
    ActionHint::new("a", "Add"),
    ActionHint::new("i", "Import"),
    ActionHint::new("l", "Log in"),
    ActionHint::new("r", "Probe"),
    ActionHint::new("Space", "Enable/disable"),
    ActionHint::new("e", "Edit"),
    ActionHint::new("x", "Remove"),
    ActionHint::new("T", "Usage"),
];

/// Returns local binding descriptions for Accounts.
pub(super) const fn bindings() -> &'static [ActionHint] {
    BINDINGS
}

/// Classifies input ownership for Accounts (modal/editor overlays capture global shortcuts).
pub(super) const fn capture_mode(interface: &Interface) -> CaptureMode {
    if interface.accounts.captures_digits() {
        CaptureMode::Modal
    } else {
        CaptureMode::Browse
    }
}

/// Returns ordered contextual action hints for Accounts.
pub(super) fn hints(interface: &Interface) -> Vec<ActionHint> {
    if interface.accounts.captures_digits() {
        return vec![
            ActionHint::new("Enter", "Confirm"),
            ActionHint::new("Esc", "Cancel"),
        ];
    }
    ordered_browse_hints(
        ActionHint::new("Enter", "Details"),
        &[ActionHint::new("a", "Add"), ActionHint::new("l", "Log in")],
        !interface.visits.is_at_root(),
        true,
    )
}

/// Returns the stable subject identity of the selected account in Accounts.
pub(super) fn selected_subject(interface: &Interface, data: AccountsData<'_>) -> Option<SubjectId> {
    selected_account_id(interface, data).map(SubjectId::Account)
}

fn selected_account_id(interface: &Interface, data: AccountsData<'_>) -> Option<AccountId> {
    let visible = interface.accounts.visible(data);
    if let Some(id) = &interface.accounts_selected
        && visible.iter().any(|account| &account.id == id)
    {
        return Some(id.clone());
    }
    visible.first().map(|account| account.id.clone())
}

fn sync_selection_after_key(
    interface: &mut Interface,
    code: KeyCode,
    modifiers: KeyModifiers,
    data: AccountsData<'_>,
) {
    if modifiers.contains(KeyModifiers::CONTROL) || interface.accounts.captures_digits() {
        return;
    }
    let visible = interface.accounts.visible(data);
    let count = visible.len();
    if count == 0 {
        interface.accounts_selected = None;
        return;
    }
    let row = interface
        .accounts_selected
        .as_ref()
        .and_then(|id| visible.iter().position(|account| &account.id == id))
        .unwrap_or(0);
    match code {
        KeyCode::Down | KeyCode::Char('j') => {
            interface.accounts_selected = visible
                .get((row + 1) % count)
                .map(|account| account.id.clone());
        }
        KeyCode::Up | KeyCode::Char('k') => {
            interface.accounts_selected = visible
                .get((row + count - 1) % count)
                .map(|account| account.id.clone());
        }
        KeyCode::Home => {
            interface.accounts_selected = visible.first().map(|account| account.id.clone());
        }
        KeyCode::End => {
            interface.accounts_selected = visible.last().map(|account| account.id.clone());
        }
        KeyCode::Char('f' | 'p') => {
            interface.accounts_selected = None;
        }
        _ => {}
    }
}

/// Handles one key on Accounts via the screen's legacy handler.
pub(super) fn handle_key(
    interface: &mut Interface,
    code: KeyCode,
    modifiers: KeyModifiers,
    shown: Shown<'_>,
) -> Step {
    sync_selection_after_key(interface, code, modifiers, shown.data);
    let effect = interface.accounts.handle_key(code, modifiers, shown.data);
    match &effect {
        AccountsEffect::Login(id) | AccountsEffect::Run(id) | AccountsEffect::OpenTelemetry(id) => {
            interface.accounts_selected = Some(id.clone());
        }
        _ => {}
    }
    if interface.visits.current().screen == Screen::Accounts {
        let subj = selected_subject(interface, shown.data);
        let top = Visit::new(Screen::Accounts, subj.clone());
        interface.visits.push(subj, top);
    }
    on_effect(interface, effect, shown.data.accounts)
}

/// Translates a legacy [`AccountsEffect`] into a loop [`Step`] and visit stack transition.
pub(super) fn on_effect(
    interface: &mut Interface,
    effect: AccountsEffect,
    accounts: &[AccountConfig],
) -> Step {
    match effect {
        AccountsEffect::None => Step::Stay,
        AccountsEffect::Back => interface.pop_visit(),
        AccountsEffect::Quit => Step::Quit,
        AccountsEffect::Probe => {
            interface.accounts.show_progress();
            Step::Probe
        }
        AccountsEffect::Login(account) => Step::Login(account),
        AccountsEffect::Run(id) => run_on(id, accounts),
        AccountsEffect::SetEnabled(account, enabled) => {
            Step::Manage(Manage::SetEnabled(account, enabled))
        }
        AccountsEffect::Edit(change) => Step::Manage(Manage::Edit(change)),
        AccountsEffect::MeasureProfile(account) => Step::Manage(Manage::MeasureProfile(account)),
        AccountsEffect::Remove(removal) => Step::Manage(Manage::Remove(removal)),
        AccountsEffect::PreviewAdd(provider, id) => Step::Manage(Manage::PreviewAdd(provider, id)),
        AccountsEffect::ReadImport => Step::Manage(Manage::ReadImport),
        AccountsEffect::Import(providers) => Step::Manage(Manage::Import(providers)),
        AccountsEffect::Add(addition) => Step::Add(Box::new(addition)),
        AccountsEffect::LoadTelemetry(account) => Step::LoadTelemetry(Some(account)),
        AccountsEffect::OpenTelemetry(account) => {
            interface.push_visit(
                Some(SubjectId::Account(account.clone())),
                Screen::Telemetry,
                Some(SubjectId::Account(account.clone())),
            );
            Step::LoadTelemetry(Some(account))
        }
    }
}
