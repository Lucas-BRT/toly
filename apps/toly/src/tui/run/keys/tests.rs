use super::*;
use crate::ops::release::ReleaseCheck;
use crate::run::agents::{AgentRoute, AgentTarget};
use crate::run::decision::{Selection, SelectionReason};
use crate::run::routing::RunRequest;
use crate::run::spawn::AgentExit;
use crate::tui::accounts::AccountsData;
use crate::tui::home::{HomeData, HomeModel};
use crate::tui::launch::{SessionEnd, SessionRecord, SummaryState};
use crate::tui::routing::{ChainSummary, RoutingChange, RoutingView};
use crate::tui::run::screen::{Ended, Manage, Preview};
use crate::tui::run::{Surroundings, UiOptions};
use crate::tui::settings::{PreferenceChange, Preferences};
use crate::tui::welcome::{WelcomeEffect, WelcomeState};
use chrono::Utc;
use std::path::Path;
use toly_core::{AccountConfig, ModelBucket, ProviderKind, SelectionPolicy};
use toly_store::{AppConfig, RuntimeState};

/// What the keys act on, with one account and no recommended agent.
struct World {
    accounts: Vec<AccountConfig>,
    routes: Vec<AgentRoute>,
    state: RuntimeState,
    surroundings: Surroundings<'static>,
    preview: Preview,
}

impl World {
    fn new() -> Self {
        Self {
            accounts: vec![AccountConfig::new(
                "work".parse().expect("id"),
                ProviderKind::Codex,
                "Work".parse().expect("label"),
            )],
            routes: Vec::new(),
            state: RuntimeState::default(),
            surroundings: Surroundings {
                state_file: Path::new("state.json"),
                project: String::new(),
                default_policy: String::new(),
                chains: Vec::new(),
                update: None,
            },
            preview: Preview {
                request: Err("nothing to run".to_owned()),
                plan: Err("nothing to run".to_owned()),
            },
        }
    }

    fn runnable() -> Self {
        let claude = AccountConfig::new(
            "claude-work".parse().expect("id"),
            ProviderKind::Claude,
            "Work".parse().expect("label"),
        );
        let codex = AccountConfig::new(
            "codex-home".parse().expect("id"),
            ProviderKind::Codex,
            "Home".parse().expect("label"),
        );
        let route = AgentRoute {
            target: AgentTarget::Provider(ProviderKind::Claude),
            selection: Ok(Selection {
                account: claude.clone(),
                bucket: ModelBucket::default_bucket(),
                reason: SelectionReason::Policy,
            }),
        };
        let request = AgentTarget::Provider(ProviderKind::Claude).request(false);
        Self {
            accounts: vec![claude, codex],
            routes: vec![route],
            state: RuntimeState::default(),
            surroundings: Surroundings {
                state_file: Path::new("state.json"),
                project: "~/demo".to_owned(),
                default_policy: "most-quota".to_owned(),
                chains: Vec::new(),
                update: None,
            },
            preview: Preview {
                request: Ok(request),
                plan: Err("dry run".to_owned()),
            },
        }
    }

    fn send(&self, interface: &mut Interface, code: KeyCode, modifiers: KeyModifiers) -> Step {
        let data = AccountsData {
            accounts: &self.accounts,
            statuses: &self.state.statuses,
            now: Utc::now(),
        };
        let model = HomeModel::new(HomeData {
            accounts: data.accounts,
            statuses: data.statuses,
            routes: &self.routes,
            probed: None,
            update: None,
            now: data.now,
        });
        let profile = |_: &AccountConfig| String::new();
        let shown = Shown {
            surroundings: &self.surroundings,
            routes: &self.routes,
            preview: Some(&self.preview),
            model: &model,
            data,
            probed: None,
            profile: &profile,
        };
        interface.on_key(code, modifiers, shown, Duration::ZERO)
    }

    fn press(&self, interface: &mut Interface, code: KeyCode) -> Step {
        self.send(interface, code, KeyModifiers::NONE)
    }

    fn interrupt(&self, interface: &mut Interface) -> Step {
        self.send(interface, KeyCode::Char('c'), KeyModifiers::CONTROL)
    }

    fn render(&self, interface: &Interface, width: u16, height: u16) -> String {
        let data = AccountsData {
            accounts: &self.accounts,
            statuses: &self.state.statuses,
            now: Utc::now(),
        };
        let model = HomeModel::new(HomeData {
            accounts: data.accounts,
            statuses: data.statuses,
            routes: &self.routes,
            probed: None,
            update: None,
            now: data.now,
        });
        let shown = Shown {
            surroundings: &self.surroundings,
            routes: &self.routes,
            preview: Some(&self.preview),
            model: &model,
            data,
            probed: None,
            profile: &|_| String::new(),
        };
        let mut terminal =
            ratatui::Terminal::new(ratatui::backend::TestBackend::new(width, height))
                .expect("terminal");
        interface
            .draw(&mut terminal, shown, Duration::ZERO)
            .expect("draw");
        let lines: Vec<String> = terminal
            .backend()
            .buffer()
            .content()
            .chunks(usize::from(width))
            .map(|row| {
                row.iter()
                    .map(ratatui::buffer::Cell::symbol)
                    .collect::<String>()
                    .trim_end()
                    .to_owned()
            })
            .collect();
        format!("{}\n", lines.join("\n"))
    }
}

fn on(screen: Screen) -> Interface {
    let mut interface = Interface::new(
        UiOptions::resolve(&AppConfig::default(), |_| None),
        std::path::PathBuf::from("."),
    );
    interface.screen = screen;
    interface.visits.sync_screen(screen);
    interface
}

#[test]
fn startup_enters_welcome_on_first_run_and_home_directly_otherwise() {
    let mut options = UiOptions::resolve(&AppConfig::default(), |_| None);
    let first_run = Interface::new(options, std::path::PathBuf::from("."));
    assert_eq!(first_run.screen, Screen::Welcome);
    assert!(!first_run.legacy_tab_focus);

    options.first_run = false;
    let interface = Interface::new(options, std::path::PathBuf::from("."));
    assert_eq!(interface.screen, Screen::Home);
    assert!(!interface.legacy_tab_focus);
    assert!(interface.visits.is_at_root());
}

#[test]
fn horizontal_navigation_enters_and_leaves_the_adjacent_launch_column() {
    let world = World::runnable();
    let mut interface = on(Screen::Home);

    assert!(!interface.home.account_list_focused());
    assert_eq!(world.press(&mut interface, KeyCode::Right), Step::Stay);
    assert!(interface.home.account_list_focused());
    let step = world.press(&mut interface, KeyCode::Enter);
    assert!(matches!(
        step,
        Step::Launch(request)
            if request.1.account.as_ref().is_some_and(|account| account.to_string() == "claude-work")
    ));

    let mut interface = on(Screen::Home);
    assert_eq!(world.press(&mut interface, KeyCode::Right), Step::Stay);
    assert_eq!(world.press(&mut interface, KeyCode::Left), Step::Stay);
    assert!(!interface.home.account_list_focused());
}

#[test]
fn tab_moves_linearly_when_the_screen_has_no_section_cycle() {
    let world = World::new();
    let mut via_tab = on(Screen::Home);
    let mut via_down = on(Screen::Home);
    assert_eq!(world.press(&mut via_tab, KeyCode::Tab), Step::Stay);
    assert_eq!(world.press(&mut via_down, KeyCode::Down), Step::Stay);
    assert_eq!(
        world.press(&mut via_tab, KeyCode::Enter),
        world.press(&mut via_down, KeyCode::Enter)
    );
}

#[test]
fn control_c_quits_from_every_screen() {
    let world = World::new();
    for screen in [
        Screen::Home,
        Screen::Accounts,
        Screen::Options,
        Screen::Routing,
        Screen::Settings,
        Screen::Doctor,
        Screen::Sessions,
        Screen::Welcome,
        Screen::Summary,
    ] {
        let mut interface = on(screen);
        if matches!(screen, Screen::Options) {
            world.open_options(&mut interface);
        }
        assert_eq!(world.interrupt(&mut interface), Step::Quit, "{screen:?}");
    }
}

impl World {
    /// Opens the run options from the home, on the only account.
    fn open_options(&self, interface: &mut Interface) {
        interface.screen = Screen::Home;
        self.command(interface, "work");
        self.press(interface, KeyCode::Esc);
        interface.screen = Screen::Home;
        self.press(interface, KeyCode::Char('o'));
    }

    /// Types `text` on the home and takes the first line that matches.
    fn command(&self, interface: &mut Interface, text: &str) -> Step {
        if !text.starts_with('/') {
            self.press(interface, KeyCode::Tab);
        }
        for letter in text.chars() {
            self.press(interface, KeyCode::Char(letter));
        }
        self.press(interface, KeyCode::Enter)
    }
}

#[test]
fn each_command_of_the_home_opens_its_screen_and_asks_for_what_it_shows() {
    let world = World::new();
    let cases = [
        ("/probe", Step::Probe, Screen::Home),
        ("/quit", Step::Quit, Screen::Home),
        ("/accounts", Step::Stay, Screen::Accounts),
        (
            "/import",
            Step::Manage(Manage::ReadImport),
            Screen::Accounts,
        ),
        ("/doctor", Step::Manage(Manage::Check), Screen::Doctor),
        (
            "/routing",
            Step::Manage(Manage::ReadRouting),
            Screen::Routing,
        ),
        (
            "/settings",
            Step::Manage(Manage::ReadPreferences),
            Screen::Settings,
        ),
        (
            "/setup",
            Step::Manage(Manage::ReadPreferences),
            Screen::Settings,
        ),
        (
            "/update",
            Step::Manage(Manage::ReadPreferences),
            Screen::Settings,
        ),
        (
            "/uninstall",
            Step::Manage(Manage::ReadPreferences),
            Screen::Settings,
        ),
    ];

    for (command, step, screen) in cases {
        let mut interface = on(Screen::Home);
        assert_eq!(world.command(&mut interface, command), step, "{command}");
        assert_eq!(interface.screen, screen, "{command}");
    }
}

#[test]
fn escape_from_secondary_screens_pops_to_home() {
    let world = World::new();
    for screen in [
        Screen::Accounts,
        Screen::Settings,
        Screen::Doctor,
        Screen::Sessions,
        Screen::Telemetry,
        Screen::Routing,
    ] {
        let mut interface = on(screen);
        assert_eq!(world.press(&mut interface, KeyCode::Esc), Step::Stay);
        assert_eq!(interface.screen, Screen::Home, "{screen:?}");
        assert!(interface.visits.is_at_root(), "{screen:?}");
    }
}

#[test]
fn the_accounts_screen_asks_the_loop_for_what_its_keys_need() {
    let world = World::new();
    let mut interface = on(Screen::Accounts);

    assert_eq!(world.press(&mut interface, KeyCode::Char('r')), Step::Probe);
    // The progress of the probe stays on top until it is closed.
    assert_eq!(world.press(&mut interface, KeyCode::Esc), Step::Stay);
    assert_eq!(interface.screen, Screen::Accounts);
    assert_eq!(
        world.press(&mut interface, KeyCode::Char('l')),
        Step::Login("work".parse().expect("id"))
    );
}

#[test]
fn a_new_routing_value_is_handed_to_the_loop_to_save() {
    let world = World::new();
    let mut interface = on(Screen::Routing);
    interface.routing.open();
    interface.routing.show(RoutingView {
        directory: "~/demo".to_owned(),
        file: "~/demo/.toly.toml".to_owned(),
        file_exists: false,
        project_policy: None,
        project_chain: None,
        preferences: Vec::new(),
        queues: Vec::new(),
        global_policy: SelectionPolicy::MostQuota,
        known_targets: Vec::new(),
        chains: Vec::<ChainSummary>::new(),
    });

    for code in [KeyCode::Enter, KeyCode::Right, KeyCode::Right] {
        assert_eq!(world.press(&mut interface, code), Step::Stay);
    }
    assert_eq!(
        world.press(&mut interface, KeyCode::Enter),
        Step::Manage(Manage::Route(RoutingChange::ProjectPolicy(Some(
            SelectionPolicy::Priority
        ))))
    );
}

#[test]
fn a_new_preference_is_handed_to_the_loop_to_save() {
    let world = World::new();
    let mut interface = on(Screen::Settings);
    interface.settings.open();
    interface
        .settings
        .show(Preferences::of(&AppConfig::default()));

    // Enter items pane, open Theme choices, select the next value, and save.
    assert_eq!(world.press(&mut interface, KeyCode::Right), Step::Stay);
    assert_eq!(world.press(&mut interface, KeyCode::Enter), Step::Stay);
    assert_eq!(world.press(&mut interface, KeyCode::Down), Step::Stay);
    assert!(matches!(
        world.press(&mut interface, KeyCode::Enter),
        Step::Manage(Manage::Prefer(PreferenceChange::Theme(_)))
    ));
}

#[test]
fn the_doctor_checks_again_when_asked() {
    let mut interface = on(Screen::Doctor);

    assert_eq!(
        World::new().press(&mut interface, KeyCode::Char('r')),
        Step::Manage(Manage::Check)
    );
    assert_eq!(interface.screen, Screen::Doctor);
}

#[test]
fn settings_updates_tab_checks_release_and_launches_update() {
    let world = World::new();
    let mut interface = on(Screen::Settings);
    interface
        .settings
        .open_tab(crate::tui::settings::Tab::Updates);
    interface
        .settings
        .show(Preferences::of(&AppConfig::default()));

    // Enter items pane -> first row is UpdatesActionsRow ([ Check now ]).
    assert_eq!(world.press(&mut interface, KeyCode::Right), Step::Stay);
    assert_eq!(
        world.press(&mut interface, KeyCode::Enter),
        Step::Manage(Manage::SearchRelease)
    );

    interface.settings.set_release_result(Ok(ReleaseCheck {
        latest: "v9.0.0".to_owned(),
        is_newer: true,
    }));
    // Enter opens inline confirmation starting on Cancel; Down selects Install v9.0.0.
    assert_eq!(world.press(&mut interface, KeyCode::Enter), Step::Stay);
    assert_eq!(world.press(&mut interface, KeyCode::Down), Step::Stay);
    assert_eq!(
        world.press(&mut interface, KeyCode::Enter),
        Step::Update("v9.0.0".to_owned())
    );
}

#[test]
fn the_setup_hands_its_answers_to_the_loop() {
    let world = World::new();
    let mut interface = on(Screen::Welcome);
    interface.welcome = WelcomeState::start();
    interface.welcome.found(Vec::new());

    // Empty discovery offers the manual Add action first.
    assert_eq!(
        world.press(&mut interface, KeyCode::Enter),
        Step::Manage(Manage::Welcome(WelcomeEffect::Add))
    );
    assert_eq!(
        world.press(&mut interface, KeyCode::Esc),
        Step::Manage(Manage::Welcome(WelcomeEffect::Finish))
    );
}

#[test]
fn escape_leaves_options_for_home() {
    let world = World::new();
    let mut interface = on(Screen::Home);
    world.open_options(&mut interface);
    assert_eq!(interface.screen, Screen::Options);

    assert_eq!(world.press(&mut interface, KeyCode::Esc), Step::Stay);
    assert_eq!(interface.screen, Screen::Home);
}

#[test]
fn the_summary_runs_again_or_goes_home() {
    let world = World::new();
    let request = RunRequest::on_account("work".parse().expect("id"));
    let mut interface = on(Screen::Summary);
    interface.ended = Some(Ended {
        end: SessionEnd {
            asked: "codex".to_owned(),
            record: SessionRecord::default(),
            result: Ok(AgentExit::SUCCESS),
            took: Duration::ZERO,
        },
        request: request.clone(),
        choice: SummaryState::default(),
    });

    assert_eq!(world.press(&mut interface, KeyCode::Down), Step::Stay);
    assert_eq!(
        world.press(&mut interface, KeyCode::Enter),
        Step::Launch(Box::new(("codex".to_owned(), request)))
    );
    assert_eq!(world.press(&mut interface, KeyCode::Esc), Step::Stay);
    assert_eq!(interface.screen, Screen::Home);
    assert_eq!(world.press(&mut interface, KeyCode::Char('q')), Step::Quit);
}

#[test]
fn home_shortcuts_open_add_import_and_probe_directly() {
    let world = World::new();

    let mut add_iface = on(Screen::Home);
    assert_eq!(
        world.press(&mut add_iface, KeyCode::Char('a')),
        Step::Manage(Manage::PreviewAdd(ProviderKind::Claude, None))
    );
    assert_eq!(add_iface.screen, Screen::Accounts);

    let mut import_iface = on(Screen::Home);
    assert_eq!(
        world.press(&mut import_iface, KeyCode::Char('i')),
        Step::Manage(Manage::ReadImport)
    );
    assert_eq!(import_iface.screen, Screen::Accounts);

    let mut probe_iface = on(Screen::Home);
    assert_eq!(
        world.press(&mut probe_iface, KeyCode::Char('r')),
        Step::Probe
    );
}

#[test]
fn digits_switch_top_level_tabs_except_while_typing_in_text_fields() {
    let world = World::new();
    let mut iface = on(Screen::Home);

    assert_eq!(world.press(&mut iface, KeyCode::Char('2')), Step::Stay);
    assert_eq!(iface.screen, Screen::Accounts);
    assert_eq!(
        world.press(&mut iface, KeyCode::Char('3')),
        Step::LoadSessions
    );
    assert_eq!(iface.screen, Screen::Sessions);
    assert_eq!(
        world.press(&mut iface, KeyCode::Char('4')),
        Step::LoadTelemetry(None)
    );
    assert_eq!(iface.screen, Screen::Telemetry);
    assert_eq!(
        world.press(&mut iface, KeyCode::Char('5')),
        Step::Manage(Manage::ReadPreferences)
    );
    assert_eq!(iface.screen, Screen::Settings);
    assert_eq!(
        world.press(&mut iface, KeyCode::Char('6')),
        Step::Manage(Manage::Check)
    );
    assert_eq!(iface.screen, Screen::Doctor);
    assert_eq!(world.press(&mut iface, KeyCode::Char('1')), Step::Stay);
    assert_eq!(iface.screen, Screen::Home);

    // Command palette on Home owns digits while typing.
    world.press(&mut iface, KeyCode::Char('/'));
    assert_eq!(world.press(&mut iface, KeyCode::Char('2')), Step::Stay);
    assert_eq!(iface.screen, Screen::Home);
    world.press(&mut iface, KeyCode::Esc);

    // Add-account form owns digits while open.
    world.press(&mut iface, KeyCode::Char('a'));
    assert_eq!(iface.screen, Screen::Accounts);
    assert_eq!(world.press(&mut iface, KeyCode::Char('1')), Step::Stay);
    assert_eq!(iface.screen, Screen::Accounts);
}

#[test]
fn small_terminal_escape_does_not_quit_while_q_and_ctrl_c_do() {
    use crate::tui::run::screen::is_quit;

    assert!(!is_quit(KeyCode::Esc, KeyModifiers::NONE));
    assert!(!is_quit(KeyCode::Esc, KeyModifiers::CONTROL));
    assert!(is_quit(KeyCode::Char('q'), KeyModifiers::NONE));
    assert!(is_quit(KeyCode::Char('c'), KeyModifiers::CONTROL));
    assert!(!is_quit(KeyCode::Char('c'), KeyModifiers::NONE));
}

proptest::proptest! {
    #![proptest_config(proptest::test_runner::Config::with_cases(32))]

    #[test]
    fn small_terminal_is_quit_never_triggers_on_escape_or_random_letters(
        ch in proptest::char::range('a', 'z'),
        ctrl in proptest::bool::ANY,
    ) {
        use crate::tui::run::screen::is_quit;

        let mods = if ctrl {
            KeyModifiers::CONTROL
        } else {
            KeyModifiers::NONE
        };
        proptest::prop_assert!(!is_quit(KeyCode::Esc, mods));
        let expected = (ch == 'q' && !ctrl) || (ch == 'c' && ctrl);
        proptest::prop_assert_eq!(is_quit(KeyCode::Char(ch), mods), expected);
    }
}

#[test]
fn one_enter_emits_launch_on_startup() {
    let world = World::runnable();
    let mut options = UiOptions::resolve(&AppConfig::default(), |_| None);
    options.first_run = false;
    let mut interface = Interface::new(options, std::path::PathBuf::from("."));

    assert_eq!(interface.screen, Screen::Home);
    let step = world.press(&mut interface, KeyCode::Enter);
    assert!(
        matches!(
            step,
            Step::Launch(ref launch) if launch.1.provider == Some(ProviderKind::Claude)
        ),
        "first Enter on runnable startup screen must emit Launch, got {step:?}"
    );
}

#[test]
fn back_returns_to_invoking_row() {
    let world = World::runnable();

    // 1. Settings -> Routing -> Esc returns to Settings (not Home).
    let mut interface = on(Screen::Settings);
    interface.settings.open();
    interface
        .settings
        .show(Preferences::of(&AppConfig::default()));
    // Open Routing via Home/Settings effect or navigate into Routing from Settings.
    let step = interface.on_settings_effect(SettingsEffect::OpenRouting);
    assert_eq!(step, Step::Manage(Manage::ReadRouting));
    assert_eq!(interface.screen, Screen::Routing);
    assert_eq!(world.press(&mut interface, KeyCode::Esc), Step::Stay);
    assert_eq!(interface.screen, Screen::Settings);

    // 2. Accounts (2nd row selected) -> '/' Menu -> Esc cancels back to Accounts with same row.
    let mut interface = on(Screen::Accounts);
    assert_eq!(world.press(&mut interface, KeyCode::Down), Step::Stay);
    assert_eq!(world.press(&mut interface, KeyCode::Char('/')), Step::Stay);
    assert_eq!(world.press(&mut interface, KeyCode::Esc), Step::Stay);
    assert_eq!(interface.screen, Screen::Accounts);
    assert_eq!(
        world.press(&mut interface, KeyCode::Char('l')),
        Step::Login("codex-home".parse().expect("id"))
    );

    // 3. Accounts (2nd row) -> '/' Menu -> '/doctor' -> Esc returns to Accounts (2nd row).
    assert_eq!(world.press(&mut interface, KeyCode::Char('/')), Step::Stay);
    for ch in "doctor".chars() {
        assert_eq!(world.press(&mut interface, KeyCode::Char(ch)), Step::Stay);
    }
    assert_eq!(
        world.press(&mut interface, KeyCode::Enter),
        Step::Manage(Manage::Check)
    );
    assert_eq!(interface.screen, Screen::Doctor);
    assert_eq!(world.press(&mut interface, KeyCode::Esc), Step::Stay);
    assert_eq!(interface.screen, Screen::Accounts);
    assert_eq!(
        world.press(&mut interface, KeyCode::Char('l')),
        Step::Login("codex-home".parse().expect("id"))
    );

    // 4. Home row 2 ("Run with options...") -> Enter -> Options -> Esc returns to Home row 2.
    let mut home_iface = on(Screen::Home);
    assert_eq!(world.press(&mut home_iface, KeyCode::Down), Step::Stay);
    assert_eq!(world.press(&mut home_iface, KeyCode::Down), Step::Stay);
    assert_eq!(world.press(&mut home_iface, KeyCode::Enter), Step::Stay);
    assert_eq!(home_iface.screen, Screen::Options);
    assert_eq!(world.press(&mut home_iface, KeyCode::Esc), Step::Stay);
    assert_eq!(home_iface.screen, Screen::Home);
    // Pressing Enter again must still invoke Options (row 2), not Launch (row 0).
    assert_eq!(world.press(&mut home_iface, KeyCode::Enter), Step::Stay);
    assert_eq!(home_iface.screen, Screen::Options);
}

#[test]
fn terminal_owner_child_blocks_all_dashboard_keys() {
    use crate::tui::run::screen::InputOwner;

    let world = World::runnable();
    let mut interface = on(Screen::Home);
    interface.input_owner = InputOwner::Child;

    for (code, mods) in [
        (KeyCode::Char('c'), KeyModifiers::CONTROL),
        (KeyCode::Char('q'), KeyModifiers::NONE),
        (KeyCode::Char('2'), KeyModifiers::NONE),
        (KeyCode::Char('/'), KeyModifiers::NONE),
        (KeyCode::Enter, KeyModifiers::NONE),
        (KeyCode::Esc, KeyModifiers::NONE),
    ] {
        assert_eq!(
            world.send(&mut interface, code, mods),
            Step::Stay,
            "child terminal owner must keep {code:?}"
        );
        assert_eq!(interface.screen, Screen::Home);
    }
}

#[test]
fn global_keys_never_escape_an_editor() {
    let world = World::runnable();

    // Home Menu search (opened with /) treats q, 1-6, /, ? literally.
    let mut home_iface = on(Screen::Home);
    world.press(&mut home_iface, KeyCode::Char('/'));
    for ch in ['q', '1', '2', '6', '/', '?'] {
        assert_eq!(
            world.press(&mut home_iface, KeyCode::Char(ch)),
            Step::Stay,
            "home typing key {ch}"
        );
        assert_eq!(home_iface.screen, Screen::Home);
    }

    // Accounts Add form treats q, 1-6, /, ? literally.
    let mut accounts_iface = on(Screen::Accounts);
    world.press(&mut accounts_iface, KeyCode::Char('a'));
    for ch in ['q', '1', '2', '6', '/', '?'] {
        assert_eq!(
            world.press(&mut accounts_iface, KeyCode::Char(ch)),
            Step::Stay,
            "accounts add key {ch}"
        );
        assert_eq!(accounts_iface.screen, Screen::Accounts);
    }

    // Options dirty draft (typed arguments then moved to Launch) blocks 1-6 jumps and /.
    let mut options_iface = on(Screen::Home);
    world.press(&mut options_iface, KeyCode::Char('o'));
    assert_eq!(options_iface.screen, Screen::Options);
    // Move to Arguments (Agent -> Target -> Model -> Policy -> Arguments), type, then move to Launch.
    for _ in 0..4 {
        assert_eq!(world.press(&mut options_iface, KeyCode::Down), Step::Stay);
    }
    for ch in ['q', '2', '/', '?'] {
        assert_eq!(
            world.press(&mut options_iface, KeyCode::Char(ch)),
            Step::Stay,
            "options arguments key {ch}"
        );
        assert_eq!(options_iface.screen, Screen::Options);
    }
    // Move off Arguments onto RequireQuota / Launch with dirty draft still present.
    assert_eq!(world.press(&mut options_iface, KeyCode::Down), Step::Stay);
    assert_eq!(world.press(&mut options_iface, KeyCode::Down), Step::Stay);
    for ch in ['1', '2', '6', '/', 'q'] {
        assert_eq!(
            world.press(&mut options_iface, KeyCode::Char(ch)),
            Step::Stay,
            "options dirty draft key {ch}"
        );
        assert_eq!(options_iface.screen, Screen::Options);
    }
}

#[test]
fn digit_jump_enters_destination() {
    let world = World::runnable();
    let mut options = UiOptions::resolve(&AppConfig::default(), |_| None);
    options.first_run = false;
    let mut interface = Interface::new(options, std::path::PathBuf::from("."));

    // Press '2' to jump directly into Accounts (no second focus on tab bar).
    assert_eq!(world.press(&mut interface, KeyCode::Char('2')), Step::Stay);
    assert_eq!(interface.screen, Screen::Accounts);
    // The very next Enter opens the first account's detail, proving the screen
    // itself had focus immediately after the digit jump.
    assert_eq!(world.press(&mut interface, KeyCode::Enter), Step::Stay);
    assert_eq!(interface.screen, Screen::Accounts);

    // Repeated digit jump replaces previous jump with Launch (Home) as parent.
    assert_eq!(
        world.press(&mut interface, KeyCode::Char('6')),
        Step::Manage(Manage::Check)
    );
    assert_eq!(interface.screen, Screen::Doctor);
    assert_eq!(world.press(&mut interface, KeyCode::Esc), Step::Stay);
    assert_eq!(interface.screen, Screen::Home);
}

#[test]
fn escape_at_root_stays() {
    let world = World::runnable();
    let mut options = UiOptions::resolve(&AppConfig::default(), |_| None);
    options.first_run = false;
    let mut interface = Interface::new(options, std::path::PathBuf::from("."));

    assert_eq!(world.press(&mut interface, KeyCode::Esc), Step::Stay);
    assert_eq!(interface.screen, Screen::Home);
    assert!(
        matches!(world.press(&mut interface, KeyCode::Enter), Step::Launch(_)),
        "Esc at root must not enter a tab bar focus mode"
    );
}

#[test]
fn one_key_has_one_effect() {
    let world = World::runnable();
    let mut options = UiOptions::resolve(&AppConfig::default(), |_| None);
    options.first_run = false;
    let mut interface = Interface::new(options, std::path::PathBuf::from("."));

    // Moving selection never auto-activates a newly selected row.
    assert_eq!(world.press(&mut interface, KeyCode::Down), Step::Stay);
    assert_eq!(interface.screen, Screen::Home);

    // Jumping to Accounts enters Accounts once without activating a row.
    assert_eq!(world.press(&mut interface, KeyCode::Char('2')), Step::Stay);
    assert_eq!(interface.screen, Screen::Accounts);

    // Opening Help and pressing Esc closes only Help (one effect), staying on Accounts;
    // a second Esc pops Accounts back to Home.
    assert_eq!(world.press(&mut interface, KeyCode::Char('?')), Step::Stay);
    assert_eq!(world.press(&mut interface, KeyCode::Esc), Step::Stay);
    assert_eq!(interface.screen, Screen::Accounts);
    assert_eq!(world.press(&mut interface, KeyCode::Esc), Step::Stay);
    assert_eq!(interface.screen, Screen::Home);
}

#[test]
fn menu_cancel_restores_original_account() {
    let world = World::runnable();
    let mut interface = on(Screen::Accounts);
    interface
        .accounts
        .open(Some("codex-home".parse().expect("id")));
    world.press(&mut interface, KeyCode::Char('/'));
    assert_eq!(
        interface.screen,
        Screen::Accounts,
        "Menu must be a layer over Accounts"
    );
    world.press(&mut interface, KeyCode::Esc);
    assert_eq!(interface.screen, Screen::Accounts);
    let data = AccountsData {
        accounts: &world.accounts,
        statuses: &world.state.statuses,
        now: Utc::now(),
    };
    assert_eq!(
        accounts::selected_subject(&interface, data),
        Some(SubjectId::Account("codex-home".parse().expect("id")))
    );
}

#[test]
fn slash_in_text_and_session_filter_is_literal() {
    let world = World::new();
    let mut interface = on(Screen::Sessions);
    world.press(&mut interface, KeyCode::Char('f'));
    assert!(interface.sessions.is_searching());
    world.press(&mut interface, KeyCode::Char('/'));
    assert!(interface.sessions.is_searching());
    assert!(interface.menu_origin.is_none());
    world.press(&mut interface, KeyCode::Esc);
    world.press(&mut interface, KeyCode::Char('/'));
    assert_eq!(
        interface.screen,
        Screen::Sessions,
        "Menu must preserve the active screen"
    );
}

#[test]
fn help_and_footer_only_advertise_active_keys() {
    let world = World::runnable();
    for (digit, screen, local) in [
        ('1', Screen::Home, "Run"),
        ('2', Screen::Accounts, "Filters"),
        ('3', Screen::Sessions, "All folders"),
        ('4', Screen::Telemetry, "Period/group"),
        ('5', Screen::Settings, "Menu"),
        ('6', Screen::Doctor, "Recheck"),
    ] {
        let mut interface = on(Screen::Home);
        world.press(&mut interface, KeyCode::Char(digit));
        assert_eq!(interface.screen, screen);
        let browse = world.render(&interface, 120, 40);
        let footer = browse.lines().last().expect("footer");
        assert!(
            footer.to_ascii_lowercase().contains("help"),
            "{screen:?}: {footer}"
        );
        world.press(&mut interface, KeyCode::Char('?'));
        assert_eq!(interface.screen, screen);
        assert_eq!(interface.capture_mode(), CaptureMode::Modal);
        let help = world.render(&interface, 120, 40);
        assert!(help.contains(local), "{screen:?}: {help}");
        assert!(help.contains("Ctrl-C"), "{screen:?}: {help}");
        if screen == Screen::Home {
            assert!(help.contains("Import"), "{help}");
            assert!(help.contains("Continue"), "{help}");
        }
        world.press(&mut interface, KeyCode::Esc);
        assert_eq!(interface.screen, screen);
        assert!(interface.menu_origin.is_none());
    }
}

#[test]
fn menu_origin_and_help_snapshots() {
    let world = World::runnable();
    let mut interface = on(Screen::Accounts);
    world.press(&mut interface, KeyCode::Char('/'));
    for (width, height) in [
        (80, 24),
        (100, 30),
        (120, 40),
        (140, 45),
        (200, 55),
        (235, 55),
        (300, 60),
    ] {
        let rendered = world.render(&interface, width, height);
        assert!(rendered.contains("Find"));
        assert!(rendered.lines().last().expect("footer").contains("Esc"));
    }
    crate::tui::snapshots::assert_snapshot("menu-origin", &world.render(&interface, 120, 40));
    world.press(&mut interface, KeyCode::Esc);
    world.press(&mut interface, KeyCode::Char('?'));
    assert!(world.render(&interface, 80, 24).contains("Details"));
    crate::tui::snapshots::assert_snapshot("help-keys", &world.render(&interface, 120, 40));
}

#[test]
fn cold_launch_journey_uses_one_enter() {
    let world = World::runnable();
    let mut options = UiOptions::resolve(&AppConfig::default(), |_| None);
    options.first_run = false;
    let mut interface = Interface::new(options, std::path::PathBuf::from("."));
    crate::tui::snapshots::assert_snapshot("journey-launch", &world.render(&interface, 120, 40));
    assert!(matches!(
        world.press(&mut interface, KeyCode::Enter),
        Step::Launch(_)
    ));
}

#[test]
fn tiny_resize_restores_focus() {
    let world = World::runnable();
    let mut interface = on(Screen::Accounts);
    assert_eq!(world.press(&mut interface, KeyCode::Down), Step::Stay);
    assert!(world.render(&interface, 79, 23).contains("80"));
    let restored = world.render(&interface, 300, 60);
    assert!(restored.contains("codex-home"));
    assert_eq!(
        world.press(&mut interface, KeyCode::Char('l')),
        Step::Login("codex-home".parse().expect("id"))
    );
}

#[test]
fn options_and_resume_owner_round_trip() {
    let world = World::runnable();
    let mut interface = on(Screen::Home);
    assert_eq!(world.press(&mut interface, KeyCode::Right), Step::Stay);
    assert_eq!(world.press(&mut interface, KeyCode::Char('o')), Step::Stay);
    assert_eq!(interface.screen, Screen::Options);
    assert_eq!(world.press(&mut interface, KeyCode::Esc), Step::Stay);
    assert_eq!(interface.screen, Screen::Home);
    assert!(
        matches!(world.press(&mut interface, KeyCode::Enter), Step::Launch(request) if request.1.account.as_ref().is_some_and(|id| id.as_str() == "claude-work"))
    );

    let folder = std::path::PathBuf::from("/repo/example");
    interface.screen = Screen::Sessions;
    interface.visits.sync_screen(Screen::Sessions);
    interface.sessions.open_with(
        folder.clone(),
        crate::ops::sessions::SessionFilter::for_directory(Some(folder.clone())),
        vec![],
    );
    interface
        .sessions
        .set_report(crate::ops::sessions::SessionScanReport {
            sessions: vec![crate::ops::sessions::ListedSession {
                account_id: "codex-home".parse().expect("owner"),
                provider: ProviderKind::Codex,
                session: toly_providers::ProviderSession {
                    id: "01a2343b-7a3b-7bf0-a1cc-4d02cf6075e5"
                        .parse()
                        .expect("session id"),
                    title: Some("Resume fixture".to_owned()),
                    directory: Some(folder),
                    updated_at: Utc::now(),
                    state: toly_providers::SessionState::Saved,
                },
                account_active_pids: 0,
            }],
            warnings: vec![],
        });
    let rendered = world.render(&interface, 120, 40);
    assert!(rendered.contains("example") && rendered.contains("codex-home"));
    assert!(
        matches!(world.press(&mut interface, KeyCode::Enter), Step::Launch(request)
        if request.1.account.as_ref().is_some_and(|id| id.as_str() == "codex-home")
        && matches!(request.1.resume, Some(toly_core::ResumeMode::Id(_))))
    );
}

#[test]
fn journey_return_snapshot() {
    let world = World::new();
    let mut interface = on(Screen::Summary);
    interface.ended = Some(Ended {
        end: SessionEnd {
            asked: "codex".to_owned(),
            record: SessionRecord::default(),
            result: Ok(AgentExit::SUCCESS),
            took: Duration::ZERO,
        },
        request: RunRequest::on_account("work".parse().expect("id")),
        choice: SummaryState::default(),
    });
    crate::tui::snapshots::assert_snapshot("journey-return", &world.render(&interface, 120, 40));
    assert_eq!(world.press(&mut interface, KeyCode::Esc), Step::Stay);
    assert_eq!(interface.screen, Screen::Home);
}

#[test]
fn limit_return_keeps_cooldown() {
    let mut world = World::new();
    let account = "work".parse().expect("id");
    let reset = Utc::now() + chrono::TimeDelta::hours(1);
    world
        .state
        .status_for_mut(&account)
        .set_cooldown(toly_core::CooldownEntry {
            bucket: ModelBucket::default_bucket(),
            resets_at: reset,
            reason: "limit".to_owned(),
            ran_model: None,
        });
    let mut interface = on(Screen::Summary);
    interface.ended = Some(Ended {
        end: SessionEnd {
            asked: "codex".to_owned(),
            record: SessionRecord {
                launch: Some((account.clone(), ProviderKind::Codex)),
                limit: Some(crate::tui::launch::Limit {
                    account: account.clone(),
                    resets_at: reset,
                }),
            },
            result: Ok(AgentExit::from_code(1)),
            took: Duration::ZERO,
        },
        request: RunRequest::on_account(account.clone()),
        choice: SummaryState::default(),
    });
    assert!(world.render(&interface, 120, 40).contains("cooldown"));
    assert_eq!(world.press(&mut interface, KeyCode::Esc), Step::Stay);
    assert_eq!(interface.screen, Screen::Home);
    assert_eq!(
        world
            .state
            .status_for(&account)
            .expect("status")
            .cooldowns
            .len(),
        1
    );
}
