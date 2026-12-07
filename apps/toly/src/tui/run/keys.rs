//! What each key and each effect of a screen leads to.

#[cfg(test)]
mod tests;

use crate::ops::sessions::{DEFAULT_SESSION_LIMIT, SessionFilter};
use crate::run::agents::AgentTarget;
use crate::run::routing::RunRequest;
use crate::tui::accounts::AccountsEffect;
use crate::tui::doctor::DoctorEffect;
use crate::tui::home::{HomeEffect, OptionsStart};
use crate::tui::launch::SummaryAction;
use crate::tui::launch::view::SummaryFrame;
use crate::tui::maintenance::MaintenanceEffect;
use crate::tui::options::view::dry_run_rows;
use crate::tui::options::{DryRunState, OptionsEffect, OptionsState};
use crate::tui::routing::RoutingEffect;
use crate::tui::run::screen::{Ended, Manage, Preview, Screen, Shown, Step, launch_of, run_on};
use crate::tui::run::{Interface, sessions_cache_key};
use crate::tui::sessions::SessionsEffect;
use crate::tui::settings::SettingsEffect;
use crate::tui::telemetry::TelemetryEffect;
use crate::tui::view::MainTab;
use crate::tui::welcome::WelcomeEffect;
use crossterm::event::{KeyCode, KeyModifiers};
use std::time::Duration;
use toly_core::{AccountConfig, ResumeMode, StatusLookup};

impl Interface {
    fn open_options(&mut self, start: OptionsStart, shown: Shown<'_>) {
        let recommended = || shown.routes.first().map(|route| route.target.clone());
        let (asked, account) = match start {
            OptionsStart::Recommended => (recommended(), None),
            OptionsStart::Agent(target) => (Some(target), None),
            OptionsStart::Account(id) => {
                let account = shown.data.accounts.iter().find(|a| a.id == id);
                (account.map(|a| AgentTarget::Provider(a.provider)), Some(id))
            }
        };
        match OptionsState::open(asked.as_ref(), shown.options_data()) {
            Some(mut options) => {
                if let Some(account) = account {
                    options.choose_account(account);
                }
                self.options = Some(options);
                self.screen = Screen::Options;
            }
            None => self.home.set_notice("No enabled account to run on yet."),
        }
    }

    /// Launches what the options ask for, or says why they cannot.
    fn launch_options(&mut self, preview: &Preview) -> Step {
        let Some(options) = &mut self.options else {
            return Step::Stay;
        };
        match preview.launchable() {
            Ok(request) => Step::Launch(Box::new((options.asked(), request))),
            Err(reason) => {
                options.set_notice(reason);
                self.screen = Screen::Options;
                Step::Stay
            }
        }
    }

    fn on_options_key(&mut self, code: KeyCode, modifiers: KeyModifiers, shown: Shown<'_>) -> Step {
        let (Some(options), Some(preview)) = (&mut self.options, shown.preview) else {
            self.screen = Screen::Home;
            return Step::Stay;
        };
        let on_dry_run = self.screen == Screen::DryRun;
        let effect = if on_dry_run {
            self.dry_run.handle_key(code, modifiers)
        } else {
            options.handle_key(code, modifiers, shown.options_data())
        };
        match effect {
            OptionsEffect::None => Step::Stay,
            OptionsEffect::Quit => Step::Quit,
            OptionsEffect::Back => {
                self.screen = if on_dry_run {
                    Screen::Options
                } else {
                    Screen::Home
                };
                Step::Stay
            }
            OptionsEffect::Launch => self.launch_options(preview),
            OptionsEffect::DryRun => {
                match (&preview.request, &preview.plan) {
                    (Ok(request), Ok(plan)) => {
                        let rows = dry_run_rows(plan, request.require_quota);
                        self.dry_run = DryRunState::new(rows);
                        self.screen = Screen::DryRun;
                    }
                    (Err(reason), _) | (_, Err(reason)) => options.set_notice(reason.clone()),
                }
                Step::Stay
            }
        }
    }

    pub(in crate::tui::run) fn summary<'a>(
        &'a self,
        ended: &'a Ended,
        shown: Shown<'a>,
        elapsed: Duration,
    ) -> SummaryFrame<'a> {
        let account = ended.end.record.account();
        SummaryFrame {
            state: &ended.choice,
            end: &ended.end,
            theme: &self.theme,
            mascot: self.mascot,
            status: account.and_then(|id| shown.data.statuses.status_for(id)),
            checking: shown
                .probed
                .zip(account)
                .is_some_and(|(done, id)| !done.contains(id)),
            now: shown.data.now,
            elapsed,
        }
    }

    fn on_summary_key(&mut self, code: KeyCode, modifiers: KeyModifiers) -> Step {
        if modifiers.contains(KeyModifiers::CONTROL) {
            return if code == KeyCode::Char('c') {
                Step::Quit
            } else {
                Step::Stay
            };
        }
        let Some(ended) = &mut self.ended else {
            self.screen = Screen::Home;
            return Step::Stay;
        };
        // As on the accounts screens, `q` goes back.
        let code = if code == KeyCode::Char('q') {
            KeyCode::Esc
        } else {
            code
        };
        match ended.choice.handle_key(code, &ended.end) {
            None => Step::Stay,
            Some(SummaryAction::Home) => {
                self.screen = Screen::Home;
                Step::Stay
            }
            Some(SummaryAction::RunAgain) => {
                Step::Launch(Box::new((ended.end.asked.clone(), ended.request.clone())))
            }
            Some(SummaryAction::Accounts(account)) => {
                self.accounts.open(account);
                self.screen = Screen::Accounts;
                Step::Stay
            }
        }
    }

    /// What the event loop is asked for by the accounts screens.
    fn on_accounts_effect(&mut self, effect: AccountsEffect, accounts: &[AccountConfig]) -> Step {
        match effect {
            AccountsEffect::None => Step::Stay,
            AccountsEffect::Back => self.focus_tabs(),
            AccountsEffect::Quit => Step::Quit,
            AccountsEffect::Probe => {
                self.accounts.show_progress();
                Step::Probe
            }
            AccountsEffect::Login(account) => Step::Login(account),
            AccountsEffect::Run(id) => run_on(id, accounts),
            AccountsEffect::SetEnabled(account, enabled) => {
                Step::Manage(Manage::SetEnabled(account, enabled))
            }
            AccountsEffect::Edit(change) => Step::Manage(Manage::Edit(change)),
            AccountsEffect::MeasureProfile(account) => {
                Step::Manage(Manage::MeasureProfile(account))
            }
            AccountsEffect::Remove(removal) => Step::Manage(Manage::Remove(removal)),
            AccountsEffect::PreviewAdd(provider, id) => {
                Step::Manage(Manage::PreviewAdd(provider, id))
            }
            AccountsEffect::ReadImport => Step::Manage(Manage::ReadImport),
            AccountsEffect::Import(providers) => Step::Manage(Manage::Import(providers)),
            AccountsEffect::Add(addition) => Step::Add(Box::new(addition)),
            AccountsEffect::LoadTelemetry(account) => Step::LoadTelemetry(Some(account)),
            AccountsEffect::OpenTelemetry(account) => {
                self.screen = Screen::Telemetry;
                Step::LoadTelemetry(Some(account))
            }
        }
    }

    /// What the event loop is asked for by the home.
    fn on_home_effect(&mut self, effect: HomeEffect, shown: Shown<'_>) -> Step {
        match effect {
            HomeEffect::None => Step::Stay,
            HomeEffect::FocusTabs => self.focus_tabs(),
            HomeEffect::Quit => Step::Quit,
            HomeEffect::Probe => Step::Probe,
            HomeEffect::Add => {
                self.screen = Screen::Accounts;
                self.accounts.open(None);
                let effect = self.accounts.start_add();
                self.on_accounts_effect(effect, shown.data.accounts)
            }
            HomeEffect::Maintenance(start) => {
                self.screen = Screen::Maintenance;
                self.maintenance.open_at(start);
                Step::Manage(Manage::LoadMaintenance(start))
            }
            HomeEffect::Doctor => {
                self.screen = Screen::Doctor;
                self.doctor.open();
                Step::Manage(Manage::Check)
            }
            HomeEffect::Settings => {
                self.screen = Screen::Settings;
                self.settings.open();
                Step::Manage(Manage::ReadPreferences)
            }
            HomeEffect::Routing => {
                self.screen = Screen::Routing;
                self.routing.open();
                Step::Manage(Manage::ReadRouting)
            }
            HomeEffect::Import => {
                self.screen = Screen::Accounts;
                self.accounts.open(None);
                let effect = self.accounts.start_import();
                self.on_accounts_effect(effect, shown.data.accounts)
            }
            HomeEffect::Accounts(account) => {
                self.accounts.open(account.clone());
                self.screen = Screen::Accounts;
                if account.is_some() {
                    Step::LoadTelemetry(account)
                } else {
                    Step::Stay
                }
            }
            HomeEffect::Telemetry(account) => {
                self.screen = Screen::Telemetry;
                Step::LoadTelemetry(account)
            }
            HomeEffect::Run(target) => launch_of(&target),
            HomeEffect::RunOn(id) => run_on(id, shown.data.accounts),
            HomeEffect::Sessions(account) => {
                let provider = account
                    .as_ref()
                    .and_then(|id| shown.data.accounts.iter().find(|a| &a.id == id))
                    .map(|a| a.provider);
                let filter = SessionFilter {
                    provider,
                    account,
                    directory: Some(self.cwd.clone()),
                    limit_per_account: DEFAULT_SESSION_LIMIT,
                };
                let key = sessions_cache_key(&filter);
                let cached = self.sessions_cache.get(&key).cloned();
                self.sessions
                    .open_cached(self.cwd.clone(), filter, vec![], cached);
                self.screen = Screen::Sessions;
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
                self.open_options(start, shown);
                Step::Stay
            }
            HomeEffect::Login(account) => Step::Login(account),
        }
    }

    /// Leaves the open screen for the home.
    fn go_home(&mut self) -> Step {
        self.tab_focus = false;
        self.screen = Screen::Home;
        Step::Stay
    }

    /// Moves focus up to Level 1 (the top tab bar) without leaving the current screen.
    fn focus_tabs(&mut self) -> Step {
        self.tab_focus = true;
        Step::Stay
    }

    /// Active or parent top-level tab for the current screen.
    pub(in crate::tui::run) const fn active_tab(&self) -> MainTab {
        match self.screen {
            Screen::Home | Screen::Options | Screen::DryRun | Screen::Summary | Screen::Welcome => {
                MainTab::Home
            }
            Screen::Accounts => MainTab::Accounts,
            Screen::Sessions => MainTab::Sessions,
            Screen::Telemetry => MainTab::Usage,
            Screen::Settings | Screen::Routing | Screen::Maintenance => MainTab::Settings,
            Screen::Doctor => MainTab::Doctor,
        }
    }

    fn on_home_key(
        &mut self,
        code: KeyCode,
        modifiers: KeyModifiers,
        shown: Shown<'_>,
        elapsed: Duration,
    ) -> Step {
        let animate = self.mascot.motion.animates();
        let effect = self
            .home
            .handle_key(code, modifiers, shown.model, elapsed, animate);
        self.on_home_effect(effect, shown)
    }

    /// What the event loop is asked for by the routing screen.
    fn on_routing_effect(&mut self, effect: RoutingEffect) -> Step {
        match effect {
            RoutingEffect::None => Step::Stay,
            RoutingEffect::Back => self.go_home(),
            RoutingEffect::Quit => Step::Quit,
            RoutingEffect::Save(change) => Step::Manage(Manage::Route(change)),
        }
    }

    /// What the event loop is asked for by the settings.
    fn on_settings_effect(&mut self, effect: SettingsEffect) -> Step {
        match effect {
            SettingsEffect::None => Step::Stay,
            SettingsEffect::Back => self.focus_tabs(),
            SettingsEffect::Quit => Step::Quit,
            SettingsEffect::Save(change) => Step::Manage(Manage::Prefer(change)),
            SettingsEffect::CalibrateAutocompact(preset) => {
                Step::Manage(Manage::CalibrateAutocompact(preset))
            }
            SettingsEffect::OpenTelemetry => {
                self.tab_focus = false;
                self.screen = Screen::Telemetry;
                Step::LoadTelemetry(None)
            }
        }
    }

    /// What the event loop is asked for by the doctor.
    fn on_doctor_effect(&mut self, effect: DoctorEffect) -> Step {
        match effect {
            DoctorEffect::None => Step::Stay,
            DoctorEffect::Back => self.focus_tabs(),
            DoctorEffect::Quit => Step::Quit,
            DoctorEffect::Check => Step::Manage(Manage::Check),
        }
    }

    /// What the event loop is asked for by the maintenance screen.
    fn on_maintenance_effect(&mut self, effect: MaintenanceEffect) -> Step {
        match effect {
            MaintenanceEffect::None => Step::Stay,
            MaintenanceEffect::Back => self.go_home(),
            MaintenanceEffect::Quit => Step::Quit,
            MaintenanceEffect::Check => Step::Manage(Manage::SearchRelease),
            MaintenanceEffect::ReadPlan => Step::Manage(Manage::ReadUninstallPlan),
            MaintenanceEffect::Update(tag) => Step::Update(tag),
            MaintenanceEffect::UpdateProviders(provider) => Step::UpdateProviders(provider),
            MaintenanceEffect::ApplySetup(operation) => Step::Manage(Manage::ApplySetup(operation)),
        }
    }

    /// What the event loop is asked for by the setup.
    fn on_welcome_effect(effect: WelcomeEffect) -> Step {
        match effect {
            WelcomeEffect::None => Step::Stay,
            WelcomeEffect::Quit => Step::Quit,
            effect => Step::Manage(Manage::Welcome(effect)),
        }
    }

    /// Whether global `1`-`6` tab keys should switch screens right now.
    fn accepts_tab_digits(&self) -> bool {
        match self.screen {
            Screen::Welcome => false,
            Screen::Home => !self.home.captures_digits(),
            Screen::Accounts => !self.accounts.captures_digits(),
            Screen::Sessions => !self.sessions.captures_digits(),
            Screen::Telemetry => !self.telemetry.captures_digits(),
            Screen::Settings => !self.settings.captures_digits(),
            Screen::Doctor => !self.doctor.captures_digits(),
            Screen::Routing => !self.routing.captures_digits(),
            Screen::Maintenance => !self.maintenance.captures_digits(),
            Screen::Options => !self
                .options
                .as_ref()
                .is_some_and(OptionsState::captures_digits),
            Screen::DryRun | Screen::Summary => true,
        }
    }

    /// Switches directly to one of the six top-level tabs.
    fn open_tab(&mut self, tab: MainTab, keep_tab_focus: bool) -> Step {
        self.tab_focus = keep_tab_focus;
        match tab {
            MainTab::Home => {
                self.screen = Screen::Home;
                Step::Stay
            }
            MainTab::Accounts => {
                self.accounts.open(None);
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
                self.screen = Screen::Sessions;
                Step::LoadSessions
            }
            MainTab::Usage => {
                self.screen = Screen::Telemetry;
                Step::LoadTelemetry(None)
            }
            MainTab::Settings => {
                self.settings.open();
                self.screen = Screen::Settings;
                Step::Manage(Manage::ReadPreferences)
            }
            MainTab::Doctor => {
                self.doctor.open();
                self.screen = Screen::Doctor;
                Step::Manage(Manage::Check)
            }
        }
    }

    /// Handles a key while Level 1 (the top tab bar) has focus.
    fn on_tab_bar_key(
        &mut self,
        code: KeyCode,
        modifiers: KeyModifiers,
        shown: Shown<'_>,
        elapsed: Duration,
    ) -> Step {
        if modifiers.contains(KeyModifiers::CONTROL) {
            return if code == KeyCode::Char('c') {
                Step::Quit
            } else {
                Step::Stay
            };
        }
        match code {
            KeyCode::Char('q') => Step::Quit,
            KeyCode::Right | KeyCode::Char('l') => {
                self.open_tab(self.active_tab().step(true), true)
            }
            KeyCode::Left | KeyCode::Char('h') => {
                self.open_tab(self.active_tab().step(false), true)
            }
            KeyCode::Down | KeyCode::Char('j') | KeyCode::Enter | KeyCode::Tab => {
                self.tab_focus = false;
                Step::Stay
            }
            KeyCode::Char('/') => {
                self.tab_focus = false;
                self.screen = Screen::Home;
                self.home.open_palette();
                Step::Stay
            }
            KeyCode::Char('?') => {
                self.tab_focus = false;
                self.dispatch_screen_key(code, modifiers, shown, elapsed)
            }
            _ => Step::Stay,
        }
    }

    /// Gives one key to the open screen.
    pub(in crate::tui::run) fn on_key(
        &mut self,
        code: KeyCode,
        modifiers: KeyModifiers,
        shown: Shown<'_>,
        elapsed: Duration,
    ) -> Step {
        if modifiers.is_empty()
            && let KeyCode::Char(ch) = code
            && let Some(tab) = MainTab::from_digit(ch)
            && (self.tab_focus || self.accepts_tab_digits())
        {
            return self.open_tab(tab, false);
        }
        if self.tab_focus && self.screen != Screen::Welcome {
            return self.on_tab_bar_key(code, modifiers, shown, elapsed);
        }
        // Global `/` opens the command palette from any screen that does not own `/` itself.
        if modifiers.is_empty()
            && code == KeyCode::Char('/')
            && !matches!(
                self.screen,
                Screen::Welcome | Screen::Home | Screen::Sessions
            )
            && self.accepts_tab_digits()
        {
            self.screen = Screen::Home;
            self.home.open_palette();
            return Step::Stay;
        }
        self.dispatch_screen_key(code, modifiers, shown, elapsed)
    }

    fn dispatch_screen_key(
        &mut self,
        code: KeyCode,
        modifiers: KeyModifiers,
        shown: Shown<'_>,
        elapsed: Duration,
    ) -> Step {
        match self.screen {
            Screen::Home => self.on_home_key(code, modifiers, shown, elapsed),
            Screen::Accounts => {
                let effect = self.accounts.handle_key(code, modifiers, shown.data);
                self.on_accounts_effect(effect, shown.data.accounts)
            }
            Screen::Options | Screen::DryRun => self.on_options_key(code, modifiers, shown),
            Screen::Routing => {
                let effect = self.routing.handle_key(code, modifiers);
                self.on_routing_effect(effect)
            }
            Screen::Settings => {
                let effect = self.settings.handle_key(code, modifiers);
                self.on_settings_effect(effect)
            }
            Screen::Doctor => {
                let effect = self.doctor.handle_key(code, modifiers);
                self.on_doctor_effect(effect)
            }
            Screen::Maintenance => {
                let effect = self.maintenance.handle_key(code, modifiers);
                self.on_maintenance_effect(effect)
            }
            Screen::Sessions => match self.sessions.handle_key(code, modifiers) {
                SessionsEffect::None => Step::Stay,
                SessionsEffect::Back => self.focus_tabs(),
                SessionsEffect::Quit => Step::Quit,
                SessionsEffect::Reload => Step::LoadSessions,
                SessionsEffect::Launch(launch) => Step::Launch(launch),
            },
            Screen::Telemetry => match self.telemetry.handle_key(code, modifiers) {
                TelemetryEffect::None => Step::Stay,
                TelemetryEffect::Back => self.focus_tabs(),
                TelemetryEffect::Quit => Step::Quit,
                TelemetryEffect::Refresh => Step::LoadTelemetry(None),
            },
            Screen::Welcome => Self::on_welcome_effect(self.welcome.handle_key(code, modifiers)),
            Screen::Summary => self.on_summary_key(code, modifiers),
        }
    }
}
