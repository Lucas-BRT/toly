//! Input routing and legacy effect adapter for the Sessions browser.

use crate::tui::run::Interface;
use crate::tui::run::screen::{ActionHint, CaptureMode, Step, ordered_browse_hints};
use crate::tui::sessions::SessionsEffect;
use crossterm::event::{KeyCode, KeyModifiers};

/// Legacy binding preserved during migration: Sessions currently owns `/` for local list search.
pub(super) const OWNS_SLASH: bool = true;

/// Local key binding descriptions owned by Sessions.
const BINDINGS: &[ActionHint] = &[
    ActionHint::new("Enter", "Resume"),
    ActionHint::new("/", "Find"),
    ActionHint::new("a", "Folders"),
    ActionHint::new("c", "Clear scope"),
    ActionHint::new("m", "Load more"),
    ActionHint::new("r", "Reload"),
];

/// Returns local binding descriptions for Sessions.
pub(super) const fn bindings() -> &'static [ActionHint] {
    BINDINGS
}

/// Classifies input ownership for Sessions (local search and Help capture browse globals).
pub(super) const fn capture_mode(interface: &Interface) -> CaptureMode {
    if interface.sessions.captures_digits() {
        CaptureMode::TextEdit
    } else {
        CaptureMode::Browse
    }
}

/// Returns ordered contextual action hints for Sessions.
pub(super) fn hints(interface: &Interface) -> Vec<ActionHint> {
    if interface.sessions.captures_digits() {
        return vec![
            ActionHint::new("Enter", "Apply"),
            ActionHint::new("Esc", "Cancel"),
        ];
    }
    ordered_browse_hints(
        ActionHint::new("Enter", "Resume"),
        &[
            ActionHint::new("/", "Find"),
            ActionHint::new("a", "Folders"),
        ],
        !interface.visits.is_at_root(),
        false,
    )
}

/// Handles one key on Sessions via the screen's legacy handler.
pub(super) fn handle_key(
    interface: &mut Interface,
    code: KeyCode,
    modifiers: KeyModifiers,
) -> Step {
    match interface.sessions.handle_key(code, modifiers) {
        SessionsEffect::None => Step::Stay,
        SessionsEffect::Back => interface.pop_visit(),
        SessionsEffect::Quit => Step::Quit,
        SessionsEffect::Reload => Step::LoadSessions,
        SessionsEffect::Launch(launch) => Step::Launch(launch),
    }
}
