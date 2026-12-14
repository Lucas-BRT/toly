//! Input routing and legacy effect adapter for the Usage (`Telemetry`) screen.

use crate::tui::run::Interface;
use crate::tui::run::screen::{ActionHint, CaptureMode, Step, ordered_browse_hints};
use crate::tui::telemetry::TelemetryEffect;
use crossterm::event::{KeyCode, KeyModifiers};

/// Local key binding descriptions owned by Usage.
const BINDINGS: &[ActionHint] = &[
    ActionHint::new("Enter", "Details"),
    ActionHint::new("p", "Period"),
    ActionHint::new("g", "Group by"),
    ActionHint::new("r", "Refresh"),
];

/// Returns local binding descriptions for Usage.
pub(super) const fn bindings() -> &'static [ActionHint] {
    BINDINGS
}

/// Classifies input ownership for Usage (locked selectors and Help capture browse globals).
pub(super) const fn capture_mode(interface: &Interface) -> CaptureMode {
    if interface.telemetry.captures_digits() {
        CaptureMode::Modal
    } else {
        CaptureMode::Browse
    }
}

/// Returns ordered contextual action hints for Usage.
pub(super) fn hints(interface: &Interface) -> Vec<ActionHint> {
    if interface.telemetry.captures_digits() {
        return vec![
            ActionHint::new("Enter", "Choose"),
            ActionHint::new("Esc", "Cancel"),
        ];
    }
    ordered_browse_hints(
        ActionHint::new("Enter", "Details"),
        &[
            ActionHint::new("p", "Period"),
            ActionHint::new("g", "Group"),
        ],
        !interface.visits.is_at_root(),
        true,
    )
}

/// Handles one key on Usage via the screen's legacy handler.
pub(super) fn handle_key(
    interface: &mut Interface,
    code: KeyCode,
    modifiers: KeyModifiers,
) -> Step {
    match interface.telemetry.handle_key(code, modifiers) {
        TelemetryEffect::None => Step::Stay,
        TelemetryEffect::Back => interface.pop_visit(),
        TelemetryEffect::Quit => Step::Quit,
        TelemetryEffect::Refresh => Step::LoadTelemetry(None),
    }
}
