//! Input routing and legacy effect adapter for the Launch (`Home`) screen and `/` Menu.

use crate::ops::sessions::{DEFAULT_SESSION_LIMIT, SessionFilter};
use crate::run::routing::RunRequest;
use crate::tui::home::HomeEffect;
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
    ActionHint::new("o", "Options"),
    ActionHint::new("a", "Add account"),
    ActionHint::new("i", "Import"),
    ActionHint::new("r", "Probe"),
    ActionHint::new("Tab", "Search"),
    ActionHint::new("/", "Menu"),
    ActionHint::new("?", "Help"),
    ActionHint::new("q", "Quit"),
];

/// Returns local binding descriptions for Launch.
pub(super) const fn bindings() -> &'static [ActionHint] {
    BINDINGS
}

/// Classifies input ownership for Launch (including transient Menu palette and Help).
pub(super) const fn capture_mode(interface: &Interface) -> CaptureMode {
    if interface.home.captures_digits() {
        CaptureMode::TextEdit
    } else {
        CaptureMode::Browse
    }
}

/// Returns ordered contextual action hints for Launch.
pub(super) fn hints(interface: &Interface, shown: Shown<'_>) -> Vec<ActionHint> {
    if interface.home.captures_digits() {
        return vec![
            ActionHint::new("Up/Down", "Choose"),
            ActionHint::new("Enter", "Select"),
            ActionHint::new("Esc", "Back"),
        ];
    }
    let primary = if shown.routes.iter().any(|route| route.selection.is_ok()) {
        ActionHint::new("Enter", "Run")
    } else {
        ActionHint::new("Enter", "Open")
    };
    let contextual = if shown.data.accounts.is_empty() {
        [ActionHint::new("a", "Add"), ActionHint::new("i", "Import")]
    } else {
        [
            ActionHint::new("o", "Options"),
            ActionHint::new("r", "Probe"),
        ]
    };
    ordered_browse_hints(primary, &contextual, false, true)
}

/// Stable subject identity for the current Launch screen state.
pub(super) fn subject(shown: Shown<'_>) -> Option<SubjectId> {
    shown
        .routes
        .iter()
        .find_map(|route| route.selection.as_ref().ok())
        .map(|sel| SubjectId::Account(sel.account.id.clone()))
}

/// Opens the `/` Menu (currently backed by the legacy Home palette), recording its transient origin.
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

/// Handles one key on Launch or inside the transient `/` Menu.
pub(super) fn handle_key(
    interface: &mut Interface,
    code: KeyCode,
    modifiers: KeyModifiers,
    shown: Shown<'_>,
    elapsed: Duration,
) -> Step {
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
                // Palette closed without an action: restore Home and return to the exact origin.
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

/// Translates a legacy [`HomeEffect`] into a loop [`Step`] and visit stack transition.
pub(super) fn on_effect(interface: &mut Interface, effect: HomeEffect, shown: Shown<'_>) -> Step {
    match effect {
        HomeEffect::None => Step::Stay,
        // Esc at root Launch stays on Launch (tab focus retired).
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
        HomeEffect::Options(start) => {
            super::options::open(interface, start, shown);
            Step::Stay
        }
        HomeEffect::Login(account) => Step::Login(account),
    }
}

/// Ensures visit stack root sync when jumping directly to Home.
pub(super) fn enter_root(interface: &mut Interface) -> Step {
    interface
        .visits
        .jump_from_root(Visit::new(Screen::Home, None));
    interface.screen = Screen::Home;
    Step::Stay
}
