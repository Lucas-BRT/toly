//! Input routing and legacy effect adapter for the Doctor screen.

use crate::tui::doctor::DoctorEffect;
use crate::tui::run::Interface;
use crate::tui::run::screen::{ActionHint, CaptureMode, Manage, Step, ordered_browse_hints};
use crossterm::event::{KeyCode, KeyModifiers};

/// Local key binding descriptions owned by Doctor.
const BINDINGS: &[ActionHint] = &[
    ActionHint::new("Enter", "Read finding"),
    ActionHint::new("Tab", "Section"),
    ActionHint::new("r", "Recheck"),
    ActionHint::new("?", "Help"),
];

/// Returns local binding descriptions for Doctor.
pub(super) const fn bindings() -> &'static [ActionHint] {
    BINDINGS
}

/// Classifies input ownership for Doctor (Help overlay captures browse globals).
pub(super) const fn capture_mode(interface: &Interface) -> CaptureMode {
    if interface.doctor.captures_digits() {
        CaptureMode::Modal
    } else {
        CaptureMode::Browse
    }
}

/// Returns ordered contextual action hints for Doctor.
pub(super) fn hints(interface: &Interface) -> Vec<ActionHint> {
    if interface.doctor.captures_digits() {
        return vec![ActionHint::new("Esc", "Close")];
    }
    ordered_browse_hints(
        ActionHint::new("Enter", "Read finding"),
        &[
            ActionHint::new("Tab", "Section"),
            ActionHint::new("r", "Recheck"),
        ],
        !interface.visits.is_at_root(),
        true,
    )
}

/// Handles one key on Doctor via the screen's legacy handler.
pub(super) fn handle_key(
    interface: &mut Interface,
    code: KeyCode,
    modifiers: KeyModifiers,
) -> Step {
    let effect = interface.doctor.handle_key(code, modifiers);
    on_effect(interface, effect)
}

/// Translates a legacy [`DoctorEffect`] into a loop [`Step`] and visit stack transition.
pub(super) fn on_effect(interface: &mut Interface, effect: DoctorEffect) -> Step {
    match effect {
        DoctorEffect::None => Step::Stay,
        DoctorEffect::Back => interface.pop_visit(),
        DoctorEffect::Quit => Step::Quit,
        DoctorEffect::Check => Step::Manage(Manage::Check),
    }
}
