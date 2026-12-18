//! The first run, updates and the check of the installation.

use crate::ops::setup::SetupOperation;
use crate::tui::launch::flow::take_back;
use crate::tui::run::Interface;
use crate::tui::run::host::Host;
use crate::tui::run::screen::Screen;
use crate::tui::terminal::TerminalGuard;
use crate::tui::welcome::WelcomeEffect;
use anyhow::Result;
use std::sync::mpsc::{TryRecvError, channel};
use toly_core::ProviderKind;

impl Interface {
    /// Does what a step of the first run asks for.
    pub(in crate::tui::run) fn set_up(&mut self, host: &mut impl Host, effect: WelcomeEffect) {
        match effect {
            WelcomeEffect::Import(providers) => {
                let before: std::collections::HashSet<_> =
                    host.accounts().iter().map(|a| a.id.clone()).collect();
                match host.import(providers) {
                    Ok(imported) => {
                        self.welcome.remember(imported);
                        self.finish_welcome(host);
                    }
                    Err(error) => {
                        let added = host
                            .accounts()
                            .iter()
                            .filter(|a| !before.contains(&a.id))
                            .map(|a| crate::ops::import::Imported {
                                id: a.id.clone(),
                                needs_login: true,
                            })
                            .collect();
                        self.welcome.remember(added);
                        self.welcome.scanning();
                        self.account_reads.start_welcome_import(host);
                        self.welcome
                            .set_notice(format!("Could not import remaining: {error:#}"));
                    }
                }
            }
            WelcomeEffect::Retry => {
                self.welcome.scanning();
                self.account_reads.start_welcome_import(host);
            }
            WelcomeEffect::Add => {
                if let Err(error) = host.finish_setup() {
                    self.welcome
                        .set_notice(format!("Could not finish setup: {error:#}"));
                    return;
                }
                self.visits
                    .reset_to_root(crate::tui::run::screen::Visit::new(Screen::Home, None));
                self.screen = Screen::Home;
                self.push_visit(None, Screen::Accounts, None);
                self.accounts.open(None);
                if let crate::tui::accounts::AccountsEffect::PreviewAdd(provider, id) =
                    self.accounts.start_add()
                {
                    self.account_reads.start_add_preview(host, provider, id);
                }
            }
            WelcomeEffect::Finish => self.finish_welcome(host),
            WelcomeEffect::None | WelcomeEffect::Quit => {}
        }
    }

    fn finish_welcome(&mut self, host: &mut impl Host) {
        if let Err(error) = host.finish_setup() {
            if !self.welcome.imported().is_empty() {
                self.welcome.scanning();
                self.account_reads.start_welcome_import(host);
            }
            self.welcome
                .set_notice(format!("Could not finish setup: {error:#}"));
            return;
        }
        if !self.welcome.imported().is_empty() {
            self.home.set_notice(crate::tui::run::screen::import_notice(
                self.welcome.imported(),
            ));
        }
        self.visits
            .reset_to_root(crate::tui::run::screen::Visit::new(Screen::Home, None));
        self.screen = Screen::Home;
    }

    pub(in crate::tui::run) fn search_release(&mut self, host: &impl Host) {
        if self.searching.is_some() {
            return;
        }
        let job = host.release_check_job();
        let (sender, receiver) = channel();
        std::thread::spawn(move || {
            // Nobody may be waiting for it anymore.
            let _ = sender.send(job().map_err(|error| format!("{error:#}")));
        });
        self.searching = Some(receiver);
    }

    /// Takes in the release search once it ends.
    pub(in crate::tui::run) fn receive_release(&mut self) {
        let Some(searching) = &self.searching else {
            return;
        };
        let found = match searching.try_recv() {
            Ok(found) => found,
            Err(TryRecvError::Empty) => return,
            Err(TryRecvError::Disconnected) => Err("the search stopped".to_owned()),
        };
        self.searching = None;
        if let Ok(check) = &found
            && check.is_newer
        {
            self.discovered_update = Some(check.latest.clone());
            self.status = format!("toly {} available", check.latest);
        }
        self.settings.set_release_result(found);
    }

    /// Updates toly on the shell screen. `true` when the interface has to close, because
    /// the program behind it was replaced.
    pub(in crate::tui::run) fn update(
        &mut self,
        guard: &mut TerminalGuard,
        host: &mut impl Host,
        tag: &str,
    ) -> Result<bool> {
        guard.release();
        let outcome = host.update(tag);
        if outcome.replaced {
            // What it printed stays on the shell screen, with what went wrong after it.
            if let Err(error) = outcome.result {
                crate::notice::tell(format_args!(
                    "toly was replaced, but the update did not finish: {error:#}"
                ));
            }
            return Ok(true);
        }
        take_back(guard)?;
        let notice = match outcome.result {
            Ok(()) => "Nothing was replaced.".to_owned(),
            Err(error) => format!("Could not update: {error:#}"),
        };
        self.settings.set_notice(notice);
        Ok(false)
    }

    pub(in crate::tui::run) fn apply_setup(
        &mut self,
        host: &mut impl Host,
        operation: SetupOperation,
    ) {
        let mut effects = crate::tui::run::preferences::settings_effects!(self);
        self.settings_jobs.enqueue_mutation(
            crate::tui::run::settings_jobs::SettingsMutation::Setup(operation),
            host,
            &mut effects,
        );
    }

    /// Runs native self-updaters for provider CLIs on the shell screen.
    pub(in crate::tui::run) fn update_providers(
        &mut self,
        guard: &mut TerminalGuard,
        host: &mut impl Host,
        provider: Option<ProviderKind>,
    ) -> Result<()> {
        guard.release();
        let result = host.update_providers(provider);
        take_back(guard)?;
        let notice = match result {
            Ok(summary) => summary.notice(),
            Err(error) => format!("Could not update provider CLIs: {error:#}"),
        };
        self.settings.set_notice(notice);
        self.settings_jobs
            .start_provider_targets(host, &mut self.settings);
        Ok(())
    }

    pub(in crate::tui::run) fn check(&mut self, host: &mut impl Host) {
        if self.doctor_job.is_some() {
            return;
        }
        let job = host.doctor_job();
        let (tx, rx) = channel();
        std::thread::spawn(move || {
            let _ = tx.send(job().map_err(|error| format!("{error:#}")));
        });
        self.doctor_job = Some(rx);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::doctor::CheckItem;
    use crate::ops::account::NewAccount;
    use crate::ops::autocompact::CalibrationApplyOutcome;
    use crate::ops::import::{ImportCandidate, Imported};
    use crate::run::agents::AgentRoute;
    use crate::run::decision::RunPlan;
    use crate::run::observer::RunObserver;
    use crate::run::routing::RunRequest;
    use crate::run::spawn::AgentExit;
    use crate::tui::accounts::{AddPreview, FolderSize};
    use crate::tui::maintenance::UpdateOutcome;
    use crate::tui::probe::ProbeJob;
    use crate::tui::routing::{RoutingChange, RoutingView};
    use crate::tui::run::appearance::UiOptions;
    use crate::tui::run::host::ReleaseCheckJob;
    use crate::tui::run::host::TelemetryJob;
    use crate::tui::settings::{PreferenceChange, Preferences};
    use anyhow::Result;
    use chrono::Utc;
    use std::path::Path;
    use std::sync::{Arc, Mutex};
    use toly_core::{
        AccountConfig, AccountId, AccountLabel, AccountTelemetrySummary, AutocompactPreset,
        ChainName, Priority, ProbeFailure,
    };
    use toly_store::RuntimeState;

    struct WelcomeHost {
        accounts: Vec<AccountConfig>,
        state_file: std::path::PathBuf,
        asked: Arc<Mutex<Vec<String>>>,
        done: std::path::PathBuf,
        result: Vec<Imported>,
        fail: bool,
    }
    impl Host for WelcomeHost {
        fn accounts(&self) -> &[AccountConfig] {
            &self.accounts
        }

        fn probe_job(&self, only: Option<&AccountId>) -> ProbeJob {
            let id = only
                .expect("the schedule probes one account at a time")
                .clone();
            self.asked.lock().expect("lock").push(id.to_string());
            let file = self.state_file.clone();
            Box::new(move |_, _| {
                RuntimeState::update_locked(&file, |state| {
                    let status = state.status_for_mut(&id);
                    status.last_probed_at = Some(Utc::now());
                    if id.as_str() == "down" {
                        status.set_probe_failure(ProbeFailure::other("offline"));
                    }
                })?;
                Ok(String::new())
            })
        }

        fn routes(&self, _: &RuntimeState) -> Vec<AgentRoute> {
            unimplemented!()
        }
        fn set_enabled(&mut self, _: &AccountId, _: bool) -> Result<()> {
            unimplemented!()
        }
        fn edit_account(
            &mut self,
            _: &AccountId,
            _: Option<&AccountId>,
            _: Option<AccountLabel>,
            _: Option<Priority>,
        ) -> Result<()> {
            unimplemented!()
        }
        fn profile_size(&self, _: &AccountId) -> Option<FolderSize> {
            unimplemented!()
        }
        fn remove_account(&mut self, _: &AccountId, _: bool) -> Result<()> {
            unimplemented!()
        }
        fn add_preview(&self, _: ProviderKind, _: Option<&AccountId>) -> AddPreview {
            AddPreview {
                default_id: "claude".parse().unwrap(),
                saved_login: false,
            }
        }
        fn add_account(&mut self, _: NewAccount) -> Result<AccountId> {
            unimplemented!()
        }
        fn import_candidates(&self) -> Vec<ImportCandidate> {
            Vec::new()
        }
        fn import(&mut self, _: Vec<ProviderKind>) -> Result<Vec<Imported>> {
            self.accounts.extend(self.result.iter().map(|item| {
                AccountConfig::new(
                    item.id.clone(),
                    ProviderKind::Claude,
                    "test".parse().unwrap(),
                )
            }));
            if self.fail {
                Err(anyhow::anyhow!("codex failed"))
            } else {
                Ok(self.result.clone())
            }
        }
        fn routing(&mut self, _: &RuntimeState) -> Result<RoutingView> {
            unimplemented!()
        }
        fn set_routing(&mut self, _: RoutingChange) -> Result<()> {
            unimplemented!()
        }
        fn describe_project(&self) -> (String, String, Vec<ChainName>) {
            unimplemented!()
        }
        fn preferences(&mut self) -> Result<Preferences> {
            Ok(Preferences::of(&toly_store::AppConfig::default()))
        }
        fn set_preference(&mut self, _: PreferenceChange) -> Result<UiOptions> {
            unimplemented!()
        }
        fn calibrate_autocompact(
            &mut self,
            _: AutocompactPreset,
        ) -> Result<CalibrationApplyOutcome> {
            unimplemented!()
        }
        fn finish_setup(&mut self) -> Result<()> {
            std::fs::write(&self.done, "done")?;
            Ok(())
        }
        fn release_check_job(&self) -> ReleaseCheckJob {
            unimplemented!()
        }
        fn update(&mut self, _: &str) -> UpdateOutcome {
            unimplemented!()
        }
        fn doctor(&mut self) -> Result<Vec<CheckItem>> {
            Ok(Vec::new())
        }
        fn profile_of(&self, _: &AccountConfig) -> String {
            unimplemented!()
        }
        fn plan(&self, _: &RunRequest, _: &RuntimeState) -> Result<RunPlan> {
            unimplemented!()
        }
        fn run_agent(&mut self, _: &RunRequest, _: &mut dyn RunObserver) -> Result<AgentExit> {
            unimplemented!()
        }
        fn login(&mut self, _: &AccountId) -> Result<()> {
            unimplemented!()
        }
        fn cwd(&self) -> &Path {
            Path::new(".")
        }
        fn sessions_job(
            &self,
            _: &RuntimeState,
            _: &crate::ops::sessions::SessionFilter,
        ) -> crate::tui::run::host::SessionsJob {
            Box::new(crate::ops::sessions::SessionScanReport::default)
        }
        fn telemetry_job(&self) -> TelemetryJob {
            let accounts = self.accounts.clone();
            Box::new(move || {
                let summaries = accounts
                    .into_iter()
                    .map(|acc| {
                        let mut sum = AccountTelemetrySummary::empty(acc.id, acc.provider);
                        sum.turns = 7;
                        sum
                    })
                    .collect();
                (summaries, toly_store::TelemetryStore::default())
            })
        }
    }

    fn fixture(dir: &Path) -> (Interface, WelcomeHost) {
        let mut options = UiOptions::resolve(&toly_store::AppConfig::default(), |_| None);
        options.first_run = true;
        let interface = Interface::new(options, dir.to_path_buf());
        let host = WelcomeHost {
            accounts: Vec::new(),
            state_file: dir.join("state.json"),
            asked: Arc::default(),
            done: dir.join("done"),
            result: vec![Imported {
                id: "claude-host".parse().unwrap(),
                needs_login: true,
            }],
            fail: false,
        };
        (interface, host)
    }
    #[test]
    fn first_safe_import_reaches_launch_in_one_enter() {
        let dir = tempfile::tempdir().unwrap();
        let (mut interface, mut host) = fixture(dir.path());
        interface.welcome.found(vec![ImportCandidate {
            provider: ProviderKind::Claude,
            id: "claude-host".parse().unwrap(),
            source: crate::ops::import::ImportSource::Files(1),
            replaces_login: false,
        }]);
        let effect = interface.welcome.handle_key(
            crossterm::event::KeyCode::Enter,
            crossterm::event::KeyModifiers::NONE,
        );
        interface.set_up(&mut host, effect);
        assert_eq!(interface.screen, Screen::Home);
        assert!(host.done.exists());
        assert!(interface.welcome.imported()[0].needs_login);
    }
    #[test]
    fn skip_marks_done_but_quit_does_not() {
        let dir = tempfile::tempdir().unwrap();
        let (mut interface, mut host) = fixture(dir.path());
        let quit = interface.welcome.handle_key(
            crossterm::event::KeyCode::Char('q'),
            crossterm::event::KeyModifiers::NONE,
        );
        assert_eq!(quit, WelcomeEffect::Quit);
        assert!(!host.done.exists());
        interface.set_up(&mut host, WelcomeEffect::Finish);
        assert!(host.done.exists());
    }
    #[test]
    fn empty_setup_can_add() {
        let dir = tempfile::tempdir().unwrap();
        let (mut interface, mut host) = fixture(dir.path());
        interface.welcome.found(Vec::new());
        let effect = interface.welcome.handle_key(
            crossterm::event::KeyCode::Enter,
            crossterm::event::KeyModifiers::NONE,
        );
        interface.set_up(&mut host, effect);
        assert_eq!(interface.screen, Screen::Accounts);
        assert!(host.done.exists());
    }
    #[test]
    fn partial_import_names_ids_and_next_login() {
        let dir = tempfile::tempdir().unwrap();
        let (mut interface, mut host) = fixture(dir.path());
        host.fail = true;
        interface.set_up(&mut host, WelcomeEffect::Import(vec![ProviderKind::Claude]));
        assert_eq!(interface.screen, Screen::Welcome);
        assert!(!host.done.exists());
        assert_eq!(interface.welcome.imported()[0].id.as_str(), "claude-host");
        interface.set_up(&mut host, WelcomeEffect::Finish);
        assert_eq!(interface.screen, Screen::Home);
        assert!(
            crate::tui::run::screen::import_notice(interface.welcome.imported())
                .contains("Log in: claude-host")
        );
    }
    #[test]
    fn welcome_does_not_write_privacy_or_mascot() {
        let dir = tempfile::tempdir().unwrap();
        let preference = dir.path().join("preferences");
        std::fs::write(&preference, "privacy=true; mascot=text").unwrap();
        let (mut interface, mut host) = fixture(dir.path());
        interface.set_up(&mut host, WelcomeEffect::Finish);
        assert_eq!(
            std::fs::read_to_string(preference).unwrap(),
            "privacy=true; mascot=text"
        );
    }
}
