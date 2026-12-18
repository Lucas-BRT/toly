//! What the interface asks of the application.

use crate::doctor::CheckItem;
use crate::ops::account::NewAccount;
use crate::ops::autocompact::{CalibrationApplyOutcome, CalibrationBatchReport};
use crate::ops::import::{ImportCandidate, Imported};
use crate::ops::providers::{ProviderUpdateSummary, ProviderUpdateTarget};
use crate::ops::release::ReleaseCheck;
use crate::ops::sessions::{SessionFilter, SessionScanReport};
use crate::ops::setup::{SetupOperation, SetupOutcome, SetupStatus};
use crate::ops::tools::{ToolChange, ToolsView};
use crate::run::agents::AgentRoute;
use crate::run::decision::RunPlan;
use crate::run::observer::RunObserver;
use crate::run::routing::RunRequest;
use crate::run::routing::measured::{MeasuredQuery, MeasuredReadings};
use crate::run::spawn::AgentExit;
use crate::tui::accounts::{AddPreview, FolderSize};
use crate::tui::maintenance::UpdateOutcome;
use crate::tui::probe::ProbeJob;
use crate::tui::routing::{RoutingChange, RoutingView};
use crate::tui::run::appearance::UiOptions;
use crate::tui::settings::{PreferenceChange, Preferences};
use anyhow::Result;
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use toly_core::{
    AccountConfig, AccountId, AccountLabel, AccountTelemetrySummary, AutocompactPreset, ChainName,
    Priority, ProviderKind,
};
use toly_store::RuntimeState;

/// What the interface asks of the program around it.
pub(crate) trait Host {
    /// The configured accounts.
    fn accounts(&self) -> &[AccountConfig];

    /// The agents of the project, the recommended one first, for a runtime state.
    fn routes(&self, state: &RuntimeState) -> Vec<AgentRoute>;

    /// Includes an account in routing or takes it out, saving the configuration.
    ///
    /// # Errors
    ///
    /// Returns an error if the configuration cannot be read or saved.
    fn set_enabled(&mut self, account: &AccountId, enabled: bool) -> Result<()>;

    /// Changes the identifier, label or priority of an account, saving the configuration
    /// (and moving its profile directory when renamed).
    ///
    /// # Errors
    ///
    /// Returns an error if the configuration cannot be read or saved, or if renaming is
    /// refused (for example due to a duplicate name or active session).
    fn edit_account(
        &mut self,
        account: &AccountId,
        new_id: Option<&AccountId>,
        label: Option<AccountLabel>,
        priority: Option<Priority>,
    ) -> Result<()>;

    /// What the profile folder of `account` holds; `None` for an unknown account.
    fn profile_size(&self, account: &AccountId) -> Option<FolderSize>;

    /// Background walk of the profile folder size of `account`.
    fn profile_size_job(
        &self,
        account: &AccountId,
    ) -> Box<dyn FnOnce() -> Option<FolderSize> + Send> {
        let size = self.profile_size(account);
        Box::new(move || size)
    }

    /// Removes an account, deleting its profile folder too with `purge`.
    ///
    /// # Errors
    ///
    /// Returns an error if it cannot be removed, such as while a session of it runs.
    fn remove_account(&mut self, account: &AccountId, purge: bool) -> Result<()>;

    /// What adding an account of `provider`, named `id` if it is given, would meet.
    fn add_preview(&self, provider: ProviderKind, id: Option<&AccountId>) -> AddPreview;

    /// Background check of what adding `(provider, id)` would meet.
    fn add_preview_job(
        &self,
        provider: ProviderKind,
        id: Option<&AccountId>,
    ) -> Box<dyn FnOnce() -> AddPreview + Send> {
        let preview = self.add_preview(provider, id);
        Box::new(move || preview)
    }

    /// Adds an account, without logging it in.
    ///
    /// # Errors
    ///
    /// Returns an error if the account cannot be added.
    fn add_account(&mut self, new: NewAccount) -> Result<AccountId>;

    /// The installed CLIs whose logins could be imported.
    fn import_candidates(&self) -> Vec<ImportCandidate>;

    /// Background scan of installed CLIs whose logins could be imported.
    fn import_candidates_job(&self) -> Box<dyn FnOnce() -> Vec<ImportCandidate> + Send> {
        let candidates = self.import_candidates();
        Box::new(move || candidates)
    }

    /// Imports the CLIs of `providers`, keeping their original logins.
    ///
    /// # Errors
    ///
    /// Returns an error if one cannot be imported; those before it stay imported.
    fn import(&mut self, providers: Vec<ProviderKind>) -> Result<Vec<Imported>>;

    /// The routing settings as they are on disk now.
    ///
    /// # Errors
    ///
    /// Returns an error if a configuration file cannot be read.
    fn routing(&mut self, state: &RuntimeState) -> Result<RoutingView>;

    /// Saves one routing setting.
    ///
    /// # Errors
    ///
    /// Returns an error if it cannot be saved, leaving the file as it was.
    fn set_routing(&mut self, change: RoutingChange) -> Result<()>;

    /// What [`Surroundings`] holds that follows the routing settings: the project
    /// line, the default policy and the names of the chains.
    fn describe_project(&self) -> (String, String, Vec<ChainName>);

    /// Global preferences already cached in memory, if any (returned immediately without scanning).
    fn cached_preferences(&self) -> Option<Preferences> {
        None
    }

    /// Background scan of global preferences, observed models, and calibration curves.
    fn preferences_job(&self) -> Option<PreferencesJob> {
        None
    }

    /// Background save of one preference change using atomic config locking.
    fn prefer_job(&self, _change: &PreferenceChange) -> Option<PreferJob> {
        None
    }

    /// Background autocompact calibration scan and atomic save.
    fn calibrate_job(&self, _preset: AutocompactPreset) -> Option<CalibrateJob> {
        None
    }

    /// Merges newly persisted config and optional calibration cache back without clobbering state.
    fn merge_saved_config(
        &mut self,
        _config: toly_store::AppConfig,
        _calibration: Option<CalibrationBatchReport>,
    ) {
    }

    /// Caches a read-only empirical calibration batch report back into the host without touching `App`.
    fn merge_calibration_cache(&mut self, _report: CalibrationBatchReport) {}

    /// The global preferences as they are on disk now.
    ///
    /// # Errors
    ///
    /// Returns an error if the configuration cannot be read.
    fn preferences(&mut self) -> Result<Preferences>;

    /// Saves one preference, and returns how the interface looks and behaves with it.
    ///
    /// # Errors
    ///
    /// Returns an error if the configuration cannot be saved.
    fn set_preference(&mut self, change: PreferenceChange) -> Result<UiOptions>;

    /// Scans telemetry and calibrates autocompact thresholds for `preset`, persisting `config.toml`.
    ///
    /// # Errors
    ///
    /// Returns an error if the calibrated configuration cannot be saved.
    fn calibrate_autocompact(
        &mut self,
        preset: AutocompactPreset,
    ) -> Result<CalibrationApplyOutcome>;

    /// Checks binaries, profiles and credential permissions, changing nothing.
    ///
    /// # Errors
    ///
    /// Returns an error if the configuration cannot be read.
    fn doctor(&mut self) -> Result<Vec<CheckItem>>;

    /// Background check of binaries, profiles, and credential permissions.
    fn doctor_job(&mut self) -> DoctorJob {
        let result = self.doctor();
        Box::new(move || result)
    }

    /// A search for the newest release, to be run away from the interface.
    fn release_check_job(&self) -> ReleaseCheckJob;

    /// Updates toly to the release `tag`, writing to the terminal as it is.
    fn update(&mut self, tag: &str) -> UpdateOutcome;

    /// Discovered installed provider CLIs and whether each has a built-in self-updater.
    fn provider_update_targets(&self) -> Vec<ProviderUpdateTarget> {
        Vec::new()
    }

    /// Non-blocking background discovery of installed provider CLI updaters.
    fn provider_targets_job(&self) -> Option<ProviderTargetsJob> {
        None
    }

    /// Runs native self-updaters for installed provider CLIs, writing to the terminal as it is.
    ///
    /// # Errors
    ///
    /// Returns an error if spawning a provider updater fails.
    fn update_providers(
        &mut self,
        provider: Option<ProviderKind>,
    ) -> Result<ProviderUpdateSummary> {
        let _ = provider;
        Ok(ProviderUpdateSummary::default())
    }

    /// MCP servers in your home's files and skills in toly's store, × the CLIs with an
    /// account.
    ///
    /// # Errors
    ///
    /// Returns an error if toly's skills cannot be read.
    fn tools(&self) -> Result<ToolsView> {
        Ok(ToolsView::default())
    }

    /// Non-blocking background scan of MCP servers and skills.
    fn tools_job(&self) -> Option<ToolsJob> {
        None
    }

    /// Carries out a change from the Tools settings and says what happened in one line.
    ///
    /// # Errors
    ///
    /// Returns an error if the change cannot be made.
    fn change_tool(&mut self, change: &ToolChange) -> Result<String> {
        let _ = change;
        Ok(String::new())
    }

    /// Non-blocking background execution of a Tools configuration change.
    fn tool_change_job(&self, _change: &ToolChange) -> Option<ToolChangeJob> {
        None
    }

    /// Inspects current background probe timer and shell integration status.
    ///
    /// # Errors
    ///
    /// Returns an error if configuration or unit directories cannot be inspected.
    fn setup_status(&self) -> Result<SetupStatus> {
        Ok(SetupStatus::default())
    }

    /// Non-blocking background inspection of timer and shell integration status.
    fn setup_status_job(&self) -> Option<SetupStatusJob> {
        None
    }

    /// Applies one background probe timer or shell integration setup step.
    ///
    /// # Errors
    ///
    /// Returns an error if writing unit files or shell startup files fails.
    fn apply_setup(&mut self, operation: SetupOperation) -> Result<SetupOutcome> {
        let _ = operation;
        Ok(SetupOutcome {
            lines: Vec::new(),
            summary: String::new(),
        })
    }

    /// Non-blocking background execution of a setup step.
    fn setup_apply_job(&self, _operation: SetupOperation) -> Option<SetupApplyJob> {
        None
    }

    /// Records that the setup of the first run is over.
    ///
    /// # Errors
    ///
    /// Returns an error if the configuration cannot be saved.
    fn finish_setup(&mut self) -> Result<()>;

    /// Where the profile of `account` is.
    fn profile_of(&self, account: &AccountConfig) -> String;

    /// What `request` would launch from `state`, without fetching or changing anything.
    ///
    /// # Errors
    ///
    /// Returns why it would launch nothing.
    fn plan(&self, request: &RunRequest, state: &RuntimeState) -> Result<RunPlan>;

    /// Builds a quota-measurement job without blocking the dashboard.
    fn measured_job(&self, _request: &RunRequest, _state: &RuntimeState) -> Option<MeasuredJob> {
        None
    }

    /// Runs a measured request, consuming its readings.
    fn run_measured(
        &mut self,
        _request: &RunRequest,
        _observer: &mut dyn RunObserver,
        _query: MeasuredQuery,
        _readings: MeasuredReadings,
    ) -> Result<AgentExit> {
        anyhow::bail!("measured launch is unavailable")
    }

    /// Runs the agent `request` asks for, in the terminal as it is.
    ///
    /// # Errors
    ///
    /// Returns an error if the run cannot be carried out.
    fn run_agent(
        &mut self,
        request: &RunRequest,
        observer: &mut dyn RunObserver,
    ) -> Result<AgentExit>;

    /// Logs `account` in, in the terminal as it is.
    ///
    /// # Errors
    ///
    /// Returns an error if the login does not succeed.
    fn login(&mut self, account: &AccountId) -> Result<()>;

    /// A probe of one account, or of all of them.
    fn probe_job(&self, only: Option<&AccountId>) -> ProbeJob;

    /// Working directory of the dashboard session.
    fn cwd(&self) -> &Path;

    /// Background scan of resumable sessions matching `filter`.
    fn sessions_job(&self, state: &RuntimeState, filter: &SessionFilter) -> SessionsJob;

    /// Background collection of all accounts' local telemetry summaries and persisted history.
    fn telemetry_job(&self) -> TelemetryJob {
        Box::new(|| (Vec::new(), toly_store::TelemetryStore::default()))
    }
}

/// A search for the newest release.
pub(crate) type ReleaseCheckJob = Box<dyn FnOnce() -> Result<ReleaseCheck> + Send>;

/// Worker for one request-scoped quota measurement.
pub(crate) type MeasuredJob = Box<
    dyn FnOnce(
            Arc<AtomicBool>,
            Box<dyn Fn(AccountId) + Send>,
        ) -> Result<(MeasuredQuery, MeasuredReadings, RunPlan), String>
        + Send,
>;

/// Background scan of resumable sessions.
pub(crate) type SessionsJob = Box<dyn FnOnce() -> SessionScanReport + Send>;

/// Background scan of local telemetry summaries and persisted history store.
pub(crate) type TelemetryJob =
    Box<dyn FnOnce() -> (Vec<AccountTelemetrySummary>, toly_store::TelemetryStore) + Send>;

/// Background run of doctor checks.
pub(crate) type DoctorJob = Box<dyn FnOnce() -> Result<Vec<CheckItem>> + Send>;

/// Result of a background preferences and calibration scan.
pub(crate) type PreferencesScan = (Preferences, Option<CalibrationBatchReport>);

/// Result of saving a preference change off the input thread.
pub(crate) type PreferenceSave = (UiOptions, Option<toly_store::AppConfig>);

/// Result of running and saving autocompact calibration off the input thread.
pub(crate) type CalibrationSave = (
    CalibrationApplyOutcome,
    Option<CalibrationBatchReport>,
    Option<toly_store::AppConfig>,
);

/// Background scan of global preferences and empirical calibration.
pub(crate) type PreferencesJob = Box<dyn FnOnce() -> Result<PreferencesScan> + Send>;
/// Background scan of MCP servers and skills.
pub(crate) type ToolsJob = Box<dyn FnOnce() -> Result<ToolsView> + Send>;
/// Background discovery of provider CLI updaters.
pub(crate) type ProviderTargetsJob = Box<dyn FnOnce() -> Vec<ProviderUpdateTarget> + Send>;
/// Background inspection of probe timer and shell wrappers.
pub(crate) type SetupStatusJob = Box<dyn FnOnce() -> Result<SetupStatus> + Send>;
/// Background atomic preference mutation.
pub(crate) type PreferJob = Box<dyn FnOnce() -> Result<PreferenceSave> + Send>;
/// Background autocompact calibration mutation.
pub(crate) type CalibrateJob = Box<dyn FnOnce() -> Result<CalibrationSave> + Send>;
/// Background Tools change execution.
pub(crate) type ToolChangeJob = Box<dyn FnOnce() -> Result<String> + Send>;
/// Background setup operation execution.
pub(crate) type SetupApplyJob = Box<dyn FnOnce() -> Result<SetupOutcome> + Send>;

/// What the interface shows around its screens. Only a change of routing settings
/// alters it while it is open.
#[derive(Clone)]
pub(crate) struct Surroundings<'a> {
    pub(crate) state_file: &'a Path,
    /// The line naming the project and its routing policy.
    pub(crate) project: String,
    /// The policy a run uses when it names none, and where it comes from.
    pub(crate) default_policy: String,
    /// The names of the fallback chains.
    pub(crate) chains: Vec<ChainName>,
    /// A newer release known from the last update check.
    pub(crate) update: Option<String>,
}
