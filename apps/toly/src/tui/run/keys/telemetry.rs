//! Input routing and legacy effect adapter for the Usage (`Telemetry`) screen.

use crate::tui::run::Interface;
use crate::tui::run::screen::{ActionHint, CaptureMode, Step, ordered_browse_hints};
use crate::tui::telemetry::TelemetryEffect;
use crossterm::event::{KeyCode, KeyModifiers};

/// Local key binding descriptions owned by Usage.
const BINDINGS: &[ActionHint] = &[
    ActionHint::new("Enter", "Details"),
    ActionHint::new("f", "Period/group"),
    ActionHint::new("r", "Refresh"),
    ActionHint::new("p", "Period"),
    ActionHint::new("g", "Group by"),
];

/// Returns local binding descriptions for Usage.
pub(super) const fn bindings() -> &'static [ActionHint] {
    BINDINGS
}

/// Classifies input ownership for Usage (Period/group controls and Help capture browse globals).
pub(super) const fn capture_mode(interface: &Interface) -> CaptureMode {
    if interface.telemetry.captures_digits() {
        CaptureMode::Modal
    } else {
        CaptureMode::Browse
    }
}

/// Returns ordered contextual action hints for Usage.
pub(super) fn hints(interface: &Interface) -> Vec<ActionHint> {
    if interface.telemetry.in_controls() {
        return vec![
            ActionHint::new("Enter", "Apply"),
            ActionHint::new("Esc", "Cancel"),
        ];
    }
    if interface.telemetry.captures_digits() {
        return vec![ActionHint::new("Esc", "Close")];
    }
    ordered_browse_hints(
        ActionHint::new("Enter", "Details"),
        &[
            ActionHint::new("f", "Period/group"),
            ActionHint::new("r", "Refresh"),
        ],
        !interface.visits.is_at_root(),
        true,
    )
}

/// Handles one key on Usage via the screen's handler.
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::run::agents::AgentRoute;
    use crate::tui::accounts::AccountsData;
    use crate::tui::home::{HomeData, HomeModel};
    use crate::tui::run::appearance::UiOptions;
    use crate::tui::run::host::Surroundings;
    use crate::tui::run::screen::{Screen, Shown};
    use crate::tui::testing::fixtures::{IsolatedTestPaths, fixed_now};
    use std::path::Path;
    use std::time::Duration;
    use toly_core::AccountConfig;
    use toly_store::{AppConfig, RuntimeState};

    fn make_interface(isolated: &IsolatedTestPaths) -> Interface {
        let env = isolated.env_map();
        let mut options = UiOptions::resolve(&AppConfig::default(), |key| {
            if key == "NO_COLOR" {
                Some(std::ffi::OsString::from("1"))
            } else {
                env.get(key).cloned()
            }
        });
        options.first_run = false;
        let mut interface = Interface::new(options, isolated.home().to_path_buf());
        interface.on_key(
            KeyCode::Char('4'),
            KeyModifiers::NONE,
            Shown {
                model: &HomeModel::new(HomeData {
                    accounts: &[],
                    statuses: &[],
                    routes: &[],
                    probed: None,
                    update: None,
                    now: fixed_now(),
                }),
                routes: &[],
                data: AccountsData {
                    accounts: &[],
                    statuses: &[],
                    now: fixed_now(),
                },
                probed: None,
                profile: &|_: &AccountConfig| String::new(),
                surroundings: &Surroundings {
                    state_file: Path::new("state.json"),
                    project: String::new(),
                    default_policy: String::new(),
                    chains: Vec::new(),
                    update: None,
                },
                preview: None,
            },
            Duration::ZERO,
        );
        interface
    }

    #[test]
    fn telemetry_key_adapter_respects_modal_capture_and_back_navigation() {
        let isolated = IsolatedTestPaths::new();
        let mut interface = make_interface(&isolated);
        assert_eq!(interface.screen, Screen::Telemetry);
        assert_eq!(capture_mode(&interface), CaptureMode::Browse);

        let state = RuntimeState::default();
        let routes: Vec<AgentRoute> = Vec::new();
        let model = HomeModel::new(HomeData {
            accounts: &[],
            statuses: &state.statuses,
            routes: &routes,
            probed: None,
            update: None,
            now: fixed_now(),
        });
        let profile = |_: &AccountConfig| String::new();
        let surroundings = Surroundings {
            state_file: Path::new("state.json"),
            project: String::new(),
            default_policy: String::new(),
            chains: Vec::new(),
            update: None,
        };
        let shown = Shown {
            model: &model,
            routes: &routes,
            data: AccountsData {
                accounts: &[],
                statuses: &state.statuses,
                now: fixed_now(),
            },
            probed: None,
            profile: &profile,
            surroundings: &surroundings,
            preview: None,
        };

        // Refresh emits LoadTelemetry(None).
        assert_eq!(
            interface.on_key(
                KeyCode::Char('r'),
                KeyModifiers::NONE,
                shown,
                Duration::ZERO
            ),
            Step::LoadTelemetry(None)
        );

        // `f` opens Controls in Modal capture mode; `q` and `1` cannot escape it.
        assert_eq!(
            interface.on_key(
                KeyCode::Char('f'),
                KeyModifiers::NONE,
                shown,
                Duration::ZERO
            ),
            Step::Stay
        );
        assert_eq!(capture_mode(&interface), CaptureMode::Modal);
        assert_eq!(hints(&interface)[0], ActionHint::new("Enter", "Apply"));
        assert_eq!(
            interface.on_key(
                KeyCode::Char('q'),
                KeyModifiers::NONE,
                shown,
                Duration::ZERO
            ),
            Step::Stay
        );
        assert_eq!(
            interface.on_key(
                KeyCode::Char('1'),
                KeyModifiers::NONE,
                shown,
                Duration::ZERO
            ),
            Step::Stay
        );
        assert_eq!(interface.screen, Screen::Telemetry);

        // Esc closes Controls; second Esc pops back to Home.
        assert_eq!(
            interface.on_key(KeyCode::Esc, KeyModifiers::NONE, shown, Duration::ZERO),
            Step::Stay
        );
        assert_eq!(capture_mode(&interface), CaptureMode::Browse);
        assert_eq!(
            interface.on_key(KeyCode::Esc, KeyModifiers::NONE, shown, Duration::ZERO),
            Step::Stay
        );
        assert_eq!(interface.screen, Screen::Home);
    }
}
