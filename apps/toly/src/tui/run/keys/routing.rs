//! Input routing and legacy effect adapter for the Routing screen.

use crate::tui::routing::RoutingEffect;
use crate::tui::run::Interface;
use crate::tui::run::screen::{ActionHint, CaptureMode, Manage, Step, ordered_browse_hints};
use crossterm::event::{KeyCode, KeyModifiers};

/// Local key binding descriptions owned by Routing.
const BINDINGS: &[ActionHint] = &[
    ActionHint::new("Enter", "Choose"),
    ActionHint::new("n", "New chain"),
    ActionHint::new("x", "Delete chain"),
    ActionHint::new("?", "Help"),
];

/// Returns local binding descriptions for Routing.
pub(super) const fn bindings() -> &'static [ActionHint] {
    BINDINGS
}

/// Classifies input ownership for Routing (chain editor, deletion confirm, locked selector, Help).
pub(super) const fn capture_mode(interface: &Interface) -> CaptureMode {
    if interface.routing.captures_digits() {
        CaptureMode::Modal
    } else {
        CaptureMode::Browse
    }
}

/// Returns ordered contextual action hints for Routing.
pub(super) fn hints(interface: &Interface) -> Vec<ActionHint> {
    if interface.routing.captures_digits() {
        return vec![
            ActionHint::new("Enter", "Save"),
            ActionHint::new("Esc", "Cancel"),
        ];
    }
    ordered_browse_hints(
        ActionHint::new("Enter", interface.routing.selected_action()),
        &[ActionHint::new("n", "New chain")],
        !interface.visits.is_at_root(),
        true,
    )
}

/// Handles one key on Routing via the screen's legacy handler.
pub(super) fn handle_key(
    interface: &mut Interface,
    code: KeyCode,
    modifiers: KeyModifiers,
) -> Step {
    let effect = interface.routing.handle_key(code, modifiers);
    on_effect(interface, effect)
}

/// Translates a legacy [`RoutingEffect`] into a loop [`Step`] and visit stack transition.
pub(super) fn on_effect(interface: &mut Interface, effect: RoutingEffect) -> Step {
    match effect {
        RoutingEffect::None => Step::Stay,
        RoutingEffect::Back => interface.pop_visit(),
        RoutingEffect::Quit => Step::Quit,
        RoutingEffect::Save(change) => Step::Manage(Manage::Route(change)),
    }
}
