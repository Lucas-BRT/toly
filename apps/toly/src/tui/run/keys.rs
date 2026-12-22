//! Centralized input routing and visit-stack transitions across screen adapters.

mod accounts;
mod doctor;
#[allow(dead_code)]
pub(in crate::tui::run) mod home;
pub(in crate::tui::run) mod launch;
mod menu;
mod options;
mod routing;
mod sessions;
mod settings;
mod telemetry;
#[cfg(test)]
mod tests;
mod welcome;

use crate::ops::sessions::{DEFAULT_SESSION_LIMIT, SessionFilter};
use crate::tui::maintenance::MaintenanceStart;
use crate::tui::run::screen::{
    ActionHint, CaptureMode, InputOwner, Manage, Screen, Shown, Step, SubjectId, Visit,
};
use crate::tui::run::{Interface, sessions_cache_key};
#[cfg(test)]
use crate::tui::settings::SettingsEffect;
use crate::tui::view::MainTab;
use crossterm::event::{KeyCode, KeyModifiers};
use std::time::Duration;

impl Interface {
    /// Classifies the active screen's input capture mode.
    pub(in crate::tui::run) fn capture_mode(&self) -> CaptureMode {
        if self.menu_origin.is_some() {
            return if self.home.is_help() {
                CaptureMode::Modal
            } else {
                CaptureMode::TextEdit
            };
        }
        match self.screen {
            Screen::Home => home::capture_mode(self),
            Screen::Accounts => accounts::capture_mode(self),
            Screen::Options => options::capture_mode(self),
            Screen::Sessions => sessions::capture_mode(self),
            Screen::Telemetry => telemetry::capture_mode(self),
            Screen::Settings => settings::capture_mode(self),
            Screen::Routing => routing::capture_mode(self),
            Screen::Doctor => doctor::capture_mode(self),
            Screen::Welcome => welcome::capture_mode(self),
            Screen::Summary => launch::capture_mode(self),
        }
    }

    /// Returns ordered contextual action hints for the currently active screen.
    #[allow(dead_code)]
    pub(in crate::tui::run) fn action_hints(&self, shown: Shown<'_>) -> Vec<ActionHint> {
        if self.screen == Screen::Home
            && self.home.is_help()
            && let Some(origin) = &self.menu_origin
        {
            return vec![
                ActionHint::new(
                    "Enter",
                    origin
                        .saved_home
                        .selected_verb(shown.model)
                        .unwrap_or("Open"),
                ),
                ActionHint::new("Up/Down", "Choose"),
                ActionHint::new("/", "Menu"),
                ActionHint::new("?", "Help"),
                ActionHint::new("q", "Quit"),
            ];
        }
        let mut hints = match self.screen {
            Screen::Home => home::hints(self, shown),
            Screen::Accounts => accounts::hints(self),
            Screen::Options => options::hints(self),
            Screen::Sessions => sessions::hints(self),
            Screen::Telemetry => telemetry::hints(self),
            Screen::Settings => settings::hints(self),
            Screen::Routing => routing::hints(self),
            Screen::Doctor => doctor::hints(self),
            Screen::Welcome => welcome::hints(self),
            Screen::Summary => launch::hints(self),
        };
        if self.screen == Screen::Home {
            for hint in &mut hints {
                *hint = match hint.key {
                    "Tab" => ActionHint::new("→", "Accounts"),
                    "Tab/Esc" => ActionHint::new("←/Esc", "Decision"),
                    _ => *hint,
                };
            }
        }
        hints
    }

    /// Returns local key binding descriptions for the active screen.
    pub(in crate::tui::run) const fn local_bindings(&self) -> &'static [ActionHint] {
        match self.screen {
            Screen::Home => home::bindings(),
            Screen::Accounts => accounts::bindings(),
            Screen::Options => options::bindings(),
            Screen::Sessions => sessions::bindings(),
            Screen::Telemetry => telemetry::bindings(),
            Screen::Settings => settings::bindings(),
            Screen::Routing => routing::bindings(),
            Screen::Doctor => doctor::bindings(),
            Screen::Welcome => welcome::bindings(),
            Screen::Summary => launch::bindings(),
        }
    }

    /// Bindings available at the saved origin, including shortcuts omitted from its footer.
    pub(in crate::tui::run) fn help_bindings(&self, shown: Shown<'_>) -> Vec<ActionHint> {
        let mut hints = self.action_hints(shown);
        for hint in self.local_bindings() {
            let available = match self.screen {
                Screen::Home => match hint.key {
                    "a" | "i" | "r" | "o" => true,
                    "c" => self.menu_origin.as_ref().is_some_and(|origin| {
                        origin.saved_home.launch_focus() == crate::tui::home::LaunchFocus::Decision
                            && shown.model.displayed_account().is_some()
                    }),
                    "l" => self.menu_origin.as_ref().is_some_and(|origin| {
                        origin.saved_home.launch_focus() == crate::tui::home::LaunchFocus::Decision
                            && shown.model.login_problem_account().is_some()
                    }),
                    _ => false,
                },
                Screen::Sessions => true,
                Screen::Telemetry => self.telemetry.in_overview(),
                Screen::Accounts if self.accounts.in_detail() => {
                    matches!(hint.key, "l" | "r" | "Space" | "o" | "e" | "x" | "T")
                }
                Screen::Accounts => {
                    matches!(hint.key, "f" | "a" | "i" | "r")
                        || (matches!(hint.key, "l" | "Space")
                            && accounts::selected_subject(self, shown.data).is_some())
                }
                _ => false,
            };
            if available && !hints.iter().any(|item| item.key == hint.key) {
                hints.push(*hint);
            }
        }
        if self.screen != Screen::Options || !options::capture_mode(self).blocks_jumps() {
            hints.push(ActionHint::new("1-6", "Jump to a destination"));
        }
        hints.push(ActionHint::new("Ctrl-C", "Quit"));
        hints
    }

    /// Pushes a destination visit onto the focus stack and enters its screen.
    pub(in crate::tui::run) fn push_visit(
        &mut self,
        origin_subject: Option<SubjectId>,
        screen: Screen,
        subject: Option<SubjectId>,
    ) {
        if self.menu_origin.is_none() {
            self.visits.sync_screen(self.screen);
        }
        self.visits
            .push(origin_subject, Visit::new(screen, subject));
        self.screen = screen;
    }

    /// Pops one visit off the focus stack, or stays put when already at root.
    pub(in crate::tui::run) fn pop_visit(&mut self) -> Step {
        if self.menu_origin.is_none() {
            self.visits.sync_screen(self.screen);
        }
        if let Some(parent) = self.visits.pop() {
            self.screen = parent.screen;
        }
        Step::Stay
    }

    /// Opens Settings directly on a maintenance category (`Setup` or `Updates`).
    pub(in crate::tui::run) fn open_maintenance_in_settings(
        &mut self,
        start: MaintenanceStart,
    ) -> Step {
        settings::open_maintenance(self, start)
    }

    #[cfg(test)]
    pub(in crate::tui::run::keys) fn on_settings_effect(&mut self, effect: SettingsEffect) -> Step {
        settings::on_effect(self, effect)
    }

    /// Active or parent top-level tab for the current screen.
    pub(in crate::tui::run) const fn active_tab(&self) -> MainTab {
        match self.screen {
            Screen::Home | Screen::Options | Screen::Summary | Screen::Welcome => MainTab::Home,
            Screen::Accounts => MainTab::Accounts,
            Screen::Sessions => MainTab::Sessions,
            Screen::Telemetry => MainTab::Usage,
            Screen::Settings | Screen::Routing => MainTab::Settings,
            Screen::Doctor => MainTab::Doctor,
        }
    }

    /// Whether the active screen currently owns `/` locally instead of opening Menu.
    const fn adapter_owns_slash(&self) -> bool {
        matches!(self.screen, Screen::Sessions if sessions::OWNS_SLASH)
    }

    /// Jumps directly to one of the six top-level destinations with Launch (`Home`) as parent.
    fn jump_to_tab(&mut self, tab: MainTab) -> Step {
        self.options = None;
        self.options_baseline = None;
        self.menu_origin = None;
        if self.screen == Screen::Telemetry || tab == MainTab::Usage {
            telemetry::reset_to_overview(self);
        }
        match tab {
            MainTab::Home => home::enter_root(self),
            MainTab::Accounts => {
                self.accounts_selected = None;
                self.accounts.open(None);
                self.visits
                    .jump_from_root(Visit::new(Screen::Accounts, None));
                self.screen = Screen::Accounts;
                Step::Stay
            }
            MainTab::Sessions => {
                let filter = SessionFilter {
                    provider: None,
                    account: None,
                    directory: Some(self.cwd.clone()),
                    limit_per_account: DEFAULT_SESSION_LIMIT,
                };
                let key = sessions_cache_key(&filter);
                let cached = self.sessions_cache.get(&key).cloned();
                self.sessions
                    .open_cached(self.cwd.clone(), filter, vec![], cached);
                self.visits
                    .jump_from_root(Visit::new(Screen::Sessions, None));
                self.screen = Screen::Sessions;
                Step::LoadSessions
            }
            MainTab::Usage => {
                self.visits
                    .jump_from_root(Visit::new(Screen::Telemetry, None));
                self.screen = Screen::Telemetry;
                Step::LoadTelemetry(None)
            }
            MainTab::Settings => {
                self.settings.open();
                self.visits
                    .jump_from_root(Visit::new(Screen::Settings, None));
                self.screen = Screen::Settings;
                Step::Manage(Manage::ReadPreferences)
            }
            MainTab::Doctor => {
                self.doctor.open();
                self.visits.jump_from_root(Visit::new(Screen::Doctor, None));
                self.screen = Screen::Doctor;
                Step::Manage(Manage::Check)
            }
        }
    }

    /// Routes one key through the centralized ownership order:
    /// 1. Terminal owner (`Ctrl-C`; small-terminal gate lives in the event loop).
    /// 2. Modal / `TextEdit` (literal `q`, digits, `/`, `?`) and dirty-draft jump blocks.
    /// 3. Browse globals (`1`-`6` direct jumps, `/` Menu, `q` quit).
    /// 4. Local screen actions via the single active destination adapter.
    pub(in crate::tui::run) fn on_key(
        &mut self,
        code: KeyCode,
        modifiers: KeyModifiers,
        shown: Shown<'_>,
        elapsed: Duration,
    ) -> Step {
        if self.input_owner == InputOwner::Child {
            return Step::Stay;
        }

        if self.menu_origin.is_some() {
            return menu::handle_key(self, code, modifiers, shown, elapsed);
        }

        if self.menu_origin.is_none() {
            self.visits.sync_screen(self.screen);
        }

        if code == KeyCode::Char('c') && modifiers.contains(KeyModifiers::CONTROL) {
            return Step::Quit;
        }

        let mode = self.capture_mode();
        if mode.captures_browse_globals() {
            return self.dispatch_screen_key(code, modifiers, shown, elapsed);
        }

        if mode.blocks_jumps() {
            if modifiers.is_empty() && code == KeyCode::Char('?') {
                menu::open(self, shown, true);
                return Step::Stay;
            }
            if modifiers.is_empty()
                && (matches!(code, KeyCode::Char('q' | '/'))
                    || matches!(code, KeyCode::Char(ch) if MainTab::from_digit(ch).is_some()))
            {
                if let Some(options) = &mut self.options
                    && self.screen == Screen::Options
                {
                    options.set_notice("Unsaved draft: press Esc to discard or Enter to edit.");
                }
                return Step::Stay;
            }
            return self.dispatch_screen_key(code, modifiers, shown, elapsed);
        }

        if modifiers.is_empty() {
            if self.screen == Screen::Home && !self.home.is_typing() && !self.home.is_help() {
                let horizontal = match code {
                    KeyCode::Right if !self.home.account_list_focused() => Some(KeyCode::Tab),
                    KeyCode::Left if self.home.account_list_focused() => Some(KeyCode::BackTab),
                    _ => None,
                };
                if let Some(key) = horizontal {
                    return self.dispatch_screen_key(key, modifiers, shown, elapsed);
                }
            }
            if matches!(code, KeyCode::Tab | KeyCode::BackTab) && !self.tab_cycles_sections(shown) {
                let linear = if code == KeyCode::Tab {
                    KeyCode::Down
                } else {
                    KeyCode::Up
                };
                return self.dispatch_screen_key(linear, modifiers, shown, elapsed);
            }
            if let KeyCode::Char(ch) = code
                && let Some(tab) = MainTab::from_digit(ch)
            {
                return self.jump_to_tab(tab);
            }
            if code == KeyCode::Char('/') && !self.adapter_owns_slash() {
                menu::open(self, shown, false);
                return Step::Stay;
            }
            if code == KeyCode::Char('?') {
                menu::open(self, shown, true);
                return Step::Stay;
            }
            if code == KeyCode::Char('q') {
                return Step::Quit;
            }
        }

        self.dispatch_screen_key(code, modifiers, shown, elapsed)
    }

    /// Lets an adapter opt into Tab for section cycling; other screens use linear row order.
    fn tab_cycles_sections(&self, shown: Shown<'_>) -> bool {
        self.action_hints(shown).iter().any(|hint| {
            hint.key.starts_with("Tab") && hint.label.to_ascii_lowercase().contains("section")
        })
    }

    /// Hands an unconsumed key to the single active screen adapter.
    fn dispatch_screen_key(
        &mut self,
        code: KeyCode,
        modifiers: KeyModifiers,
        shown: Shown<'_>,
        elapsed: Duration,
    ) -> Step {
        match self.screen {
            Screen::Home => home::handle_key(self, code, modifiers, shown, elapsed),
            Screen::Accounts => accounts::handle_key(self, code, modifiers, shown),
            Screen::Options => options::handle_key(self, code, modifiers, shown),
            Screen::Routing => routing::handle_key(self, code, modifiers),
            Screen::Settings => settings::handle_key(self, code, modifiers),
            Screen::Doctor => doctor::handle_key(self, code, modifiers),
            Screen::Sessions => sessions::handle_key(self, code, modifiers),
            Screen::Telemetry => telemetry::handle_key(self, code, modifiers),
            Screen::Welcome => welcome::handle_key(self, code, modifiers),
            Screen::Summary => launch::handle_key(self, code, modifiers),
        }
    }
}
