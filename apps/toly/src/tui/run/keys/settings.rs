//! Input routing and legacy effect adapter for the Settings screen.

use crate::tui::maintenance::MaintenanceStart;
use crate::tui::run::Interface;
use crate::tui::run::screen::{
    ActionHint, CaptureMode, Manage, Screen, Step, SubjectId, ordered_browse_hints,
};
use crate::tui::settings::{SettingsEffect, Tab as SettingsTab};
use crossterm::event::{KeyCode, KeyModifiers};

/// Local key binding descriptions owned by Settings.
const BINDINGS: &[ActionHint] = &[
    ActionHint::new("Enter", "Open"),
    ActionHint::new("Space", "Toggle"),
    ActionHint::new("?", "Help"),
];

/// Returns local binding descriptions for Settings.
pub(super) const fn bindings() -> &'static [ActionHint] {
    BINDINGS
}

/// Classifies input ownership for Settings (overlays, locked selectors, and tool inputs capture globals).
pub(super) const fn capture_mode(interface: &Interface) -> CaptureMode {
    if interface.settings.captures_digits() {
        CaptureMode::Modal
    } else {
        CaptureMode::Browse
    }
}

/// Returns ordered contextual action hints for Settings.
pub(super) fn hints(interface: &Interface) -> Vec<ActionHint> {
    if interface.settings.captures_digits() {
        return vec![
            ActionHint::new("Enter", "Confirm"),
            ActionHint::new("Esc", "Cancel"),
        ];
    }
    ordered_browse_hints(
        ActionHint::new("Enter", interface.settings.selected_action()),
        &[],
        !interface.visits.is_at_root(),
        true,
    )
}

/// Handles one key on Settings via the screen's legacy handler.
pub(super) fn handle_key(
    interface: &mut Interface,
    code: KeyCode,
    modifiers: KeyModifiers,
) -> Step {
    let effect = interface.settings.handle_key(code, modifiers);
    on_effect(interface, effect)
}

/// Opens Settings on a specific maintenance category (`Setup` or `Updates`).
pub(super) fn open_maintenance(interface: &mut Interface, start: MaintenanceStart) -> Step {
    let tab = match start {
        MaintenanceStart::Setup => SettingsTab::Background,
        MaintenanceStart::Menu => SettingsTab::Updates,
    };
    interface.settings.open_tab(tab);
    interface.push_visit(None, Screen::Settings, Some(SubjectId::SettingsTab(tab)));
    Step::Manage(Manage::ReadPreferences)
}

/// Translates a legacy [`SettingsEffect`] into a loop [`Step`] and visit stack transition.
pub(super) fn on_effect(interface: &mut Interface, effect: SettingsEffect) -> Step {
    match effect {
        SettingsEffect::None => Step::Stay,
        SettingsEffect::Back => interface.pop_visit(),
        SettingsEffect::Quit => Step::Quit,
        SettingsEffect::Save(change) => Step::Manage(Manage::Prefer(change)),
        SettingsEffect::CalibrateAutocompact(preset) => {
            Step::Manage(Manage::CalibrateAutocompact(preset))
        }
        SettingsEffect::OpenTelemetry => {
            interface.push_visit(None, Screen::Telemetry, None);
            Step::LoadTelemetry(None)
        }
        SettingsEffect::OpenRouting => {
            interface.routing.open();
            interface.push_visit(
                Some(SubjectId::SettingsTab(SettingsTab::Routing)),
                Screen::Routing,
                None,
            );
            Step::Manage(Manage::ReadRouting)
        }
        SettingsEffect::OpenDoctor => {
            interface.doctor.open();
            interface.push_visit(None, Screen::Doctor, None);
            Step::Manage(Manage::Check)
        }
        SettingsEffect::CheckRelease => Step::Manage(Manage::SearchRelease),
        SettingsEffect::UpdateToly(tag) => Step::Update(tag),
        SettingsEffect::UpdateProviders => Step::UpdateProviders(None),
        SettingsEffect::ApplySetup(op) => Step::Manage(Manage::ApplySetup(op)),
        SettingsEffect::Tool(change) => Step::Manage(Manage::Tool(change)),
    }
}
