//! Input routing and effect adapter for the Accounts screens.

use crate::ops::sessions::{DEFAULT_SESSION_LIMIT, SessionFilter};
use crate::tui::accounts::{AccountsData, AccountsEffect};
use crate::tui::home::OptionsStart;
use crate::tui::run::screen::{
    ActionHint, CaptureMode, Manage, Screen, Shown, Step, SubjectId, Visit, ordered_browse_hints,
    run_on,
};
use crate::tui::run::{Interface, sessions_cache_key};
use crossterm::event::{KeyCode, KeyModifiers};
use toly_core::{AccountConfig, AccountId};

/// Local key binding descriptions owned by Accounts.
const BINDINGS: &[ActionHint] = &[
    ActionHint::new("Enter", "Details"),
    ActionHint::new("f", "Filters"),
    ActionHint::new("a", "Add"),
    ActionHint::new("i", "Import"),
    ActionHint::new("l", "Log in"),
    ActionHint::new("r", "Probe"),
    ActionHint::new("Space", "Enable/disable"),
    ActionHint::new("o", "Options"),
    ActionHint::new("e", "Edit"),
    ActionHint::new("x", "Remove"),
    ActionHint::new("T", "Usage"),
];

/// Returns local binding descriptions for Accounts.
pub(super) const fn bindings() -> &'static [ActionHint] {
    BINDINGS
}

/// Classifies input ownership for Accounts (text editors and modals capture global shortcuts).
pub(super) fn capture_mode(interface: &Interface) -> CaptureMode {
    if interface.accounts.is_text_edit() {
        CaptureMode::TextEdit
    } else if interface.accounts.captures_digits() {
        CaptureMode::Modal
    } else {
        CaptureMode::Browse
    }
}

/// Returns ordered contextual action hints for Accounts.
pub(super) fn hints(interface: &Interface) -> Vec<ActionHint> {
    if interface.accounts.is_text_edit() {
        return vec![
            ActionHint::new("Enter", "Save"),
            ActionHint::new("Ctrl-G", "Submit"),
            ActionHint::new("Esc", "Cancel"),
        ];
    }
    if interface.accounts.captures_digits() {
        return vec![
            ActionHint::new("Enter", "Confirm"),
            ActionHint::new("Esc", "Cancel"),
        ];
    }
    if interface.accounts.in_detail() {
        return ordered_browse_hints(
            ActionHint::new("Enter", interface.accounts.detail_selected_verb_hint()),
            &[ActionHint::new("Tab", "Section")],
            !interface.visits.is_at_root(),
            true,
        );
    }
    ordered_browse_hints(
        ActionHint::new("Enter", "Details"),
        &[ActionHint::new("f", "Filters"), ActionHint::new("a", "Add")],
        !interface.visits.is_at_root(),
        true,
    )
}

/// Returns the stable subject identity of the selected account in Accounts.
pub(super) fn selected_subject(interface: &Interface, data: AccountsData<'_>) -> Option<SubjectId> {
    selected_account_id(interface, data).map(SubjectId::Account)
}

fn selected_account_id(interface: &Interface, data: AccountsData<'_>) -> Option<AccountId> {
    if let Some(id) = interface.accounts.selected_account_id(data) {
        return Some(id);
    }
    let visible = interface.accounts.visible(data);
    if let Some(id) = &interface.accounts_selected
        && visible.iter().any(|account| &account.id == id)
    {
        return Some(id.clone());
    }
    visible.first().map(|account| account.id.clone())
}

/// Handles one key on Accounts via the screen's handler.
pub(super) fn handle_key(
    interface: &mut Interface,
    code: KeyCode,
    modifiers: KeyModifiers,
    shown: Shown<'_>,
) -> Step {
    let effect = interface.accounts.handle_key(code, modifiers, shown.data);
    match &effect {
        AccountsEffect::Login(id)
        | AccountsEffect::Run(id)
        | AccountsEffect::OpenTelemetry(id)
        | AccountsEffect::Options(id)
        | AccountsEffect::OpenSessions(id) => {
            interface.accounts_selected = Some(id.clone());
        }
        _ => {
            interface.accounts_selected = interface.accounts.selected_account_id(shown.data);
        }
    }
    if interface.visits.current().screen == Screen::Accounts {
        let subj = selected_subject(interface, shown.data);
        let top = Visit::new(Screen::Accounts, subj.clone());
        interface.visits.push(subj, top);
    }
    if let AccountsEffect::Options(id) = effect {
        super::options::open(interface, OptionsStart::Account(id), shown);
        return Step::Stay;
    }
    on_effect(interface, effect, shown.data.accounts)
}

/// Translates an [`AccountsEffect`] into a loop [`Step`] and visit stack transition.
pub(super) fn on_effect(
    interface: &mut Interface,
    effect: AccountsEffect,
    accounts: &[AccountConfig],
) -> Step {
    match effect {
        AccountsEffect::None | AccountsEffect::Options(_) => Step::Stay,
        AccountsEffect::Back => interface.pop_visit(),
        AccountsEffect::Quit => Step::Quit,
        AccountsEffect::Probe => {
            interface.accounts.show_progress();
            Step::Probe
        }
        AccountsEffect::Login(account) => Step::Login(account),
        AccountsEffect::Run(id) => run_on(id, accounts),
        AccountsEffect::OpenSessions(id) => {
            let provider = accounts
                .iter()
                .find(|account| account.id == id)
                .map(|account| account.provider);
            let filter = SessionFilter {
                provider,
                account: Some(id.clone()),
                directory: Some(interface.cwd.clone()),
                limit_per_account: DEFAULT_SESSION_LIMIT,
            };
            let key = sessions_cache_key(&filter);
            let cached = interface.sessions_cache.get(&key).cloned();
            interface
                .sessions
                .open_cached(interface.cwd.clone(), filter, vec![], cached);
            interface.push_visit(
                Some(SubjectId::Account(id.clone())),
                Screen::Sessions,
                Some(SubjectId::Account(id)),
            );
            Step::LoadSessions
        }
        AccountsEffect::SetEnabled(account, enabled) => {
            Step::Manage(Manage::SetEnabled(account, enabled))
        }
        AccountsEffect::Edit(change) => Step::Manage(Manage::Edit(change)),
        AccountsEffect::MeasureProfile(account) => Step::Manage(Manage::MeasureProfile(account)),
        AccountsEffect::Remove(removal) => Step::Manage(Manage::Remove(removal)),
        AccountsEffect::PreviewAdd(provider, id) => Step::Manage(Manage::PreviewAdd(provider, id)),
        AccountsEffect::ReadImport => Step::Manage(Manage::ReadImport),
        AccountsEffect::Import(providers) => Step::Manage(Manage::Import(providers)),
        AccountsEffect::Add(addition) => Step::Add(Box::new(addition)),
        AccountsEffect::LoadTelemetry(account) => Step::LoadTelemetry(Some(account)),
        AccountsEffect::OpenTelemetry(account) => {
            interface.push_visit(
                Some(SubjectId::Account(account.clone())),
                Screen::Telemetry,
                Some(SubjectId::Account(account.clone())),
            );
            Step::LoadTelemetry(Some(account))
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::tui::accounts::{AccountsData, AccountsFrame};
    use crate::tui::home::{HomeData, HomeModel};
    use crate::tui::run::screen::{Screen, Shown, Step};
    use crate::tui::run::{Interface, Surroundings, UiOptions};
    use crate::tui::testing::fixtures::{FakeAccounts, IsolatedTestPaths};
    use crate::tui::testing::{ColorCapability, RenderedFrame, Viewport};
    use crossterm::event::{KeyCode, KeyModifiers};
    use std::time::Duration;
    use toly_core::{AccountConfig, AccountId};
    use toly_store::AppConfig;

    fn isolated_accounts_interface(paths: &IsolatedTestPaths, fixture: &FakeAccounts) -> Interface {
        let env = paths.env_map();
        let cfg = AppConfig {
            accounts: fixture.accounts().to_vec(),
            ..AppConfig::default()
        };
        let options = UiOptions::resolve(&cfg, |key| {
            if key == "NO_COLOR" {
                Some(std::ffi::OsString::from("1"))
            } else {
                env.get(key).cloned()
            }
        });
        let mut iface = Interface::new(options, paths.home().to_path_buf());
        iface.screen = Screen::Accounts;
        iface.visits.sync_screen(iface.screen);
        iface
    }

    #[test]
    fn isolated_env_account_actions_preserve_scope_through_key_adapter() {
        let paths = IsolatedTestPaths::new();
        let fixture = FakeAccounts::standard_mix();
        let mut iface = isolated_accounts_interface(&paths, &fixture);
        let model = HomeModel::new(HomeData {
            accounts: fixture.accounts(),
            statuses: fixture.statuses(),
            routes: &[],
            probed: None,
            update: None,
            now: fixture.now(),
        });
        let state_file = paths.xdg_config_home().join("state.json");
        let surroundings = Surroundings {
            state_file: &state_file,
            project: "~/demo".to_owned(),
            default_policy: "most-quota".to_owned(),
            chains: Vec::new(),
            update: None,
        };
        let profile =
            |account: &AccountConfig| format!("{}/{}", paths.home().display(), account.id);
        let data = AccountsData {
            accounts: fixture.accounts(),
            statuses: fixture.statuses(),
            now: fixture.now(),
        };
        let shown = Shown {
            model: &model,
            routes: &[],
            data,
            probed: None,
            profile: &profile,
            surroundings: &surroundings,
            preview: None,
        };

        let target_id: AccountId = "claude-work".parse().expect("id");
        iface.accounts.open(Some(target_id.clone()));
        iface.accounts_selected = Some(target_id.clone());

        // Tab cycles detail sections instead of linear Down because hints include `Tab Section`.
        let hints = iface.action_hints(shown);
        assert!(
            hints.iter().any(|h| h.key == "Tab" && h.label == "Section"),
            "Account detail hints must expose `Tab Section`: {hints:?}"
        );
        assert_eq!(
            iface.accounts.active_detail_tab(),
            crate::tui::accounts::DetailTab::Quota
        );
        iface.on_key(KeyCode::Tab, KeyModifiers::NONE, shown, Duration::ZERO);
        assert_eq!(
            iface.accounts.active_detail_tab(),
            crate::tui::accounts::DetailTab::Sessions
        );

        // Inside Sessions tab, Down -> Enter opens Screen::Sessions scoped to claude-work.
        iface.on_key(KeyCode::Down, KeyModifiers::NONE, shown, Duration::ZERO);
        let sess_step = iface.on_key(KeyCode::Enter, KeyModifiers::NONE, shown, Duration::ZERO);
        assert_eq!(sess_step, Step::LoadSessions);
        assert_eq!(iface.screen, Screen::Sessions);
        assert_eq!(iface.sessions.filter().account.as_ref(), Some(&target_id));

        // Return to Account detail and verify Right/Left moves to Account actions (`Run on claude-work`).
        iface.on_key(KeyCode::Esc, KeyModifiers::NONE, shown, Duration::ZERO);
        assert_eq!(iface.screen, Screen::Accounts);
        iface.accounts.open(Some(target_id.clone()));
        iface.on_key(KeyCode::Right, KeyModifiers::NONE, shown, Duration::ZERO);
        let step = iface.on_key(KeyCode::Enter, KeyModifiers::NONE, shown, Duration::ZERO);
        assert!(
            matches!(
                step,
                Step::Launch(ref box_req)
                    if box_req.1.account.as_ref() == Some(&target_id)
            ),
            "expected scoped Launch on {target_id}, got {step:?}"
        );

        // Options ('o') opens Run Options scoped to claude-work.
        let step = iface.on_key(
            KeyCode::Char('o'),
            KeyModifiers::NONE,
            shown,
            Duration::ZERO,
        );
        assert_eq!(step, Step::Stay);
        assert_eq!(iface.screen, Screen::Options);
        iface.on_key(KeyCode::Esc, KeyModifiers::NONE, shown, Duration::ZERO);
        assert_eq!(iface.screen, Screen::Accounts);

        // Left returns from Account actions back to left column.
        iface.on_key(KeyCode::Left, KeyModifiers::NONE, shown, Duration::ZERO);
        assert!(
            iface
                .action_hints(shown)
                .iter()
                .any(|h| h.key == "Enter" && h.label == "Open")
        );

        // Return to Accounts list and verify rendering at 80x24 and 128x38 under NO_COLOR.
        iface.on_key(KeyCode::Esc, KeyModifiers::NONE, shown, Duration::ZERO);
        assert_eq!(iface.screen, Screen::Accounts);
        assert_monochrome_viewports(&iface.accounts, data, &profile);
    }

    fn assert_monochrome_viewports(
        state: &crate::tui::accounts::AccountsState,
        data: AccountsData<'_>,
        profile: &dyn Fn(&AccountConfig) -> String,
    ) {
        let theme = ColorCapability::Monochrome.native_theme();
        for viewport in Viewport::ALL {
            let frame = RenderedFrame::draw(viewport, |frame| {
                AccountsFrame {
                    state,
                    data,
                    theme: &theme,
                    probed: None,
                    profile,
                    status: None,
                    telemetry: None,
                }
                .render(frame, frame.area());
            });
            frame.assert_bounds();
            frame.assert_monochrome();
        }
    }
}
