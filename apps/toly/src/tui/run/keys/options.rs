//! Input routing and legacy effect adapter for Run Options.

use crate::run::agents::AgentTarget;
use crate::tui::home::OptionsStart;
use crate::tui::options::{OptionsEffect, OptionsState};
use crate::tui::run::Interface;
use crate::tui::run::screen::{
    ActionHint, CaptureMode, Preview, Screen, Shown, Step, SubjectId, ordered_browse_hints,
};
use crossterm::event::{KeyCode, KeyModifiers};

/// Local key binding descriptions owned by Run Options.
const BINDINGS: &[ActionHint] = &[
    ActionHint::new("Enter", "Choose"),
    ActionHint::new("Space", "Toggle"),
    ActionHint::new("l", "Log in"),
    ActionHint::new("Esc", "Back"),
];

/// Returns local binding descriptions for Run Options.
pub(super) const fn bindings() -> &'static [ActionHint] {
    BINDINGS
}

/// Returns `true` when the active Run Options form differs from its initial baseline.
fn has_dirty_draft(interface: &Interface) -> bool {
    let (Some(options), Some(baseline)) = (&interface.options, &interface.options_baseline) else {
        return false;
    };
    &options.request() != baseline
}

/// Classifies input ownership for Run Options (Arguments text input, locked modal, or dirty draft).
pub(super) fn capture_mode(interface: &Interface) -> CaptureMode {
    let Some(options) = &interface.options else {
        return CaptureMode::Browse;
    };
    if options.captures_digits() {
        let is_text_edit = options
            .footer_keys()
            .first()
            .is_some_and(|(key, _)| *key == "type");
        if is_text_edit {
            CaptureMode::TextEdit
        } else {
            CaptureMode::Modal
        }
    } else if has_dirty_draft(interface) {
        CaptureMode::Draft
    } else {
        CaptureMode::Browse
    }
}

/// Returns ordered contextual action hints for Run Options.
pub(super) fn hints(interface: &Interface) -> Vec<ActionHint> {
    match capture_mode(interface) {
        CaptureMode::TextEdit => vec![
            ActionHint::new("Type", "Edit"),
            ActionHint::new("Enter", "Next"),
            ActionHint::new("Esc", "Back"),
        ],
        CaptureMode::Modal => vec![
            ActionHint::new("Up/Down", "Choose"),
            ActionHint::new("Enter", "Save"),
            ActionHint::new("Esc", "Cancel"),
        ],
        CaptureMode::Draft => vec![
            ActionHint::new("Enter", "Choose"),
            ActionHint::new("Esc", "Discard"),
            ActionHint::new("?", "Help"),
        ],
        CaptureMode::Browse => ordered_browse_hints(
            ActionHint::new("Enter", "Choose"),
            &[ActionHint::new("l", "Log in")],
            !interface.visits.is_at_root(),
            true,
        ),
    }
}

/// Opens Run Options and records the baseline request to detect dirty drafts.
pub(super) fn open(interface: &mut Interface, start: OptionsStart, shown: Shown<'_>) {
    let recommended = || shown.routes.first().map(|route| route.target.clone());
    let (asked, account, subject) = match start {
        OptionsStart::Recommended => {
            let target = recommended();
            let subject = target.as_ref().map(|t| match t {
                AgentTarget::Provider(p) => SubjectId::Provider(*p),
                AgentTarget::Chain(c) => SubjectId::Chain(c.clone()),
            });
            (target, None, subject)
        }
        OptionsStart::Agent(target) => {
            let subject = match &target {
                AgentTarget::Provider(p) => SubjectId::Provider(*p),
                AgentTarget::Chain(c) => SubjectId::Chain(c.clone()),
            };
            (Some(target), None, Some(subject))
        }
        OptionsStart::Account(id) => {
            let account = shown.data.accounts.iter().find(|a| a.id == id);
            (
                account.map(|a| AgentTarget::Provider(a.provider)),
                Some(id.clone()),
                Some(SubjectId::Account(id)),
            )
        }
    };
    match OptionsState::open(asked.as_ref(), shown.options_data()) {
        Some(mut options) => {
            if let Some(account) = account {
                options.choose_account(account);
            }
            interface.options_baseline = Some(options.request());
            interface.options = Some(options);
            interface.push_visit(None, Screen::Options, subject);
        }
        None => interface
            .home
            .set_notice("No enabled account to run on yet."),
    }
}

/// Launches what the options ask for, or displays why they cannot.
fn launch_options(interface: &mut Interface, preview: &Preview) -> Step {
    let Some(options) = &mut interface.options else {
        return Step::Stay;
    };
    let request = match options.request() {
        Ok(request) => request,
        Err(reason) => {
            options.set_notice(reason);
            interface.screen = Screen::Options;
            return Step::Stay;
        }
    };
    if preview.request.as_ref() == Ok(&request)
        && let Err(reason) = preview.launchable()
    {
        options.set_notice(reason);
        interface.screen = Screen::Options;
        return Step::Stay;
    }
    Step::Launch(Box::new((options.asked(), request)))
}

/// Handles one key on Run Options via the screen's legacy handler.
pub(super) fn handle_key(
    interface: &mut Interface,
    code: KeyCode,
    modifiers: KeyModifiers,
    shown: Shown<'_>,
) -> Step {
    let (Some(options), Some(preview)) = (&mut interface.options, shown.preview) else {
        return interface.pop_visit();
    };
    match options.handle_key(code, modifiers, shown.options_data()) {
        OptionsEffect::None => Step::Stay,
        OptionsEffect::Quit => Step::Quit,
        OptionsEffect::Back => {
            interface.options = None;
            interface.options_baseline = None;
            interface.pop_visit()
        }
        OptionsEffect::Launch => launch_options(interface, preview),
        OptionsEffect::Login(id) => Step::Login(id),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::run::agents::AgentRoute;
    use crate::tui::home::{HomeData, HomeModel};
    use crate::tui::run::appearance::UiOptions;
    use crate::tui::run::host::Surroundings;
    use chrono::Utc;
    use std::path::{Path, PathBuf};
    use toly_core::{AccountConfig, AccountStatus, ProviderKind, SelectionPolicy};
    use toly_store::AppConfig;

    #[test]
    fn ctrl_g_and_run_validate_and_preserve_current_preflight_request() {
        let accounts = vec![AccountConfig::new(
            "claude-work".parse().expect("id"),
            ProviderKind::Claude,
            "Work".parse().expect("label"),
        )];
        let statuses: Vec<AccountStatus> = Vec::new();
        let data = crate::tui::accounts::AccountsData {
            accounts: &accounts,
            statuses: &statuses,
            now: Utc::now(),
        };
        let routes = vec![AgentRoute {
            target: AgentTarget::Provider(ProviderKind::Claude),
            selection: Err("no measured quota".to_owned()),
        }];
        let surroundings = Surroundings {
            state_file: Path::new("state.json"),
            project: ".".to_owned(),
            default_policy: SelectionPolicy::MostQuota.as_str().to_owned(),
            chains: Vec::new(),
            update: None,
        };
        let model = HomeModel::new(HomeData {
            accounts: &accounts,
            statuses: &statuses,
            routes: &routes,
            now: Utc::now(),
            probed: None,
            update: None,
        });
        let options = UiOptions::resolve(&AppConfig::default(), |_| None);
        let mut interface = Interface::new(options, PathBuf::from("."));
        let profile = |_: &AccountConfig| String::new();
        let stale_preview = Preview {
            request: Ok(AgentTarget::Provider(ProviderKind::Claude).request(false)),
            plan: Err("no measured quota".to_owned()),
        };
        let shown = Shown {
            surroundings: &surroundings,
            routes: &routes,
            preview: Some(&stale_preview),
            model: &model,
            data,
            probed: None,
            profile: &profile,
        };

        open(&mut interface, OptionsStart::Recommended, shown);
        // Move to RequireQuota and toggle it on, then press Ctrl+G while stale preview had Err.
        for _ in 0..5 {
            assert_eq!(
                handle_key(&mut interface, KeyCode::Down, KeyModifiers::NONE, shown),
                Step::Stay
            );
        }
        assert_eq!(
            handle_key(
                &mut interface,
                KeyCode::Char(' '),
                KeyModifiers::NONE,
                shown
            ),
            Step::Stay
        );
        let step = handle_key(
            &mut interface,
            KeyCode::Char('g'),
            KeyModifiers::CONTROL,
            shown,
        );
        match step {
            Step::Launch(boxed) => assert!(boxed.1.require_quota, "must preserve preflight"),
            other => panic!("expected Step::Launch, got {other:?}"),
        }
    }
}
