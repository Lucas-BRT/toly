//! Input routing and legacy effect adapter for the Launch (`Home`) screen and `/` Menu.

use crate::ops::sessions::{
    DEFAULT_SESSION_LIMIT, ListedSession, SessionFilter, resume_request_for,
};
use crate::run::agents::AgentTarget;
use crate::run::routing::RunRequest;
use crate::tui::home::{HomeEffect, LaunchFocus};
use crate::tui::run::screen::{
    ActionHint, CaptureMode, Manage, MenuOrigin, Screen, Shown, Step, SubjectId, Visit, launch_of,
    ordered_browse_hints, run_on,
};
use crate::tui::run::{Interface, sessions_cache_key};
use crossterm::event::{KeyCode, KeyModifiers};
use std::time::Duration;
use toly_core::ResumeMode;

/// Local key binding descriptions owned by the Launch screen.
const BINDINGS: &[ActionHint] = &[
    ActionHint::new("Enter", "Run"),
    ActionHint::new("Tab", "Accounts"),
    ActionHint::new("o", "Options"),
    ActionHint::new("c", "Continue"),
    ActionHint::new("l", "Log in"),
    ActionHint::new("a", "Add account"),
    ActionHint::new("i", "Import"),
    ActionHint::new("r", "Probe"),
    ActionHint::new("/", "Menu"),
    ActionHint::new("?", "Help"),
    ActionHint::new("q", "Quit"),
];

/// Returns local binding descriptions for Launch.
pub(super) const fn bindings() -> &'static [ActionHint] {
    BINDINGS
}

/// Classifies input ownership for Launch (Menu text input, Help modal, or Browse).
pub(super) const fn capture_mode(interface: &Interface) -> CaptureMode {
    if interface.home.is_help() {
        CaptureMode::Modal
    } else if interface.home.is_typing() {
        CaptureMode::TextEdit
    } else {
        CaptureMode::Browse
    }
}

/// Returns ordered contextual action hints for Launch, Menu, or Help.
pub(super) fn hints(interface: &Interface, shown: Shown<'_>) -> Vec<ActionHint> {
    if interface.home.is_help() {
        return vec![
            ActionHint::new("Up/Down", "Scroll"),
            ActionHint::new("Esc", "Close"),
        ];
    }
    if interface.home.is_typing() {
        return match interface.home.selected_verb(shown.model) {
            Some(verb) => vec![
                ActionHint::new("Up/Down", "Choose"),
                ActionHint::new("Enter", verb),
                ActionHint::new("Esc", "Back"),
            ],
            None => vec![
                ActionHint::new("Type", "Find"),
                ActionHint::new("Esc", "Back"),
            ],
        };
    }
    match interface.home.launch_focus() {
        LaunchFocus::Accounts => {
            return vec![
                ActionHint::new(
                    "Enter",
                    interface
                        .home
                        .selected_verb(shown.model)
                        .unwrap_or("Open account"),
                ),
                ActionHint::new("Up/Down", "Choose account"),
                ActionHint::new("Tab/Esc", "Decision"),
                ActionHint::new("/", "Menu"),
                ActionHint::new("?", "Help"),
            ];
        }
        LaunchFocus::RecentAll | LaunchFocus::RecentSession => {
            return vec![
                ActionHint::new(
                    "Enter",
                    interface.home.selected_verb(shown.model).unwrap_or("Open"),
                ),
                ActionHint::new("←", "Accounts"),
                ActionHint::new("Esc", "Decision"),
                ActionHint::new("/", "Menu"),
                ActionHint::new("?", "Help"),
            ];
        }
        LaunchFocus::Decision => {}
    }
    let primary = ActionHint::new(
        "Enter",
        interface.home.selected_verb(shown.model).unwrap_or("Open"),
    );
    let contextual = if shown.data.accounts.is_empty() {
        [ActionHint::new("a", "Add"), ActionHint::new("i", "Import")]
    } else if shown.model.displayed_account().is_some() {
        [
            ActionHint::new("o", "Options"),
            ActionHint::new("c", "Continue"),
        ]
    } else if shown.model.login_problem_account().is_some() {
        [
            ActionHint::new("l", "Log in"),
            ActionHint::new("o", "Options"),
        ]
    } else {
        [
            ActionHint::new("o", "Options"),
            ActionHint::new("r", "Probe"),
        ]
    };
    ordered_browse_hints(primary, &contextual, false, true)
}

/// Stable subject identity for the current Launch screen state, surfaced to the router (`Q`).
pub(super) fn subject(shown: Shown<'_>) -> Option<SubjectId> {
    shown
        .model
        .displayed_account()
        .cloned()
        .map(SubjectId::Account)
        .or_else(|| {
            shown.model.displayed_target().map(|target| match target {
                AgentTarget::Provider(provider) => SubjectId::Provider(*provider),
                AgentTarget::Chain(chain) => SubjectId::Chain(chain.clone()),
            })
        })
        .or_else(|| {
            shown
                .routes
                .iter()
                .find_map(|route| route.selection.as_ref().ok())
                .map(|sel| SubjectId::Account(sel.account.id.clone()))
        })
}

/// Opens the `/` Menu, recording its transient origin.
pub(super) fn open_menu(interface: &mut Interface, shown: Shown<'_>) {
    interface.visits.sync_screen(interface.screen);
    let origin_subject = match interface.screen {
        Screen::Accounts => super::accounts::selected_subject(interface, shown.data),
        Screen::Home => subject(shown),
        _ => interface.visits.current().subject.clone(),
    };
    let mut origin = interface.visits.current().clone();
    if let Some(subj) = origin_subject {
        origin.subject = Some(subj.clone());
        interface.visits.push(Some(subj), origin.clone());
    }
    if interface.menu_origin.is_none() {
        interface.menu_origin = Some(MenuOrigin {
            origin,
            saved_home: interface.home.clone(),
        });
    }
    interface.home.open_palette();
    interface.screen = Screen::Home;
}

/// Copies up to 4 cached sessions for `interface.cwd` into `HomeState` for Launch.
pub(in crate::tui::run) fn sync_recent_sessions(interface: &mut Interface) {
    const MAX_RECENT_CACHE: usize = 4;
    let dir_filter = SessionFilter {
        provider: None,
        account: None,
        directory: Some(interface.cwd.clone()),
        limit_per_account: DEFAULT_SESSION_LIMIT,
    };
    let dir_key = sessions_cache_key(&dir_filter);
    let recent: Vec<ListedSession> =
        if let Some((report, _)) = interface.sessions_cache.get(&dir_key) {
            report
                .sessions
                .iter()
                .take(MAX_RECENT_CACHE)
                .cloned()
                .collect()
        } else {
            let all_key = sessions_cache_key(&SessionFilter::for_directory(None));
            interface
                .sessions_cache
                .get(&all_key)
                .map_or_default(|(report, _)| {
                    report
                        .sessions
                        .iter()
                        .filter(|listed| {
                            listed.session.directory.as_deref() == Some(interface.cwd.as_path())
                        })
                        .take(MAX_RECENT_CACHE)
                        .cloned()
                        .collect()
                })
        };
    interface.home.set_recent_sessions(recent);
}

/// Handles one key on Launch or inside the transient `/` Menu.
pub(super) fn handle_key(
    interface: &mut Interface,
    code: KeyCode,
    modifiers: KeyModifiers,
    shown: Shown<'_>,
    elapsed: Duration,
) -> Step {
    sync_recent_sessions(interface);
    let animate = interface.mascot.motion.animates();
    let menu_origin = interface.menu_origin.take();
    let effect = interface
        .home
        .handle_key(code, modifiers, shown.model, elapsed, animate);

    if effect == HomeEffect::None {
        if let Some(menu) = menu_origin {
            if interface.home.captures_digits() {
                // Still typing or viewing help inside the transient Menu.
                interface.menu_origin = Some(menu);
            } else {
                // Menu closed without an action: restore Home and return to the exact origin.
                interface.home = menu.saved_home;
                interface.screen = menu.origin.screen;
            }
        }
        return Step::Stay;
    }

    if let Some(menu) = menu_origin {
        interface.home = menu.saved_home;
        if menu.origin.screen != Screen::Home
            && !matches!(
                effect,
                HomeEffect::Quit
                    | HomeEffect::Home
                    | HomeEffect::Run(_)
                    | HomeEffect::RunOn(_)
                    | HomeEffect::ResumeLast(_)
                    | HomeEffect::FocusTabs
                    | HomeEffect::None
            )
        {
            interface.screen = menu.origin.screen;
        }
    }

    on_effect(interface, effect, shown)
}

/// Translates a [`HomeEffect`] into a loop [`Step`] and visit stack transition.
pub(super) fn on_effect(interface: &mut Interface, effect: HomeEffect, shown: Shown<'_>) -> Step {
    match effect {
        HomeEffect::None => Step::Stay,
        HomeEffect::Home => enter_root(interface),
        // Esc at root Launch stays on Launch.
        HomeEffect::FocusTabs => interface.pop_visit(),
        HomeEffect::Quit => Step::Quit,
        HomeEffect::Probe => Step::Probe,
        HomeEffect::Add => {
            interface.push_visit(None, Screen::Accounts, None);
            interface.accounts_selected = None;
            interface.accounts.open(None);
            let accounts_effect = interface.accounts.start_add();
            super::accounts::on_effect(interface, accounts_effect, shown.data.accounts)
        }
        HomeEffect::Maintenance(start) => interface.open_maintenance_in_settings(start),
        HomeEffect::Doctor => {
            interface.push_visit(None, Screen::Doctor, None);
            interface.doctor.open();
            Step::Manage(Manage::Check)
        }
        HomeEffect::Settings => {
            interface.push_visit(None, Screen::Settings, None);
            interface.settings.open();
            Step::Manage(Manage::ReadPreferences)
        }
        HomeEffect::Routing => {
            interface.push_visit(None, Screen::Routing, None);
            interface.routing.open();
            Step::Manage(Manage::ReadRouting)
        }
        HomeEffect::Import => {
            interface.push_visit(None, Screen::Accounts, None);
            interface.accounts_selected = None;
            interface.accounts.open(None);
            let accounts_effect = interface.accounts.start_import();
            super::accounts::on_effect(interface, accounts_effect, shown.data.accounts)
        }
        HomeEffect::Accounts(account) => {
            let subject = account.clone().map(SubjectId::Account);
            interface.accounts_selected.clone_from(&account);
            interface.accounts.open(account.clone());
            interface.push_visit(None, Screen::Accounts, subject);
            if account.is_some() {
                Step::LoadTelemetry(account)
            } else {
                Step::Stay
            }
        }
        HomeEffect::Telemetry(account) => {
            let subject = account.clone().map(SubjectId::Account);
            interface.push_visit(None, Screen::Telemetry, subject);
            Step::LoadTelemetry(account)
        }
        HomeEffect::Run(target) => launch_of(&target),
        HomeEffect::RunOn(id) => run_on(id, shown.data.accounts),
        HomeEffect::Sessions(account) => {
            let provider = account
                .as_ref()
                .and_then(|id| shown.data.accounts.iter().find(|a| &a.id == id))
                .map(|a| a.provider);
            let subject = account.clone().map(SubjectId::Account);
            let filter = SessionFilter {
                provider,
                account,
                directory: Some(interface.cwd.clone()),
                limit_per_account: DEFAULT_SESSION_LIMIT,
            };
            let key = sessions_cache_key(&filter);
            let cached = interface.sessions_cache.get(&key).cloned();
            interface
                .sessions
                .open_cached(interface.cwd.clone(), filter, vec![], cached);
            interface.push_visit(None, Screen::Sessions, subject);
            Step::LoadSessions
        }
        HomeEffect::ResumeLast(id) => {
            let mut request = RunRequest::on_account(id.clone());
            request.resume = Some(ResumeMode::Last);
            let asked = shown
                .data
                .accounts
                .iter()
                .find(|a| a.id == id)
                .map_or_else(|| id.to_string(), |a| format!("{} ({id})", a.provider));
            Step::Launch(Box::new((asked, request)))
        }
        HomeEffect::ResumeSession(listed) => {
            let asked = listed.provider.to_string();
            let request = resume_request_for(&listed, Vec::new());
            Step::Launch(Box::new((asked, request)))
        }
        HomeEffect::Options(start) => {
            super::options::open(interface, start, shown);
            Step::Stay
        }
        HomeEffect::Login(account) => Step::Login(account),
    }
}

/// Ensures visit stack root sync when jumping directly to Home.
pub(super) fn enter_root(interface: &mut Interface) -> Step {
    sync_recent_sessions(interface);
    interface
        .visits
        .jump_from_root(Visit::new(Screen::Home, None));
    interface.screen = Screen::Home;
    Step::Stay
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::run::agents::AgentRoute;
    use crate::run::decision::{Selection, SelectionReason};
    use crate::tui::accounts::AccountsData;
    use crate::tui::home::{HomeData, HomeModel};
    use crate::tui::run::{Surroundings, UiOptions};
    use crate::tui::testing::fixtures::{FakeAccounts, IsolatedTestPaths};
    use std::path::Path;
    use toly_core::{ModelBucket, ProviderKind};
    use toly_store::AppConfig;

    #[test]
    fn home_adapter_continues_displayed_owner_logs_in_and_preserves_isolated_paths() {
        let paths = IsolatedTestPaths::new();
        let env = paths.env_map();
        let mut config = AppConfig::default();
        let fixture = FakeAccounts::standard_mix();
        config.accounts = fixture.accounts().to_vec();

        let mut options = UiOptions::resolve(&config, |name| env.get(name).cloned());
        options.first_run = false;
        let mut interface = Interface::new(options, paths.home().join("demo"));

        let claude = fixture.accounts()[0].clone();
        let routes = vec![AgentRoute {
            target: AgentTarget::Provider(ProviderKind::Claude),
            selection: Ok(Selection {
                account: claude.clone(),
                bucket: ModelBucket::default_bucket(),
                reason: SelectionReason::ProjectPreference,
            }),
        }];
        let model = HomeModel::new(HomeData {
            accounts: fixture.accounts(),
            statuses: fixture.statuses(),
            routes: &routes,
            probed: None,
            update: None,
            now: fixture.now(),
        });
        let profile = |_: &toly_core::AccountConfig| String::new();
        let surroundings = Surroundings {
            state_file: paths.xdg_config_home(),
            project: "~/demo · policy most-quota".to_owned(),
            default_policy: "most-quota".to_owned(),
            chains: Vec::new(),
            update: None,
        };
        let shown = Shown {
            model: &model,
            routes: &routes,
            data: AccountsData {
                accounts: fixture.accounts(),
                statuses: fixture.statuses(),
                now: fixture.now(),
            },
            probed: None,
            profile: &profile,
            surroundings: &surroundings,
            preview: None,
        };

        assert_eq!(subject(shown), Some(SubjectId::Account(claude.id.clone())));
        assert_eq!(capture_mode(&interface), CaptureMode::Browse);

        // `c` continues ONLY the displayed owner (`claude-work`) in `cwd`.
        let cont = interface.on_key(
            KeyCode::Char('c'),
            KeyModifiers::NONE,
            shown,
            Duration::ZERO,
        );
        match cont {
            Step::Launch(launch) => {
                assert_eq!(launch.1.account.as_ref(), Some(&claude.id));
                assert_eq!(launch.1.provider, None);
                assert_eq!(launch.1.chain, None);
                assert_eq!(launch.1.resume, Some(ResumeMode::Last));
            }
            other => panic!("expected scoped ResumeLast launch, got {other:?}"),
        }

        // `l` logs in to the named problem account (`claude-backup` from standard_mix).
        assert_eq!(
            interface.on_key(
                KeyCode::Char('l'),
                KeyModifiers::NONE,
                shown,
                Duration::ZERO,
            ),
            Step::Login("claude-backup".parse().expect("id"))
        );

        // `?` opens Help as Modal capture mode; `q` closes Help without quitting.
        assert_eq!(
            interface.on_key(
                KeyCode::Char('?'),
                KeyModifiers::NONE,
                shown,
                Duration::ZERO,
            ),
            Step::Stay
        );
        assert_eq!(capture_mode(&interface), CaptureMode::Modal);
        assert_eq!(
            interface.on_key(
                KeyCode::Char('q'),
                KeyModifiers::NONE,
                shown,
                Duration::ZERO,
            ),
            Step::Stay
        );
        assert_eq!(capture_mode(&interface), CaptureMode::Browse);

        let _ = Path::new("state.json");
    }

    fn seed_recent_session_cache(
        interface: &mut Interface,
        cwd: &std::path::Path,
        account_id: &toly_core::AccountId,
        now: chrono::DateTime<chrono::Utc>,
    ) {
        use crate::ops::sessions::{ListedSession, SessionScanReport};
        use std::time::Instant;
        use toly_providers::{ProviderSession, SessionState};

        let listed = ListedSession {
            account_id: account_id.clone(),
            provider: ProviderKind::Claude,
            session: ProviderSession {
                id: "sess-recent-1".parse().expect("session id"),
                title: Some("Review the routing queue".to_owned()),
                directory: Some(cwd.to_path_buf()),
                updated_at: now,
                state: SessionState::Saved,
            },
            account_active_pids: 0,
        };
        let key = sessions_cache_key(&SessionFilter {
            provider: None,
            account: None,
            directory: Some(cwd.to_path_buf()),
            limit_per_account: DEFAULT_SESSION_LIMIT,
        });
        interface.sessions_cache.insert(
            key,
            (
                SessionScanReport {
                    sessions: vec![listed],
                    warnings: Vec::new(),
                },
                Instant::now(),
            ),
        );
    }

    #[test]
    fn home_adapter_routes_horizontal_columns_and_recent_sessions() {
        use toly_core::ResumeMode;

        let paths = IsolatedTestPaths::new();
        let env = paths.env_map();
        let mut config = AppConfig::default();
        let fixture = FakeAccounts::standard_mix();
        config.accounts = fixture.accounts().to_vec();

        let mut options = UiOptions::resolve(&config, |name| env.get(name).cloned());
        options.first_run = false;
        let cwd = paths.home().join("demo");
        let mut interface = Interface::new(options, cwd.clone());

        let claude = fixture.accounts()[0].clone();
        seed_recent_session_cache(&mut interface, &cwd, &claude.id, fixture.now());

        let routes = vec![AgentRoute {
            target: AgentTarget::Provider(ProviderKind::Claude),
            selection: Ok(Selection {
                account: claude,
                bucket: ModelBucket::default_bucket(),
                reason: SelectionReason::Policy,
            }),
        }];
        let model = HomeModel::new(HomeData {
            accounts: fixture.accounts(),
            statuses: fixture.statuses(),
            routes: &routes,
            probed: None,
            update: None,
            now: fixture.now(),
        });
        let profile = |_: &toly_core::AccountConfig| String::new();
        let surroundings = Surroundings {
            state_file: paths.xdg_config_home(),
            project: "~/demo".to_owned(),
            default_policy: "most-quota".to_owned(),
            chains: Vec::new(),
            update: None,
        };
        let shown = Shown {
            model: &model,
            routes: &routes,
            data: AccountsData {
                accounts: fixture.accounts(),
                statuses: fixture.statuses(),
                now: fixture.now(),
            },
            probed: None,
            profile: &profile,
            surroundings: &surroundings,
            preview: None,
        };

        // Right from Decision -> Accounts; second Right -> RecentSession.
        assert_eq!(
            interface.on_key(KeyCode::Right, KeyModifiers::NONE, shown, Duration::ZERO),
            Step::Stay
        );
        assert!(interface.home.account_list_focused());
        assert_eq!(
            interface.on_key(KeyCode::Right, KeyModifiers::NONE, shown, Duration::ZERO),
            Step::Stay
        );
        assert_eq!(interface.home.launch_focus(), LaunchFocus::RecentSession);

        // Up from first recent session -> All ›; Enter opens Sessions.
        assert_eq!(
            interface.on_key(KeyCode::Up, KeyModifiers::NONE, shown, Duration::ZERO),
            Step::Stay
        );
        assert_eq!(interface.home.launch_focus(), LaunchFocus::RecentAll);
        assert_eq!(
            interface.on_key(KeyCode::Enter, KeyModifiers::NONE, shown, Duration::ZERO),
            Step::LoadSessions
        );
        assert_eq!(interface.screen, Screen::Sessions);

        // Esc returns to Home; Down returns to RecentSession; Enter launches that session.
        assert_eq!(
            interface.on_key(KeyCode::Esc, KeyModifiers::NONE, shown, Duration::ZERO),
            Step::Stay
        );
        assert_eq!(interface.screen, Screen::Home);
        assert_eq!(
            interface.on_key(KeyCode::Down, KeyModifiers::NONE, shown, Duration::ZERO),
            Step::Stay
        );
        match interface.on_key(KeyCode::Enter, KeyModifiers::NONE, shown, Duration::ZERO) {
            Step::Launch(launch) => {
                assert_eq!(
                    launch.1.resume,
                    Some(ResumeMode::Id("sess-recent-1".parse().expect("id")))
                );
            }
            other => panic!("expected session resume Launch, got {other:?}"),
        }

        // Left returns to Accounts column.
        assert_eq!(
            interface.on_key(KeyCode::Left, KeyModifiers::NONE, shown, Duration::ZERO),
            Step::Stay
        );
        assert!(interface.home.account_list_focused());
    }
}
