//! The event loop of the dashboard.

mod account_reads;
mod accounts;
mod appearance;
mod draw;
mod feed;
mod host;
mod keys;
mod maintenance;
mod preferences;
mod preflight;
mod screen;
mod sessions;
mod settings_jobs;
#[cfg(test)]
mod tests;

pub(crate) use appearance::UiOptions;
pub(crate) use host::{DoctorJob, Host, ReleaseCheckJob, SessionsJob, Surroundings, TelemetryJob};

use crate::doctor::{CheckItem, CheckLevel};
use crate::ops::release::ReleaseCheck;
use crate::ops::sessions::{DEFAULT_SESSION_LIMIT, SessionFilter, SessionScanReport};
use crate::run::routing::measured::{MeasuredQuery, MeasuredReadings};
use crate::tui::accounts::{AccountsData, AccountsState};
use crate::tui::doctor::DoctorState;
use crate::tui::home::{HomeData, HomeModel, HomeState};
use crate::tui::launch::flow::Handoff;
use crate::tui::options::OptionsState;
use crate::tui::routing::RoutingState;
use crate::tui::run::feed::Feed;
use crate::tui::run::screen::{
    Ended, InputOwner, MenuOrigin, Preview, Screen, Shown, Step, VisitStack, is_quit, key_of,
};
use crate::tui::sessions::SessionsState;
use crate::tui::settings::SettingsState;
use crate::tui::telemetry::TelemetryState;
use crate::tui::terminal::TerminalGuard;
use crate::tui::theme::Theme;
use crate::tui::view::fits_minimum;
use crate::tui::welcome::WelcomeState;
use anyhow::Context;
use anyhow::Result;
use chrono::Utc;
use crossterm::event;
use std::collections::BTreeMap;
use std::sync::mpsc::{Receiver, TryRecvError};
use std::time::{Duration, Instant};
use toly_core::{AccountConfig, AccountId, AccountTelemetrySummary, ProviderKind};
use toly_mascot::Mascot;
use toly_store::{RuntimeState, TelemetryStore};

/// Cadence for background telemetry polling while viewing Telemetry or Account Details.
const TELEMETRY_POLL_INTERVAL: Duration = Duration::from_secs(3);

/// Key identifying a cached session scan by its active filter criteria.
pub(in crate::tui::run) type SessionsCacheKey = (
    Option<ProviderKind>,
    Option<AccountId>,
    Option<std::path::PathBuf>,
    usize,
);

/// Builds the in-memory cache key for a [`SessionFilter`].
pub(in crate::tui::run) fn sessions_cache_key(filter: &SessionFilter) -> SessionsCacheKey {
    (
        filter.provider,
        filter.account.clone(),
        filter.directory.clone(),
        filter.limit_per_account,
    )
}

type TelemetryPayload = (
    Option<AccountId>,
    Vec<AccountTelemetrySummary>,
    TelemetryStore,
);

/// The open screen and what each screen remembers.
struct Interface {
    screen: Screen,
    /// Single navigation stack recording each visit and its invoking subject.
    visits: VisitStack,
    /// Transient origin captured while `/` Menu (legacy palette) is open.
    menu_origin: Option<MenuOrigin>,
    /// Current terminal keyboard ownership (`Dashboard` or `Child`).
    input_owner: InputOwner,
    /// Legacy draw flag kept at `false` while F1/F2 migrate view callers; never activated by input.
    legacy_tab_focus: bool,
    theme: Theme,
    /// Progress or result of a probe.
    status: String,
    home: HomeState,
    routing: RoutingState,
    settings: SettingsState,
    doctor: DoctorState,
    doctor_job: Option<Receiver<Result<Vec<CheckItem>, String>>>,
    sessions: SessionsState,
    sessions_cache: BTreeMap<SessionsCacheKey, (SessionScanReport, Instant)>,
    sessions_job: Option<(SessionsCacheKey, Receiver<SessionScanReport>)>,
    telemetry: TelemetryState,
    telemetry_job: Option<Receiver<TelemetryPayload>>,
    telemetry_refreshed_at: Option<Instant>,
    account_telemetry: BTreeMap<AccountId, AccountTelemetrySummary>,
    cwd: std::path::PathBuf,
    welcome: WelcomeState,
    /// The release search that has not ended.
    searching: Option<Receiver<Result<ReleaseCheck, String>>>,
    /// Latest newer release tag discovered during the session (persisted across screen exits).
    discovered_update: Option<String>,
    /// A saved preference changed how the interface looks or behaves.
    restyled: Option<UiOptions>,
    /// The settings behind [`Surroundings`] changed.
    redescribe: bool,
    accounts: AccountsState,
    /// Stable mirror of the selected account ID in Accounts for visit/breadcrumb identity.
    accounts_selected: Option<AccountId>,
    /// The choices of the options screen, while it is open.
    options: Option<OptionsState>,
    /// Baseline request captured on entering Options to detect dirty unsaved drafts.
    options_baseline: Option<Result<crate::run::routing::RunRequest, String>>,
    mascot: Mascot,
    /// The last run, until the next one.
    ended: Option<Ended>,
    account_reads: account_reads::AccountReads,
    settings_jobs: settings_jobs::SettingsJobs,
    preflight: Option<(Handoff, preflight::Preflight<preflight::MeasuredResult>)>,
    measured_ready: Option<(Handoff, MeasuredQuery, MeasuredReadings)>,
    displayed_launch: Option<(crate::run::routing::RunRequest, AccountId)>,
    recheck: Option<Handoff>,
    recheck_reason: Option<String>,
}

impl Interface {
    fn new(options: UiOptions, cwd: std::path::PathBuf) -> Self {
        let mut accounts = AccountsState::default();
        accounts.set_show_telemetry(options.telemetry_panel);
        let screen = if options.first_run {
            Screen::Welcome
        } else {
            Screen::Home
        };
        Self {
            screen,
            visits: VisitStack::new(screen),
            menu_origin: None,
            input_owner: InputOwner::Dashboard,
            legacy_tab_focus: false,
            welcome: WelcomeState::start(),
            theme: options.theme,
            status: String::new(),
            home: HomeState::default(),
            accounts,
            accounts_selected: None,
            routing: RoutingState::default(),
            settings: SettingsState::default(),
            restyled: None,
            doctor: DoctorState::default(),
            doctor_job: None,
            sessions: SessionsState::default(),
            sessions_cache: BTreeMap::new(),
            sessions_job: None,
            telemetry: TelemetryState::default(),
            telemetry_job: None,
            telemetry_refreshed_at: None,
            account_telemetry: BTreeMap::new(),
            cwd,
            searching: None,
            discovered_update: None,
            redescribe: false,
            options: None,
            options_baseline: None,
            mascot: options.mascot(),
            ended: None,
            account_reads: account_reads::AccountReads::default(),
            settings_jobs: settings_jobs::SettingsJobs::default(),
            preflight: None,
            measured_ready: None,
            displayed_launch: None,
            recheck: None,
            recheck_reason: None,
        }
    }
    pub(in crate::tui::run) fn has_background_job(&self) -> bool {
        self.sessions_job.is_some()
            || self.telemetry_job.is_some()
            || self.doctor_job.is_some()
            || self.searching.is_some()
            || self.account_reads.has_pending()
            || self.settings_jobs.has_pending()
            || self.preflight.is_some()
    }

    fn start_sessions_job_with(
        &mut self,
        host: &impl Host,
        state: &RuntimeState,
        filter: &SessionFilter,
    ) {
        let key = sessions_cache_key(filter);
        let job = host.sessions_job(state, filter);
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let _ = tx.send(job());
        });
        self.sessions_job = Some((key, rx));
    }

    fn start_sessions_job(&mut self, host: &impl Host, state: &RuntimeState) {
        let filter = self.sessions.filter().clone();
        self.start_sessions_job_with(host, state, &filter);
    }

    /// Loads Usage telemetry asynchronously off the UI thread, keeping any cached view visible.
    fn load_telemetry(
        &mut self,
        host: &mut impl Host,
        runtime_state: &RuntimeState,
        focus: Option<&AccountId>,
    ) {
        if let Some(prefs) = host.cached_preferences() {
            self.telemetry.set_autocompact(prefs.autocompact);
        } else if host.preferences_job().is_none()
            && let Ok(prefs) = host.preferences()
        {
            self.telemetry.set_autocompact(prefs.autocompact);
        }
        self.telemetry.set_refreshing(true);
        self.start_telemetry_job(host, focus.cloned());
        if self.sessions_job.is_none() {
            self.start_sessions_job_with(host, runtime_state, &SessionFilter::for_directory(None));
        }
    }

    fn apply_telemetry_summaries(
        &mut self,
        summaries: Vec<AccountTelemetrySummary>,
        focus: Option<&AccountId>,
    ) {
        for item in &summaries {
            self.account_telemetry
                .insert(item.account_id.clone(), item.clone());
        }
        self.telemetry.set_summaries(summaries, focus);
    }

    fn start_telemetry_job(&mut self, host: &impl Host, focus: Option<AccountId>) {
        if self.telemetry_job.is_some() {
            return;
        }
        let job = host.telemetry_job();
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let (summaries, store) = job();
            let _ = tx.send((focus, summaries, store));
        });
        self.telemetry_job = Some(rx);
    }

    fn receive_telemetry(&mut self) -> bool {
        let Some(rx) = &self.telemetry_job else {
            return false;
        };
        match rx.try_recv() {
            Ok((focus, summaries, store)) => {
                self.telemetry.set_store(store);
                self.apply_telemetry_summaries(summaries, focus.as_ref());
                let now = Instant::now();
                self.telemetry.mark_updated(now);
                self.telemetry_refreshed_at = Some(now);
                self.telemetry_job = None;
                true
            }
            Err(TryRecvError::Empty) => false,
            Err(TryRecvError::Disconnected) => {
                self.telemetry.set_refreshing(false);
                self.telemetry_job = None;
                false
            }
        }
    }

    fn receive_doctor(&mut self) {
        let Some(rx) = &self.doctor_job else {
            return;
        };
        match rx.try_recv() {
            Ok(Ok(findings)) => {
                self.doctor.show(findings);
                self.doctor_job = None;
            }
            Ok(Err(error)) => {
                self.doctor.show(vec![CheckItem {
                    level: CheckLevel::Error,
                    subject: "config".to_owned(),
                    message: format!("The checks could not run: {error}"),
                    advice: None,
                }]);
                self.doctor_job = None;
            }
            Err(TryRecvError::Empty) => {}
            Err(TryRecvError::Disconnected) => {
                self.doctor_job = None;
            }
        }
    }

    fn maybe_refresh_telemetry(&mut self, host: &impl Host) {
        let active = self.screen == Screen::Telemetry
            || (self.screen == Screen::Accounts && self.accounts.shows_telemetry_panel());
        if !active || self.telemetry_job.is_some() {
            return;
        }
        if self
            .telemetry_refreshed_at
            .is_none_or(|ts| ts.elapsed() >= TELEMETRY_POLL_INTERVAL)
        {
            self.start_telemetry_job(host, None);
        }
    }

    fn poll_background(&mut self, host: &mut impl Host) {
        self.receive_release();
        self.receive_sessions();
        self.receive_doctor();
        let _ = self.receive_telemetry();
        self.maybe_refresh_telemetry(host);
        self.account_reads
            .poll(self.screen, &mut self.welcome, &mut self.accounts);
        self.poll_settings_jobs(host);
    }

    fn receive_sessions(&mut self) {
        let Some((key, rx)) = &self.sessions_job else {
            return;
        };
        match rx.try_recv() {
            Ok(report) => {
                let key = key.clone();
                let now = Instant::now();
                self.telemetry.set_session_states(&report.sessions);
                self.sessions_cache
                    .insert(key.clone(), (report.clone(), now));
                if key == sessions_cache_key(self.sessions.filter()) {
                    self.sessions.set_report(report);
                }
                self.sessions_job = None;
                keys::home::sync_recent_sessions(self);
            }
            Err(TryRecvError::Empty) => {}
            Err(TryRecvError::Disconnected) => {
                self.sessions
                    .fail_loading("Session scan ended unexpectedly. Press r to retry.");
                self.sessions_job = None;
            }
        }
    }
}

fn init_interface(
    host: &impl Host,
    runtime_state: &RuntimeState,
    options: UiOptions,
    initial_sessions: Option<InitialSessions>,
) -> Interface {
    let cwd = host.cwd().to_path_buf();
    let mut interface = Interface::new(options, cwd.clone());
    if interface.screen == Screen::Welcome {
        // The first step scans installed logins off the input thread.
        interface.account_reads.start_welcome_import(host);
    }
    if let Some(initial) = initial_sessions {
        interface.screen = Screen::Sessions;
        interface
            .visits
            .jump_from_root(crate::tui::run::screen::Visit::new(Screen::Sessions, None));
        interface
            .sessions
            .open_with(cwd, initial.filter, initial.extra_args);
        interface.start_sessions_job(host, runtime_state);
    } else {
        // Launch lists recent sessions for this folder, so scan them at startup.
        let filter = SessionFilter {
            provider: None,
            account: None,
            directory: Some(interface.cwd.clone()),
            limit_per_account: DEFAULT_SESSION_LIMIT,
        };
        interface.start_sessions_job_with(host, runtime_state, &filter);
    }
    interface
}

/// Initial filter and trailing args when opening directly on the sessions browser.
pub(crate) struct InitialSessions {
    pub(crate) filter: SessionFilter,
    pub(crate) extra_args: Vec<String>,
}

/// Runs the interactive interface, optionally starting on the sessions browser.
///
/// # Errors
///
/// Returns an error if terminal initialization, drawing, or event polling fails.
pub(crate) fn run_with_sessions(
    host: &mut impl Host,
    surroundings: &Surroundings<'_>,
    runtime_state: &mut RuntimeState,
    options: UiOptions,
    initial_sessions: Option<InitialSessions>,
) -> Result<()> {
    let mut guard = TerminalGuard::enter(options.mouse)?;
    let mut interface = init_interface(host, runtime_state, options, initial_sessions);
    let opened = Instant::now();
    let mut feed = Feed::new(surroundings.state_file, options.refresh);
    let mut surroundings = surroundings.clone();

    loop {
        if crate::run::session::INTERRUPTS.pending() {
            break;
        }
        interface.poll_background(host);
        interface.receive_preflight();
        interface.restyle(&mut guard, &mut feed)?;
        interface.describe(host, &mut surroundings);
        feed.sync(runtime_state, &mut interface.status);
        let now = Utc::now();
        let elapsed = opened.elapsed();
        feed.refresh(host, runtime_state, now);
        if let Some(probe) = &feed.pending {
            interface.show_probe(probe, now);
        }
        let routes = host.routes(runtime_state);
        let probed = feed.pending.as_ref().map(|probe| &probe.done);
        let data = AccountsData {
            accounts: host.accounts(),
            statuses: &runtime_state.statuses,
            now,
        };
        let model = HomeModel::new(HomeData {
            accounts: data.accounts,
            statuses: data.statuses,
            routes: &routes,
            probed,
            update: surroundings.update.as_deref(),
            now,
        });
        interface.home.clamp(&model, elapsed);
        let profile = |account: &AccountConfig| host.profile_of(account);
        let preview = interface
            .options
            .as_ref()
            .filter(|_| interface.screen == Screen::Options)
            .map(|options| Preview::new(options, host, runtime_state));
        let shown = Shown {
            surroundings: &surroundings,
            routes: &routes,
            preview: preview.as_ref(),
            model: &model,
            data,
            probed,
            profile: &profile,
        };
        let (area, wait) = interface.draw(&mut guard.terminal, shown, elapsed)?;
        interface.displayed_launch = interface.displayed_decision(shown, elapsed);

        if !event::poll(wait).context("failed to poll terminal events")? {
            continue;
        }
        let Some((code, modifiers)) =
            key_of(&event::read().context("failed to read terminal event")?)
        else {
            continue;
        };
        // Nothing but quitting may act on a screen the user cannot see.
        if !fits_minimum(area) {
            if is_quit(code, modifiers) {
                break;
            }
            continue;
        }
        if interface.preflight.is_some()
            || interface.measured_ready.is_some()
            || interface.recheck.is_some()
        {
            if interface.preflight_key(
                code,
                modifiers,
                &mut guard,
                host,
                &mut feed,
                runtime_state,
            )? == Some(true)
            {
                break;
            }
            continue;
        }
        let step = interface.on_key(code, modifiers, shown, opened.elapsed());
        if interface.dispatch_step(&mut guard, host, &mut feed, runtime_state, step)? {
            break;
        }
    }

    interface.account_reads.cancel_all();
    interface.flush_settings_mutations(host);
    Ok(())
}

impl Interface {
    fn dispatch_step(
        &mut self,
        guard: &mut TerminalGuard,
        host: &mut impl Host,
        feed: &mut Feed,
        runtime_state: &mut RuntimeState,
        step: Step,
    ) -> Result<bool> {
        match step {
            Step::Stay => {}
            Step::Quit => return Ok(true),
            Step::LoadSessions => self.start_sessions_job(host, runtime_state),
            Step::LoadTelemetry(focus) => {
                self.load_telemetry(host, runtime_state, focus.as_ref());
            }
            Step::Update(tag) => return self.update(guard, host, &tag),
            Step::UpdateProviders(provider) => {
                self.update_providers(guard, host, provider)?;
            }
            Step::Launch(launch) => {
                let (asked, request) = *launch;
                let handoff = Handoff::planned(host, runtime_state, asked, request);
                if handoff.request.require_quota {
                    if let Some(job) = host.measured_job(&handoff.request, runtime_state) {
                        self.preflight = Some((handoff, preflight::Preflight::start(job)));
                    } else {
                        "Quota check is unavailable".clone_into(&mut self.status);
                    }
                } else {
                    let changed = self
                        .displayed_launch
                        .as_ref()
                        .is_some_and(|(request, owner)| {
                            request == &handoff.request && handoff.account.as_ref() != Some(owner)
                        });
                    if changed {
                        self.recheck_reason = host
                            .plan(&handoff.request, runtime_state)
                            .ok()
                            .map(|plan| plan.decision.selection.reason.to_string());
                        self.recheck = Some(handoff);
                    } else {
                        self.launch_checked(guard, host, feed, runtime_state, handoff)?;
                    }
                }
            }
            Step::Login(account) => {
                self.sign_in(guard, host, feed, runtime_state, &account)?;
            }
            Step::Probe => {
                if feed.probe(host, None, runtime_state) {
                    "Probing all accounts...".clone_into(&mut self.status);
                }
            }
            Step::Manage(change) => self.manage(host, runtime_state, change),
            Step::Add(addition) => {
                self.add_checked(guard, host, feed, runtime_state, *addition)?;
            }
        }
        Ok(false)
    }

    fn add_checked(
        &mut self,
        guard: &mut TerminalGuard,
        host: &mut impl Host,
        feed: &mut Feed,
        runtime_state: &mut RuntimeState,
        addition: crate::tui::accounts::Addition,
    ) -> Result<()> {
        if let Err(why) = self.account_reads.can_dispatch_add(&addition.account) {
            self.accounts.set_notice(why);
            return Ok(());
        }
        self.add(guard, host, feed, runtime_state, addition)
    }
}
