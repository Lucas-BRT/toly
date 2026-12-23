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
    if !interface.telemetry.in_overview() {
        return vec![
            ActionHint::new("Up/Down", "Scroll"),
            ActionHint::new("r", "Refresh"),
            ActionHint::new("Esc", "Back"),
            ActionHint::new("/", "Menu"),
            ActionHint::new("?", "Help"),
            ActionHint::new("q", "Quit"),
        ];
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
    let code = if code == KeyCode::Right && interface.telemetry.in_overview() {
        KeyCode::Enter
    } else {
        code
    };
    match interface.telemetry.handle_key(code, modifiers) {
        TelemetryEffect::None => Step::Stay,
        TelemetryEffect::Back => interface.pop_visit(),
        TelemetryEffect::Quit => Step::Quit,
        TelemetryEffect::Refresh => Step::LoadTelemetry(None),
    }
}

/// Resets Usage out of Help, Controls, or Detail back to Overview across top-level tab jumps.
pub(super) fn reset_to_overview(interface: &mut Interface) {
    // At most two layers (Help over Controls/Detail, then Controls/Detail -> Overview);
    // Overview itself returns TelemetryEffect::Back without mutating state.
    for _ in 0..2 {
        if interface.telemetry.captures_digits() {
            let _ = interface
                .telemetry
                .handle_key(KeyCode::Esc, KeyModifiers::NONE);
        }
    }
    let _ = interface
        .telemetry
        .handle_key(KeyCode::Esc, KeyModifiers::NONE);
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
    use crate::tui::testing::{ColorCapability, RenderedFrame, Viewport};
    use ratatui::Terminal;
    use ratatui::backend::TestBackend;
    use std::path::Path;
    use std::time::Duration;
    use toly_core::{
        AccountConfig, AccountTelemetrySummary, ProviderKind, SessionTelemetrySummary, TokenUsage,
    };
    use toly_store::{AppConfig, RuntimeState, TelemetryStore};

    const ACCEPT_VIEWPORTS: [Viewport; 3] = [
        Viewport::new(80, 24),
        Viewport::new(120, 40),
        Viewport::new(200, 55),
    ];

    fn make_interface_with(isolated: &IsolatedTestPaths, capability: ColorCapability) -> Interface {
        let mut env = isolated.env_map();
        for (key, value) in capability.env_vars() {
            env.insert(key, std::ffi::OsString::from(value));
        }
        let mut options = UiOptions::resolve(&AppConfig::default(), |key| env.get(key).cloned());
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

    fn make_interface(isolated: &IsolatedTestPaths) -> Interface {
        make_interface_with(isolated, ColorCapability::Monochrome)
    }

    fn seed_multi_group_telemetry(interface: &mut Interface, count: usize) {
        let now = fixed_now();
        let mut summaries = Vec::with_capacity(count);
        for idx in 0..count {
            let (name, scale, cost) = match idx {
                0 => ("claude-work".to_owned(), 10u64, 4.20),
                1 => ("codex-home".to_owned(), 5u64, 2.10),
                n => (format!("acc-{n:02}"), 1u64, 0.42),
            };
            let usage = TokenUsage {
                uncached_input: 10_000 * scale,
                cache_read: 90_000 * scale,
                cache_write_5m: 5_000 * scale,
                output: 2_000 * scale,
                ..TokenUsage::default()
            };
            let provider = if idx % 2 == 0 {
                ProviderKind::Claude
            } else {
                ProviderKind::Codex
            };
            let id: toly_core::AccountId = name.parse().expect("id");
            summaries.push(AccountTelemetrySummary {
                account_id: id,
                provider,
                sessions_scanned: 1,
                turns: 3,
                usage,
                latest_context: None,
                avg_ttft_ms: Some(900),
                reported_cost_usd: Some(cost),
                last_activity: Some(now),
                static_overhead: toly_core::StaticContextOverhead::default(),
                recent_sessions: vec![SessionTelemetrySummary {
                    session_id: format!("ses-{idx}"),
                    model: Some("claude-sonnet-5-5".to_owned()),
                    last_activity: Some(now),
                    turns: 3,
                    usage,
                    reported_cost_usd: Some(cost),
                    ..SessionTelemetrySummary::default()
                }],
            });
        }
        let mut store = TelemetryStore::default();
        store.record_accounts(&summaries, now);
        interface.telemetry.set_store(store);
        interface.telemetry.set_summaries(summaries, None);
    }

    fn draw_interface(
        interface: &Interface,
        shown: Shown<'_>,
        viewport: Viewport,
    ) -> RenderedFrame {
        let mut terminal =
            Terminal::new(TestBackend::new(viewport.columns, viewport.rows)).expect("terminal");
        interface
            .draw(&mut terminal, shown, Duration::ZERO)
            .expect("draw");
        RenderedFrame::from_buffer(terminal.backend().buffer().clone())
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

    fn with_shown(run: impl FnOnce(Shown<'_>)) {
        let now = fixed_now();
        let state = RuntimeState::default();
        let routes: Vec<AgentRoute> = Vec::new();
        let model = HomeModel::new(HomeData {
            accounts: &[],
            statuses: &state.statuses,
            routes: &routes,
            probed: None,
            update: None,
            now,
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
                now,
            },
            probed: None,
            profile: &profile,
            surroundings: &surroundings,
            preview: None,
        };
        run(shown);
    }

    fn press(interface: &mut Interface, code: KeyCode, shown: Shown<'_>) -> Step {
        interface.on_key(code, KeyModifiers::NONE, shown, Duration::ZERO)
    }

    #[test]
    fn usage_detail_escape_releases_digit_to_browse() {
        with_shown(|shown| {
            let isolated = IsolatedTestPaths::new();
            let mut interface = make_interface(&isolated);
            let render_text = |iface: &Interface| {
                draw_interface(iface, shown, ACCEPT_VIEWPORTS[0]).single_spaced_text()
            };

            // Empty overview has no row action; `1` still jumps directly to Launch.
            assert_eq!(press(&mut interface, KeyCode::Enter, shown), Step::Stay);
            assert_eq!(capture_mode(&interface), CaptureMode::Browse);
            assert_eq!(press(&mut interface, KeyCode::Char('1'), shown), Step::Stay);
            assert_eq!(interface.screen, Screen::Home);

            // Populated Usage: enter Telemetry, switch to All time, open Detail, Esc -> Overview, `1` -> Home.
            assert_eq!(
                press(&mut interface, KeyCode::Char('4'), shown),
                Step::LoadTelemetry(None)
            );
            seed_multi_group_telemetry(&mut interface, 2);
            for _ in 0..3 {
                press(&mut interface, KeyCode::Char('p'), shown);
            }
            assert_eq!(press(&mut interface, KeyCode::Enter, shown), Step::Stay);
            assert!(interface.telemetry.in_detail());
            let detail_text = render_text(&interface);
            assert!(!detail_text.contains("Toly / Usage"), "{detail_text}");
            assert_eq!(capture_mode(&interface), CaptureMode::Browse);

            assert_eq!(press(&mut interface, KeyCode::Esc, shown), Step::Stay);
            assert!(interface.telemetry.in_overview());
            let overview_text = render_text(&interface);
            assert!(!overview_text.contains("Toly / Usage"), "{overview_text}");
            assert!(overview_text.contains("▸ claude-work"), "{overview_text}");
            assert_eq!(capture_mode(&interface), CaptureMode::Browse);
            assert_eq!(press(&mut interface, KeyCode::Char('1'), shown), Step::Stay);
            assert_eq!(interface.screen, Screen::Home);
        });
    }

    #[test]
    fn usage_detail_tab_reentry_and_help_capture_behave_consistently() {
        with_shown(|shown| {
            let isolated = IsolatedTestPaths::new();
            let mut interface = make_interface(&isolated);
            seed_multi_group_telemetry(&mut interface, 2);
            for _ in 0..3 {
                press(&mut interface, KeyCode::Char('p'), shown);
            }

            // Jumping directly from Detail with `1` and re-entering Usage with `4` lands on Overview.
            assert_eq!(press(&mut interface, KeyCode::Enter, shown), Step::Stay);
            assert!(interface.telemetry.in_detail());
            assert_eq!(press(&mut interface, KeyCode::Char('1'), shown), Step::Stay);
            assert_eq!(interface.screen, Screen::Home);
            assert_eq!(
                press(&mut interface, KeyCode::Char('4'), shown),
                Step::LoadTelemetry(None)
            );
            let reopened =
                draw_interface(&interface, shown, ACCEPT_VIEWPORTS[0]).single_spaced_text();
            assert!(interface.telemetry.in_overview());
            assert!(!reopened.contains("Toly / Usage"), "{reopened}");
            assert!(reopened.contains("Enter Details"), "{reopened}");

            // Help inside Detail captures `1`; Esc closes Help, second Esc closes Detail, then `1` jumps to Launch.
            assert_eq!(press(&mut interface, KeyCode::Enter, shown), Step::Stay);
            assert_eq!(press(&mut interface, KeyCode::Char('?'), shown), Step::Stay);
            assert_eq!(interface.capture_mode(), CaptureMode::Modal);
            assert!(interface.menu_origin.is_some());
            assert!(interface.home.is_help());
            let help = draw_interface(&interface, shown, ACCEPT_VIEWPORTS[0]).single_spaced_text();
            assert!(help.contains("Scroll"), "{help}");
            assert!(!help.contains("Period/group"), "{help}");
            assert!(!help.contains("Enter Details"), "{help}");
            assert_eq!(press(&mut interface, KeyCode::Char('1'), shown), Step::Stay);
            assert_eq!(interface.screen, Screen::Telemetry);
            assert_eq!(press(&mut interface, KeyCode::Esc, shown), Step::Stay);
            assert!(interface.telemetry.in_detail());
            assert_eq!(press(&mut interface, KeyCode::Esc, shown), Step::Stay);
            assert_eq!(press(&mut interface, KeyCode::Char('1'), shown), Step::Stay);
            assert_eq!(interface.screen, Screen::Home);
        });
    }

    #[test]
    fn usage_viewports_colors_and_stable_resize_identity() {
        with_shown(|shown| {
            for capability in [ColorCapability::Monochrome, ColorCapability::TrueColor] {
                let isolated = IsolatedTestPaths::new();
                let mut interface = make_interface_with(&isolated, capability);
                seed_multi_group_telemetry(&mut interface, 24);
                for _ in 0..3 {
                    press(&mut interface, KeyCode::Char('p'), shown);
                }
                press(&mut interface, KeyCode::Down, shown);

                for viewport in ACCEPT_VIEWPORTS {
                    let frame = draw_interface(&interface, shown, viewport);
                    frame.assert_bounds();
                    frame.assert_color_capability(capability);
                    // The footer attaches below the content on large tiers, so only
                    // require its hints on screen.
                    let footer_text = frame.single_spaced_text();
                    for hint in ["Enter Details", "Esc Back", "/ Menu", "? Help"] {
                        assert!(footer_text.contains(hint), "missing {hint} at {viewport}");
                    }
                    frame.assert_unique_marker("▸ ");
                    let text = frame.single_spaced_text();
                    assert!(
                        text.contains("▸ codex-home"),
                        "selection lost at {viewport} ({capability:?}):\n{text}"
                    );
                    if viewport.columns <= 120 {
                        let body_rows = frame.rows();
                        let body_slice =
                            &body_rows[3..usize::from(viewport.rows.saturating_sub(3))];
                        let occupied = body_slice.iter().filter(|r| !r.trim().is_empty()).count();
                        assert!(
                            occupied * 3 >= body_slice.len() * 2,
                            "body left more than 1/3 empty at {viewport}: {occupied}/{}",
                            body_slice.len()
                        );
                    }
                }

                press(&mut interface, KeyCode::Right, shown);
                assert!(interface.telemetry.in_detail());
                for viewport in ACCEPT_VIEWPORTS {
                    let frame = draw_interface(&interface, shown, viewport);
                    frame.assert_bounds();
                    frame.assert_color_capability(capability);
                    // The footer attaches below the content on large tiers, so only
                    // require its hints on screen.
                    let footer_text = frame.single_spaced_text();
                    for hint in ["Up/Down Scroll", "Esc Back", "/ Menu", "? Help"] {
                        assert!(footer_text.contains(hint), "missing {hint} at {viewport}");
                    }
                    assert!(!frame.single_spaced_text().contains("Toly / Usage"));
                }
                press(&mut interface, KeyCode::Esc, shown);
                let restored = draw_interface(&interface, shown, ACCEPT_VIEWPORTS[0]);
                assert!(interface.telemetry.in_overview());
                assert!(restored.single_spaced_text().contains("▸ codex-home"));
            }
        });
    }

    #[test]
    fn usage_cache_first_input_literal_editor_digits_and_terminal_ownership() {
        use crate::tui::run::screen::InputOwner;

        with_shown(|shown| {
            let isolated = IsolatedTestPaths::new();
            let mut interface = make_interface(&isolated);
            seed_multi_group_telemetry(&mut interface, 4);
            for _ in 0..3 {
                press(&mut interface, KeyCode::Char('p'), shown);
            }
            interface.telemetry.set_refreshing(true);
            let refreshing_frame = draw_interface(&interface, shown, ACCEPT_VIEWPORTS[0]);
            assert!(
                refreshing_frame.single_spaced_text().contains("Checking"),
                "{}",
                refreshing_frame.single_spaced_text()
            );
            assert_eq!(press(&mut interface, KeyCode::Down, shown), Step::Stay);
            assert_eq!(press(&mut interface, KeyCode::Enter, shown), Step::Stay);

            // Literal digits in `/` Menu opened from Usage Detail must not trigger tab jumps.
            assert_eq!(press(&mut interface, KeyCode::Char('/'), shown), Step::Stay);
            assert_eq!(press(&mut interface, KeyCode::Char('1'), shown), Step::Stay);
            assert_eq!(press(&mut interface, KeyCode::Esc, shown), Step::Stay);
            assert_eq!(interface.screen, Screen::Telemetry);
            assert!(interface.telemetry.in_detail());

            // Terminal ownership: Child owner blocks all dashboard keys including Ctrl+C, `1`, `Esc`.
            interface.input_owner = InputOwner::Child;
            for (code, mods) in [
                (KeyCode::Char('c'), KeyModifiers::CONTROL),
                (KeyCode::Char('1'), KeyModifiers::NONE),
                (KeyCode::Esc, KeyModifiers::NONE),
                (KeyCode::Char('q'), KeyModifiers::NONE),
            ] {
                assert_eq!(
                    interface.on_key(code, mods, shown, Duration::ZERO),
                    Step::Stay
                );
                assert_eq!(interface.screen, Screen::Telemetry);
            }
            interface.input_owner = InputOwner::Dashboard;

            assert_eq!(press(&mut interface, KeyCode::Esc, shown), Step::Stay);
            assert_eq!(press(&mut interface, KeyCode::Char('1'), shown), Step::Stay);
            assert_eq!(interface.screen, Screen::Home);
        });
    }
}
