use super::*;
use crate::ops::release::ReleaseCheck;
use crate::run::routing::RunRequest;
use crate::run::spawn::AgentExit;
use crate::tui::accounts::AccountsData;
use crate::tui::home::{HomeData, HomeModel};
use crate::tui::launch::{SessionEnd, SessionRecord, SummaryState};
use crate::tui::routing::{ChainSummary, RoutingChange, RoutingView};
use crate::tui::run::screen::Preview;
use crate::tui::run::{Surroundings, UiOptions};
use crate::tui::settings::{PreferenceChange, Preferences};
use crate::tui::welcome::WelcomeState;
use chrono::Utc;
use std::path::Path;
use toly_core::{AccountConfig, ProviderKind, SelectionPolicy};
use toly_store::{AppConfig, RuntimeState};

/// What the keys act on, with one account and no recommended agent.
struct World {
    accounts: Vec<AccountConfig>,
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

    fn send(&self, interface: &mut Interface, code: KeyCode, modifiers: KeyModifiers) -> Step {
        let data = AccountsData {
            accounts: &self.accounts,
            statuses: &self.state.statuses,
            now: Utc::now(),
        };
        let model = HomeModel::new(HomeData {
            accounts: data.accounts,
            statuses: data.statuses,
            routes: &[],
            probed: None,
            update: None,
            now: data.now,
        });
        let profile = |_: &AccountConfig| String::new();
        let shown = Shown {
            surroundings: &self.surroundings,
            routes: &[],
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
}

fn on(screen: Screen) -> Interface {
    let mut interface = Interface::new(
        UiOptions::resolve(&AppConfig::default(), |_| None),
        std::path::PathBuf::from("."),
    );
    interface.screen = screen;
    interface.tab_focus = false;
    interface
}

#[test]
fn launch_and_digit_jumps_land_on_the_tab_bar_and_letters_reach_the_screen() {
    let world = World::new();
    let mut options = UiOptions::resolve(&AppConfig::default(), |_| None);
    let first_run = Interface::new(options, std::path::PathBuf::from("."));
    assert_eq!(first_run.screen, Screen::Welcome);
    assert!(!first_run.tab_focus, "the welcome flow owns the keys");
    options.first_run = false;
    let mut interface = Interface::new(options, std::path::PathBuf::from("."));
    assert_eq!(interface.screen, Screen::Home);
    assert!(interface.tab_focus, "launch starts on the tab bar");
    assert_eq!(world.press(&mut interface, KeyCode::Right), Step::Stay);
    assert_eq!(interface.screen, Screen::Accounts);

    let mut interface = on(Screen::Home);
    world.press(&mut interface, KeyCode::Char('5'));
    assert_eq!(interface.screen, Screen::Settings);
    assert!(interface.tab_focus, "a digit keeps focus on the tab bar");
    assert_eq!(world.press(&mut interface, KeyCode::Char('k')), Step::Stay);
    assert!(interface.tab_focus, "up stays on the tab bar");

    world.press(&mut interface, KeyCode::Char('2'));
    assert_eq!(world.press(&mut interface, KeyCode::Char(' ')), Step::Stay);
    assert_eq!(interface.screen, Screen::Accounts);
    assert!(!interface.tab_focus, "space enters the screen like Enter");

    world.press(&mut interface, KeyCode::Char('1'));
    world.press(&mut interface, KeyCode::Char('o'));
    assert!(!interface.tab_focus, "a screen shortcut leaves the tab bar");
    assert_eq!(interface.screen, Screen::Options);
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
fn escape_from_first_pane_focuses_top_tabs_and_arrows_switch_tabs() {
    let world = World::new();
    for screen in [
        Screen::Accounts,
        Screen::Settings,
        Screen::Doctor,
        Screen::Sessions,
        Screen::Telemetry,
    ] {
        let mut interface = on(screen);
        assert_eq!(world.press(&mut interface, KeyCode::Esc), Step::Stay);
        assert!(interface.tab_focus, "esc focuses top tabs from {screen:?}");
        assert_eq!(interface.screen, screen, "{screen:?}");
    }
    let mut routing_interface = on(Screen::Routing);
    assert_eq!(
        world.press(&mut routing_interface, KeyCode::Esc),
        Step::Stay
    );
    assert_eq!(routing_interface.screen, Screen::Home);

    // Level 1 (top tab bar): ←→ / h l switch tabs, ↓ / enter enters the screen.
    let mut interface = on(Screen::Home);
    assert_eq!(world.press(&mut interface, KeyCode::Esc), Step::Stay);
    assert!(interface.tab_focus);
    assert_eq!(world.press(&mut interface, KeyCode::Right), Step::Stay);
    assert_eq!(interface.screen, Screen::Accounts);
    assert!(interface.tab_focus);
    assert_eq!(
        world.press(&mut interface, KeyCode::Char('l')),
        Step::LoadSessions
    );
    assert_eq!(interface.screen, Screen::Sessions);
    assert!(interface.tab_focus);
    assert_eq!(world.press(&mut interface, KeyCode::Left), Step::Stay);
    assert_eq!(interface.screen, Screen::Accounts);
    assert!(interface.tab_focus);
    assert_eq!(world.press(&mut interface, KeyCode::Down), Step::Stay);
    assert!(!interface.tab_focus);
    assert_eq!(interface.screen, Screen::Accounts);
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

    // Enter items pane, lock Theme selector, cycle right, and save with Enter.
    assert_eq!(world.press(&mut interface, KeyCode::Right), Step::Stay);
    assert_eq!(world.press(&mut interface, KeyCode::Enter), Step::Stay);
    assert_eq!(world.press(&mut interface, KeyCode::Right), Step::Stay);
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
    // Enter opens inline confirmation starting on Cancel; Right moves to Install v9.0.0.
    assert_eq!(world.press(&mut interface, KeyCode::Enter), Step::Stay);
    assert_eq!(world.press(&mut interface, KeyCode::Right), Step::Stay);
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

    // Nothing to import: enter moves on to the sharing question.
    assert_eq!(world.press(&mut interface, KeyCode::Enter), Step::Stay);
    assert_eq!(world.press(&mut interface, KeyCode::Down), Step::Stay);
    assert_eq!(
        world.press(&mut interface, KeyCode::Enter),
        Step::Manage(Manage::Welcome(WelcomeEffect::Share { share: false }))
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
    assert_eq!(world.press(&mut interface, KeyCode::Char('q')), Step::Stay);
    assert_eq!(interface.screen, Screen::Home);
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
fn opening_usage_from_home_or_accounts_clears_tab_focus() {
    let world = World::new();
    let mut iface = on(Screen::Home);
    iface.tab_focus = true;

    let data = AccountsData {
        accounts: &world.accounts,
        statuses: &world.state.statuses,
        now: Utc::now(),
    };
    let model = HomeModel::new(HomeData {
        accounts: data.accounts,
        statuses: data.statuses,
        routes: &[],
        probed: None,
        update: None,
        now: data.now,
    });
    let profile = |_: &AccountConfig| String::new();
    let shown = Shown {
        surroundings: &world.surroundings,
        routes: &[],
        preview: Some(&world.preview),
        model: &model,
        data,
        probed: None,
        profile: &profile,
    };

    let step = iface.on_home_effect(HomeEffect::Telemetry(None), shown);
    assert_eq!(step, Step::LoadTelemetry(None));
    assert_eq!(iface.screen, Screen::Telemetry);
    assert!(!iface.tab_focus);

    let account = world.accounts[0].id.clone();
    iface.screen = Screen::Accounts;
    iface.tab_focus = true;

    let step = iface.on_accounts_effect(
        AccountsEffect::OpenTelemetry(account.clone()),
        &world.accounts,
    );
    assert_eq!(step, Step::LoadTelemetry(Some(account)));
    assert_eq!(iface.screen, Screen::Telemetry);
    assert!(!iface.tab_focus);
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
