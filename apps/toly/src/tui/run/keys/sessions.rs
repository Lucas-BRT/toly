//! Input routing and legacy effect adapter for the Sessions browser.

use crate::tui::run::Interface;
use crate::tui::run::screen::{ActionHint, CaptureMode, Step, ordered_browse_hints};
use crate::tui::sessions::SessionsEffect;
use crossterm::event::{KeyCode, KeyModifiers};

/// Sessions routes `/` to the global Menu; local search is bound to `f`.
pub(super) const OWNS_SLASH: bool = false;

/// Local key binding descriptions owned by Sessions.
const BINDINGS: &[ActionHint] = &[
    ActionHint::new("Enter", "Resume"),
    ActionHint::new("f", "Find"),
    ActionHint::new("a", "All folders"),
    ActionHint::new("p", "Provider"),
    ActionHint::new("u", "Account"),
    ActionHint::new("c", "Clear scope"),
    ActionHint::new("m", "More"),
    ActionHint::new("r", "Reload"),
];

/// Returns local binding descriptions for Sessions.
pub(super) const fn bindings() -> &'static [ActionHint] {
    BINDINGS
}

/// Classifies input ownership for Sessions (local search, filter pickers, and Help capture browse globals).
pub(super) const fn capture_mode(interface: &Interface) -> CaptureMode {
    if interface.sessions.is_searching() {
        CaptureMode::TextEdit
    } else if interface.sessions.is_help() || interface.sessions.is_filter_picker() {
        CaptureMode::Modal
    } else {
        CaptureMode::Browse
    }
}

/// Returns ordered contextual action hints for Sessions.
pub(super) fn hints(interface: &Interface) -> Vec<ActionHint> {
    if interface.sessions.is_searching() {
        return vec![
            ActionHint::new("Up/Down", "Pick"),
            ActionHint::new("Enter", "Apply"),
            ActionHint::new("Esc", "Cancel"),
        ];
    }
    if interface.sessions.is_filter_picker() {
        return vec![
            ActionHint::new("Up/Down", "Choose"),
            ActionHint::new("Enter", "Apply"),
            ActionHint::new("Esc", "Cancel"),
        ];
    }
    if interface.sessions.is_help() {
        return vec![
            ActionHint::new("Up/Down", "Scroll"),
            ActionHint::new("Esc", "Close"),
            ActionHint::new("?", "Close"),
        ];
    }
    ordered_browse_hints(
        ActionHint::new("Enter", interface.sessions.selected_verb()),
        &[
            ActionHint::new("f", "Find"),
            ActionHint::new("a", "All folders"),
            ActionHint::new("p", "Provider"),
            ActionHint::new("u", "Account"),
        ],
        !interface.visits.is_at_root(),
        true,
    )
}

/// Handles one key on Sessions via the screen's handler.
pub(super) fn handle_key(
    interface: &mut Interface,
    code: KeyCode,
    modifiers: KeyModifiers,
) -> Step {
    sync_sessions_context(interface);
    match interface.sessions.handle_key(code, modifiers) {
        SessionsEffect::None => Step::Stay,
        SessionsEffect::Back => interface.pop_visit(),
        SessionsEffect::Quit => Step::Quit,
        SessionsEffect::Reload => Step::LoadSessions,
        SessionsEffect::Launch(launch) => Step::Launch(launch),
    }
}

fn sync_sessions_context(interface: &mut Interface) {
    use crate::ops::sessions::SessionFilter;
    use crate::tui::run::sessions_cache_key;
    use std::collections::BTreeMap;
    use std::path::PathBuf;

    let mut accounts = interface
        .account_telemetry
        .keys()
        .cloned()
        .collect::<Vec<_>>();
    if let Some(selected) = &interface.accounts_selected {
        accounts.push(selected.clone());
    }
    for (report, _) in interface.sessions_cache.values() {
        for item in &report.sessions {
            accounts.push(item.account_id.clone());
        }
    }
    interface.sessions.set_known_accounts(accounts);

    let all_key = sessions_cache_key(&SessionFilter::for_directory(None));
    if let Some((all_report, _)) = interface.sessions_cache.get(&all_key) {
        let mut counts: BTreeMap<Option<PathBuf>, usize> = BTreeMap::new();
        for item in &all_report.sessions {
            *counts.entry(item.session.directory.clone()).or_insert(0) += 1;
        }
        let mut ordered: Vec<(Option<PathBuf>, usize)> = counts.into_iter().collect();
        ordered.sort_by(|(ka, ca), (kb, cb)| cb.cmp(ca).then_with(|| ka.cmp(kb)));
        interface.sessions.set_cached_other_folders(ordered);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ops::sessions::SessionFilter;
    use crate::run::agents::AgentRoute;
    use crate::tui::accounts::AccountsData;
    use crate::tui::home::{HomeData, HomeModel};
    use crate::tui::run::Surroundings;
    use crate::tui::run::UiOptions;
    use crate::tui::run::screen::{Screen, Shown};
    use chrono::Utc;
    use std::path::{Path, PathBuf};
    use toly_core::{AccountConfig, ProviderKind};
    use toly_store::{AppConfig, RuntimeState};

    fn test_interface() -> Interface {
        let mut options = UiOptions::resolve(&AppConfig::default(), |_| None);
        options.first_run = false;
        let mut interface = Interface::new(options, PathBuf::from("/repo/toly"));
        interface.screen = Screen::Sessions;
        interface.visits.sync_screen(Screen::Sessions);
        interface.sessions.open_with(
            PathBuf::from("/repo/toly"),
            SessionFilter::for_directory(Some(PathBuf::from("/repo/toly"))),
            vec![],
        );
        interface
    }

    fn send_key(interface: &mut Interface, code: KeyCode) -> Step {
        let accounts = vec![AccountConfig::new(
            "claude-work".parse().expect("id"),
            ProviderKind::Claude,
            "Work".parse().expect("label"),
        )];
        let state = RuntimeState::default();
        let routes: Vec<AgentRoute> = Vec::new();
        let now = Utc::now();
        let data = AccountsData {
            accounts: &accounts,
            statuses: &state.statuses,
            now,
        };
        let model = HomeModel::new(HomeData {
            accounts: data.accounts,
            statuses: data.statuses,
            routes: &routes,
            probed: None,
            update: None,
            now,
        });
        let profile = |_: &AccountConfig| String::new();
        let surroundings = Surroundings {
            state_file: Path::new("state.json"),
            project: "~/toly".to_owned(),
            default_policy: "most-quota".to_owned(),
            chains: Vec::new(),
            update: None,
        };
        let shown = Shown {
            model: &model,
            routes: &routes,
            data,
            probed: None,
            profile: &profile,
            surroundings: &surroundings,
            preview: None,
        };
        interface.on_key(code, KeyModifiers::NONE, shown, std::time::Duration::ZERO)
    }

    #[test]
    fn search_accepts_slash_and_digits() {
        let mut interface = test_interface();

        // In Browse mode, `/` opens the global Menu overlay instead of local search.
        assert_eq!(send_key(&mut interface, KeyCode::Char('/')), Step::Stay);
        assert!(
            interface.menu_origin.is_some(),
            "browse `/` on Sessions must open Menu"
        );
        assert_eq!(send_key(&mut interface, KeyCode::Esc), Step::Stay);
        assert_eq!(interface.screen, Screen::Sessions);
        assert!(interface.menu_origin.is_none());

        // `f` enters local Find; `/` and digits `1`-`6` are typed literally.
        assert_eq!(send_key(&mut interface, KeyCode::Char('f')), Step::Stay);
        assert_eq!(capture_mode(&interface), CaptureMode::TextEdit);

        for ch in ['/', '1', '2', '3', '6', '?', 'q'] {
            assert_eq!(
                send_key(&mut interface, KeyCode::Char(ch)),
                Step::Stay,
                "search input must not trigger global shortcut for {ch:?}"
            );
            assert_eq!(interface.screen, Screen::Sessions);
        }
        assert_eq!(interface.sessions.query_text(), "/1236?q");

        // Enter accepts the filter and returns to browse mode.
        assert_eq!(send_key(&mut interface, KeyCode::Enter), Step::Stay);
        assert_eq!(capture_mode(&interface), CaptureMode::Browse);
        assert_eq!(interface.sessions.query_text(), "/1236?q");
    }

    #[test]
    fn interface_late_filter_response_and_isolated_home_resume() {
        use crate::ops::sessions::{ListedSession, SessionScanReport};
        use crate::tui::run::sessions_cache_key;
        use crate::tui::testing::fixtures::IsolatedTestPaths;
        use toly_core::ResumeMode;
        use toly_providers::{ProviderSession, SessionState};

        let paths = IsolatedTestPaths::new();
        let cwd = paths.home().join("workspace");
        let current_filter = SessionFilter::for_directory(Some(cwd.clone()));
        let old_key = sessions_cache_key(&current_filter);

        let mut options = UiOptions::resolve(&AppConfig::default(), |key| {
            if key == "NO_COLOR" {
                Some(std::ffi::OsString::from("1"))
            } else {
                paths.env_map().get(key).cloned()
            }
        });
        options.first_run = false;
        let mut interface = Interface::new(options, cwd.clone());
        interface.screen = Screen::Sessions;
        interface.visits.sync_screen(Screen::Sessions);
        interface
            .sessions
            .open_with(cwd.clone(), current_filter, vec!["--print".to_owned()]);

        let codex_sid = "01a2343b-7a3b-7bf0-a1cc-4d02cf6075e5";
        let initial_report = SessionScanReport {
            sessions: vec![ListedSession {
                account_id: "codex-work".parse().expect("id"),
                provider: ProviderKind::Codex,
                session: ProviderSession {
                    id: codex_sid.parse().expect("sid"),
                    title: Some("Codex task".to_owned()),
                    directory: Some(cwd),
                    updated_at: Utc::now(),
                    state: SessionState::Saved,
                },
                account_active_pids: 0,
            }],
            warnings: vec![],
        };
        interface.sessions.set_report(initial_report);

        // Pending job for old scope; user presses `a` to switch to all folders.
        let (tx, rx) = std::sync::mpsc::channel();
        interface.sessions_job = Some((old_key, rx));
        assert_eq!(
            send_key(&mut interface, KeyCode::Char('a')),
            Step::LoadSessions
        );
        assert!(interface.sessions.filter().directory.is_none());

        // Stale response for `old_key` arrives; interface must NOT replace the active all-folders scope.
        tx.send(SessionScanReport {
            sessions: vec![],
            warnings: vec![("codex-work".parse().expect("id"), "late".to_owned())],
        })
        .expect("send stale");
        interface.receive_sessions();
        assert!(interface.sessions.filter().directory.is_none());
        assert_eq!(
            interface.sessions.selected_verb(),
            "Resume",
            "cached session stays navigable while refreshing"
        );

        // Resuming `codex-work` session keeps its own owner (`codex-work` / `Codex`) and args,
        // never borrowing Home's `claude-work` account.
        let Step::Launch(launch) = send_key(&mut interface, KeyCode::Enter) else {
            panic!("expected Step::Launch");
        };
        let (asked, req) = *launch;
        assert_eq!(asked, "codex (codex-work)");
        assert_eq!(req.account, Some("codex-work".parse().expect("id")));
        assert_eq!(req.provider, Some(ProviderKind::Codex));
        assert_eq!(
            req.resume,
            Some(ResumeMode::Id(codex_sid.parse().expect("sid")))
        );
        assert_eq!(req.args, vec!["--print".to_owned()]);
    }

    #[test]
    fn p_and_u_open_filter_modals_with_modal_capture_mode() {
        let mut interface = test_interface();

        // `p` opens Provider filter picker in Modal capture mode (digits/`q`/`/` blocked).
        assert_eq!(send_key(&mut interface, KeyCode::Char('p')), Step::Stay);
        assert_eq!(capture_mode(&interface), CaptureMode::Modal);
        assert_eq!(send_key(&mut interface, KeyCode::Char('1')), Step::Stay);
        assert_eq!(interface.screen, Screen::Sessions);
        assert_eq!(send_key(&mut interface, KeyCode::Down), Step::Stay);
        assert_eq!(
            send_key(&mut interface, KeyCode::Enter),
            Step::LoadSessions
        );
        assert_eq!(capture_mode(&interface), CaptureMode::Browse);
        assert_eq!(interface.sessions.filter().provider, Some(ProviderKind::Agy));

        // `u` opens Account filter picker in Modal capture mode; Esc cancels cleanly.
        assert_eq!(send_key(&mut interface, KeyCode::Char('u')), Step::Stay);
        assert_eq!(capture_mode(&interface), CaptureMode::Modal);
        assert_eq!(send_key(&mut interface, KeyCode::Esc), Step::Stay);
        assert_eq!(capture_mode(&interface), CaptureMode::Browse);
        assert_eq!(interface.sessions.filter().account, None);
    }
}
