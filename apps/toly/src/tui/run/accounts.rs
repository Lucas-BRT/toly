//! Carrying out what the account screens ask.

use crate::tui::accounts::{AccountChange, Removal};
use crate::tui::run::Interface;
use crate::tui::run::host::Host;
use crate::tui::run::screen::{Manage, import_notice};
use toly_core::{AccountId, ProviderKind};
use toly_store::RuntimeState;

impl Interface {
    pub(in crate::tui::run) fn manage(
        &mut self,
        host: &mut impl Host,
        state: &mut RuntimeState,
        change: Manage,
    ) {
        match change {
            Manage::Welcome(effect) => self.set_up(host, effect),
            Manage::Check => self.check(host),
            Manage::ApplySetup(operation) => self.apply_setup(host, operation),
            Manage::SearchRelease => self.search_release(host),
            Manage::ReadPreferences => self.read_preferences(host),
            Manage::Prefer(change) => self.prefer(host, change),
            Manage::Tool(change) => self.change_tool(host, &change),
            Manage::CalibrateAutocompact(preset) => self.calibrate_autocompact(host, preset),
            Manage::ReadRouting => self.read_routing(host, state),
            Manage::Route(change) => self.route(host, state, &change),
            Manage::SetEnabled(account, enabled) => self.set_enabled(host, &account, enabled),
            Manage::Edit(change) => self.edit(host, state, change),
            Manage::MeasureProfile(account) => {
                self.account_reads.start_profile_size(host, account);
            }
            Manage::Remove(removal) => self.remove(host, &removal),
            Manage::PreviewAdd(provider, id) => {
                self.account_reads.start_add_preview(host, provider, id);
            }
            Manage::ReadImport => self.account_reads.start_accounts_import(host),
            Manage::Import(providers) => self.import(host, providers),
        }
    }

    fn import(&mut self, host: &mut impl Host, providers: Vec<ProviderKind>) {
        let before: std::collections::HashSet<AccountId> = host
            .accounts()
            .iter()
            .map(|account| account.id.clone())
            .collect();
        self.accounts.set_notice(match host.import(providers) {
            Ok(imported) => import_notice(&imported),
            Err(error) => {
                let added: Vec<&str> = host
                    .accounts()
                    .iter()
                    .filter(|account| !before.contains(&account.id))
                    .map(|account| account.id.as_str())
                    .collect();
                if added.is_empty() {
                    format!("Could not import: {error:#}")
                } else {
                    format!(
                        "Imported {}; could not import remaining: {error:#}",
                        added.join(", ")
                    )
                }
            }
        });
    }

    fn set_enabled(&mut self, host: &mut impl Host, account: &AccountId, enabled: bool) {
        self.accounts
            .set_notice(match host.set_enabled(account, enabled) {
                Ok(()) if enabled => format!("Enabled account '{account}'"),
                Ok(()) => format!("Disabled account '{account}'"),
                Err(error) => format!("Could not save: {error:#}"),
            });
    }

    fn remove(&mut self, host: &mut impl Host, removal: &Removal) {
        let account = &removal.account;
        let result = host.remove_account(account, removal.purge);
        // Keep the removal prompt open if host refused (e.g. active session); clear once gone.
        if result.is_ok() || !host.accounts().iter().any(|known| &known.id == account) {
            self.accounts.removed();
        }
        self.accounts.set_notice(match result {
            Ok(()) if removal.purge => {
                format!("Removed account '{account}' and deleted its profile folder")
            }
            Ok(()) => format!("Removed account '{account}', its profile folder is kept"),
            Err(error) => format!("Could not remove: {error:#}"),
        });
    }

    fn edit(&mut self, host: &mut impl Host, state: &mut RuntimeState, change: AccountChange) {
        let account = change.account;
        let new_id = change.new_id;
        let result = host.edit_account(&account, new_id.as_ref(), change.label, change.priority);
        match result {
            Ok(()) => {
                self.accounts.edited(&account, new_id.as_ref());
                if let Some(new_id) = new_id {
                    state.rename_account(&account, &new_id);
                    if let Some(mut summary) = self.account_telemetry.remove(&account) {
                        summary.account_id = new_id.clone();
                        self.account_telemetry.insert(new_id.clone(), summary);
                    }
                    self.sessions_cache.clear();
                    self.accounts
                        .set_notice(format!("Renamed account '{account}' to '{new_id}'"));
                } else {
                    self.accounts
                        .set_notice(format!("Updated account '{account}'"));
                }
            }
            Err(error) => {
                self.accounts
                    .set_notice(format!("Could not save: {error:#}"));
            }
        }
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
    use crate::tui::accounts::{AccountsData, AddPreview, FolderSize};
    use crate::tui::maintenance::UpdateOutcome;
    use crate::tui::probe::ProbeJob;
    use crate::tui::routing::{RoutingChange, RoutingView};
    use crate::tui::run::UiOptions;
    use crate::tui::run::host::{ReleaseCheckJob, SessionsJob};
    use crate::tui::run::screen::Step;
    use crate::tui::settings::{PreferenceChange, Preferences};
    use crate::tui::testing::fixtures::IsolatedTestPaths;
    use anyhow::{Result, bail};
    use chrono::Utc;
    use crossterm::event::{KeyCode, KeyModifiers};
    use std::path::Path;
    use toly_core::{
        AccountConfig, AccountLabel, AutocompactPreset, ChainName, Priority, ProviderKind,
    };
    use toly_store::AppConfig;

    struct RefusingHost {
        accounts: Vec<AccountConfig>,
        cwd: std::path::PathBuf,
    }

    impl Host for RefusingHost {
        fn accounts(&self) -> &[AccountConfig] {
            &self.accounts
        }
        fn routes(&self, _: &RuntimeState) -> Vec<AgentRoute> {
            Vec::new()
        }
        fn set_enabled(&mut self, _: &AccountId, _: bool) -> Result<()> {
            Ok(())
        }
        fn edit_account(
            &mut self,
            id: &AccountId,
            new_id: Option<&AccountId>,
            _: Option<AccountLabel>,
            _: Option<Priority>,
        ) -> Result<()> {
            if new_id.is_some() {
                bail!("1 active session on {id}; close them before renaming it");
            }
            Ok(())
        }
        fn profile_size(&self, _: &AccountId) -> Option<FolderSize> {
            None
        }
        fn remove_account(&mut self, id: &AccountId, _: bool) -> Result<()> {
            bail!("1 active session on {id}; close them before removing it");
        }
        fn add_preview(&self, provider: ProviderKind, _: Option<&AccountId>) -> AddPreview {
            AddPreview {
                default_id: provider.as_str().parse().expect("id"),
                saved_login: false,
            }
        }
        fn add_account(&mut self, _: NewAccount) -> Result<AccountId> {
            unreachable!()
        }
        fn import_candidates(&self) -> Vec<ImportCandidate> {
            Vec::new()
        }
        fn import(&mut self, providers: Vec<ProviderKind>) -> Result<Vec<Imported>> {
            if providers.len() > 1 {
                let first: AccountId = format!("{}-host", providers[0]).parse().expect("id");
                self.accounts.push(AccountConfig::new(
                    first.clone(),
                    providers[0],
                    first.as_str().parse().expect("label"),
                ));
                bail!("failed to import {}", providers[1]);
            }
            Ok(Vec::new())
        }
        fn routing(&mut self, _: &RuntimeState) -> Result<RoutingView> {
            unreachable!()
        }
        fn set_routing(&mut self, _: RoutingChange) -> Result<()> {
            unreachable!()
        }
        fn describe_project(&self) -> (String, String, Vec<ChainName>) {
            ("~/demo".to_owned(), "most-quota".to_owned(), Vec::new())
        }
        fn preferences(&mut self) -> Result<Preferences> {
            Ok(Preferences::of(&AppConfig::default()))
        }
        fn set_preference(&mut self, _: PreferenceChange) -> Result<UiOptions> {
            unreachable!()
        }
        fn calibrate_autocompact(
            &mut self,
            _: AutocompactPreset,
        ) -> Result<CalibrationApplyOutcome> {
            unreachable!()
        }
        fn finish_setup(&mut self) -> Result<()> {
            Ok(())
        }
        fn release_check_job(&self) -> ReleaseCheckJob {
            Box::new(|| unreachable!())
        }
        fn update(&mut self, _: &str) -> UpdateOutcome {
            unreachable!()
        }
        fn doctor(&mut self) -> Result<Vec<CheckItem>> {
            Ok(Vec::new())
        }
        fn profile_of(&self, account: &AccountConfig) -> String {
            format!("~/.local/share/toly/profiles/{}", account.id)
        }
        fn plan(&self, _: &RunRequest, _: &RuntimeState) -> Result<RunPlan> {
            unreachable!()
        }
        fn run_agent(&mut self, _: &RunRequest, _: &mut dyn RunObserver) -> Result<AgentExit> {
            unreachable!()
        }
        fn login(&mut self, _: &AccountId) -> Result<()> {
            unreachable!()
        }
        fn cwd(&self) -> &Path {
            &self.cwd
        }
        fn sessions_job(
            &self,
            _: &RuntimeState,
            _: &crate::ops::sessions::SessionFilter,
        ) -> SessionsJob {
            unreachable!()
        }
        fn probe_job(&self, _: Option<&AccountId>) -> ProbeJob {
            unreachable!()
        }
    }

    fn dispatch_account_key(
        iface: &mut Interface,
        accounts: &[AccountConfig],
        statuses: &[toly_core::AccountStatus],
        state_file: &Path,
        code: KeyCode,
    ) -> Step {
        use crate::tui::home::{HomeData, HomeModel};
        use crate::tui::run::Surroundings;
        use crate::tui::run::screen::Shown;
        use std::time::Duration;

        let now = Utc::now();
        let model = HomeModel::new(HomeData {
            accounts,
            statuses,
            routes: &[],
            probed: None,
            update: None,
            now,
        });
        let surroundings = Surroundings {
            state_file,
            project: "~/demo".to_owned(),
            default_policy: "most-quota".to_owned(),
            chains: Vec::new(),
            update: None,
        };
        let profile = |acc: &AccountConfig| format!("~/.local/share/toly/profiles/{}", acc.id);
        let shown = Shown {
            model: &model,
            routes: &[],
            data: AccountsData {
                accounts,
                statuses,
                now,
            },
            probed: None,
            profile: &profile,
            surroundings: &surroundings,
            preview: None,
        };
        iface.on_key(code, KeyModifiers::NONE, shown, Duration::ZERO)
    }

    #[test]
    fn live_session_refusal_preserves_form() {
        use crate::tui::run::screen::Screen;

        let paths = IsolatedTestPaths::new();
        let account = AccountConfig::new(
            "claude-work".parse().expect("id"),
            ProviderKind::Claude,
            "Work".parse().expect("label"),
        );
        let mut host = RefusingHost {
            accounts: vec![account.clone()],
            cwd: paths.home().to_path_buf(),
        };
        let mut runtime = RuntimeState::default();
        let cfg = AppConfig {
            accounts: host.accounts.clone(),
            ..AppConfig::default()
        };
        let options = UiOptions::resolve(&cfg, |k| paths.env_map().get(k).cloned());
        let mut iface = Interface::new(options, paths.home().to_path_buf());
        iface.screen = Screen::Accounts;
        iface.visits.sync_screen(Screen::Accounts);
        iface.accounts.open(Some(account.id.clone()));

        let accounts_snap = host.accounts.clone();
        let statuses_snap = runtime.statuses.clone();
        let state_file = paths.xdg_config_home().join("state.json");

        // Edit rename refused by active session -> Edit form and typed draft stay open.
        dispatch_account_key(
            &mut iface,
            &accounts_snap,
            &statuses_snap,
            &state_file,
            KeyCode::Char('e'),
        );
        for ch in "-renamed".chars() {
            dispatch_account_key(
                &mut iface,
                &accounts_snap,
                &statuses_snap,
                &state_file,
                KeyCode::Char(ch),
            );
        }
        let Step::Manage(change) = dispatch_account_key(
            &mut iface,
            &accounts_snap,
            &statuses_snap,
            &state_file,
            KeyCode::Enter,
        ) else {
            panic!("expected Manage::Edit");
        };
        iface.manage(&mut host, &mut runtime, change);
        assert!(iface.accounts.is_text_edit());
        assert!(
            iface
                .accounts
                .notice()
                .is_some_and(|n| n.contains("active session"))
        );
        dispatch_account_key(
            &mut iface,
            &accounts_snap,
            &statuses_snap,
            &state_file,
            KeyCode::Esc,
        );
        assert!(!iface.accounts.is_text_edit());

        // Remove refused by active session -> Remove form stays open.
        dispatch_account_key(
            &mut iface,
            &accounts_snap,
            &statuses_snap,
            &state_file,
            KeyCode::Char('x'),
        );
        dispatch_account_key(
            &mut iface,
            &accounts_snap,
            &statuses_snap,
            &state_file,
            KeyCode::Down,
        );
        let Step::Manage(rm_change) = dispatch_account_key(
            &mut iface,
            &accounts_snap,
            &statuses_snap,
            &state_file,
            KeyCode::Enter,
        ) else {
            panic!("expected Manage::Remove");
        };
        iface.manage(&mut host, &mut runtime, rm_change);
        assert!(iface.accounts.captures_digits());
        assert!(
            iface
                .accounts
                .notice()
                .is_some_and(|n| n.contains("active session"))
        );
    }
}
