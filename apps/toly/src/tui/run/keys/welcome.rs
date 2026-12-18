//! Input routing and legacy effect adapter for the first-run Welcome flow.

use crate::tui::run::Interface;
use crate::tui::run::screen::{ActionHint, CaptureMode, Manage, Step};
use crate::tui::welcome::WelcomeEffect;
use crossterm::event::{KeyCode, KeyModifiers};

/// Local key binding descriptions owned by Welcome.
const BINDINGS: &[ActionHint] = &[
    ActionHint::new("Enter", "Continue"),
    ActionHint::new("Space", "Mark"),
    ActionHint::new("Ctrl-G", "Import"),
    ActionHint::new("Esc", "Skip setup"),
];

/// Returns local binding descriptions for Welcome.
pub(super) const fn bindings() -> &'static [ActionHint] {
    BINDINGS
}

/// Welcome is a modal onboarding sequence: `1`-`6` jumps and `/` Menu are blocked.
pub(super) const fn capture_mode(_: &Interface) -> CaptureMode {
    CaptureMode::Modal
}

/// Returns ordered contextual action hints for Welcome.
pub(super) fn hints(_: &Interface) -> Vec<ActionHint> {
    vec![
        ActionHint::new("Enter", "Continue"),
        ActionHint::new("Space", "Mark"),
        ActionHint::new("Esc", "Skip"),
    ]
}

/// Handles one key on Welcome via the screen's legacy handler.
pub(super) fn handle_key(
    interface: &mut Interface,
    code: KeyCode,
    modifiers: KeyModifiers,
) -> Step {
    let effect = interface.welcome.handle_key(code, modifiers);
    on_effect(interface, effect)
}

/// Translates a legacy [`WelcomeEffect`] into a loop [`Step`].
pub(super) fn on_effect(_interface: &mut Interface, effect: WelcomeEffect) -> Step {
    match effect {
        WelcomeEffect::None => Step::Stay,
        WelcomeEffect::Quit => Step::Quit,
        effect => Step::Manage(Manage::Welcome(effect)),
    }
}
