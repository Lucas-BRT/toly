//! Generation-keyed non-blocking Settings/maintenance scans and serialized mutation jobs.

use crate::ops::autocompact::CalibrationBatchReport;
use crate::ops::providers::ProviderUpdateTarget;
use crate::ops::setup::{SetupOperation, SetupOutcome, SetupStatus};
use crate::ops::tools::{ToolChange, ToolsView};
use crate::tui::run::appearance::UiOptions;
use crate::tui::run::host::{CalibrationSave, Host, PreferenceSave, PreferencesScan};
use crate::tui::settings::{PreferenceChange, Preferences, SettingsState};
use std::collections::VecDeque;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, TryRecvError, channel};
use toly_core::AutocompactPreset;
use toly_mascot::Mascot;
use toly_store::AppConfig;

struct ScanJob<T> {
    generation: u64,
    cancelled: Arc<AtomicBool>,
    rx: Receiver<T>,
}

impl<T: Send + 'static> ScanJob<T> {
    fn spawn(generation: u64, work: impl FnOnce() -> T + Send + 'static) -> Self {
        let cancelled = Arc::new(AtomicBool::new(false));
        let worker_cancelled = Arc::clone(&cancelled);
        let (tx, rx) = channel();
        std::thread::spawn(move || {
            let value = work();
            if !worker_cancelled.load(Ordering::Relaxed) {
                let _ = tx.send(value);
            }
        });
        Self {
            generation,
            cancelled,
            rx,
        }
    }
}

/// Settings or maintenance mutation serialized behind an exclusive worker.
#[derive(Debug, Clone, PartialEq)]
pub(in crate::tui::run) enum SettingsMutation {
    Prefer(PreferenceChange),
    Calibrate(AutocompactPreset),
    Tool(ToolChange),
    Setup(SetupOperation),
}

enum MutationOutcome {
    Prefer {
        change: PreferenceChange,
        result: Result<PreferenceSave, String>,
    },
    Calibrate(Result<CalibrationSave, String>),
    Tool(Result<String, String>),
    Setup(Result<SetupOutcome, String>),
}

struct ActiveMutation {
    op: SettingsMutation,
    rx: Receiver<MutationOutcome>,
}

/// Side effects applied on the UI thread when a Settings mutation finishes.
pub(in crate::tui::run) struct SettingsEffects<'a> {
    pub(in crate::tui::run) settings: &'a mut SettingsState,
    pub(in crate::tui::run) theme: &'a mut crate::tui::theme::Theme,
    pub(in crate::tui::run) mascot: &'a mut Mascot,
    pub(in crate::tui::run) restyled: &'a mut Option<UiOptions>,
    pub(in crate::tui::run) redescribe: &'a mut bool,
    pub(in crate::tui::run) status: &'a mut String,
}

/// Tracks cached Settings/maintenance snapshots, generation-scoped scans, and serialized applies.
#[derive(Default)]
pub(in crate::tui::run) struct SettingsJobs {
    cached_prefs: Option<Preferences>,
    cached_tools: Option<ToolsView>,
    cached_providers: Option<Vec<ProviderUpdateTarget>>,
    cached_setup: Option<SetupStatus>,
    prefs_gen: u64,
    prefs_job: Option<ScanJob<Result<PreferencesScan, String>>>,
    tools_gen: u64,
    tools_job: Option<ScanJob<Result<ToolsView, String>>>,
    providers_gen: u64,
    providers_job: Option<ScanJob<Vec<ProviderUpdateTarget>>>,
    setup_gen: u64,
    setup_job: Option<ScanJob<Result<SetupStatus, String>>>,
    in_flight: Option<ActiveMutation>,
    queue: VecDeque<SettingsMutation>,
}

impl Drop for SettingsJobs {
    fn drop(&mut self) {
        self.cancel_reads();
    }
}

impl SettingsJobs {
    /// Whether any background scan or serialized Settings mutation is still running.
    pub(in crate::tui::run) fn has_pending(&self) -> bool {
        self.prefs_job.is_some()
            || self.tools_job.is_some()
            || self.providers_job.is_some()
            || self.setup_job.is_some()
            || self.in_flight.is_some()
            || !self.queue.is_empty()
    }

    /// Cancels all in-flight read scans and bumps every generation so late results are dropped.
    pub(in crate::tui::run) fn cancel_reads(&mut self) {
        self.prefs_gen = self.prefs_gen.wrapping_add(1);
        if let Some(job) = self.prefs_job.take() {
            job.cancelled.store(true, Ordering::Relaxed);
        }
        self.tools_gen = self.tools_gen.wrapping_add(1);
        if let Some(job) = self.tools_job.take() {
            job.cancelled.store(true, Ordering::Relaxed);
        }
        self.providers_gen = self.providers_gen.wrapping_add(1);
        if let Some(job) = self.providers_job.take() {
            job.cancelled.store(true, Ordering::Relaxed);
        }
        self.setup_gen = self.setup_gen.wrapping_add(1);
        if let Some(job) = self.setup_job.take() {
            job.cancelled.store(true, Ordering::Relaxed);
        }
    }

    /// Immediately populates cached Settings data and starts non-blocking background scans.
    pub(in crate::tui::run) fn start_all(
        &mut self,
        host: &mut impl Host,
        settings: &mut SettingsState,
    ) {
        if let Some(cached) = host
            .cached_preferences()
            .or_else(|| self.cached_prefs.clone())
        {
            self.cached_prefs = Some(cached.clone());
            settings.show(cached);
        }
        if let Some(tools) = &self.cached_tools {
            settings.set_tools(tools.clone());
        }
        if let Some(targets) = &self.cached_providers {
            settings.set_provider_targets(targets.clone());
        }
        if let Some(status) = &self.cached_setup {
            settings.set_setup_status(status.clone());
        }

        self.start_preferences(host, settings);
        self.start_tools(host, settings);
        self.start_provider_targets(host, settings);
        self.start_setup_status(host, settings);
    }

    pub(in crate::tui::run) fn start_preferences(
        &mut self,
        host: &mut impl Host,
        settings: &mut SettingsState,
    ) {
        self.prefs_gen = self.prefs_gen.wrapping_add(1);
        if let Some(prev) = self.prefs_job.take() {
            prev.cancelled.store(true, Ordering::Relaxed);
        }
        if let Some(job) = host.preferences_job() {
            let generation = self.prefs_gen;
            self.prefs_job = Some(ScanJob::spawn(generation, move || {
                job().map_err(|error| format!("{error:#}"))
            }));
            return;
        }
        match host.preferences() {
            Ok(prefs) => {
                self.cached_prefs = Some(prefs.clone());
                settings.show(prefs);
            }
            Err(error) => settings.set_notice(format!("Could not read the settings: {error:#}")),
        }
    }

    pub(in crate::tui::run) fn start_tools(
        &mut self,
        host: &impl Host,
        settings: &mut SettingsState,
    ) {
        self.tools_gen = self.tools_gen.wrapping_add(1);
        if let Some(prev) = self.tools_job.take() {
            prev.cancelled.store(true, Ordering::Relaxed);
        }
        if let Some(job) = host.tools_job() {
            let generation = self.tools_gen;
            self.tools_job = Some(ScanJob::spawn(generation, move || {
                job().map_err(|error| format!("{error:#}"))
            }));
            return;
        }
        match host.tools() {
            Ok(tools) => {
                self.cached_tools = Some(tools.clone());
                settings.set_tools(tools);
            }
            Err(error) => {
                settings.set_notice(format!("Could not read MCP servers and skills: {error:#}"));
            }
        }
    }

    pub(in crate::tui::run) fn start_provider_targets(
        &mut self,
        host: &impl Host,
        settings: &mut SettingsState,
    ) {
        self.providers_gen = self.providers_gen.wrapping_add(1);
        if let Some(prev) = self.providers_job.take() {
            prev.cancelled.store(true, Ordering::Relaxed);
        }
        if let Some(job) = host.provider_targets_job() {
            let generation = self.providers_gen;
            self.providers_job = Some(ScanJob::spawn(generation, job));
            return;
        }
        let targets = host.provider_update_targets();
        self.cached_providers = Some(targets.clone());
        settings.set_provider_targets(targets);
    }

    pub(in crate::tui::run) fn start_setup_status(
        &mut self,
        host: &impl Host,
        settings: &mut SettingsState,
    ) {
        self.setup_gen = self.setup_gen.wrapping_add(1);
        if let Some(prev) = self.setup_job.take() {
            prev.cancelled.store(true, Ordering::Relaxed);
        }
        if let Some(job) = host.setup_status_job() {
            let generation = self.setup_gen;
            self.setup_job = Some(ScanJob::spawn(generation, move || {
                job().map_err(|error| format!("{error:#}"))
            }));
            return;
        }
        if let Ok(status) = host.setup_status() {
            self.cached_setup = Some(status.clone());
            settings.set_setup_status(status);
        }
    }

    /// Waits for any in-flight or queued mutation to finish persisting before exit.
    pub(in crate::tui::run) fn flush_mutations(
        &mut self,
        host: &mut impl Host,
        effects: &mut SettingsEffects<'_>,
    ) {
        self.cancel_reads();
        while let Some(active) = self.in_flight.take() {
            if let Ok(outcome) = active.rx.recv() {
                match outcome {
                    MutationOutcome::Prefer { change, result } => {
                        self.finish_prefer(change, result, host, effects);
                    }
                    MutationOutcome::Calibrate(result) => {
                        self.finish_calibrate(result, host, effects);
                    }
                    MutationOutcome::Tool(result) => self.finish_tool(result, host, effects),
                    MutationOutcome::Setup(result) => self.finish_setup(result, host, effects),
                }
                self.cancel_reads();
            }
            if let Some(next) = self.queue.pop_front() {
                self.dispatch_mutation(next, host, effects);
            }
        }
    }

    /// Enqueues a Settings/maintenance mutation, rejecting duplicates and serializing execution.
    pub(in crate::tui::run) fn enqueue_mutation(
        &mut self,
        op: SettingsMutation,
        host: &mut impl Host,
        effects: &mut SettingsEffects<'_>,
    ) {
        if self.in_flight.as_ref().is_some_and(|job| job.op == op) || self.queue.contains(&op) {
            effects.settings.set_notice("Already applying that change.");
            return;
        }
        self.cancel_reads();
        if self.in_flight.is_some() {
            self.queue.push_back(op);
            return;
        }
        self.dispatch_mutation(op, host, effects);
    }

    fn dispatch_mutation(
        &mut self,
        op: SettingsMutation,
        host: &mut impl Host,
        effects: &mut SettingsEffects<'_>,
    ) {
        match op.clone() {
            SettingsMutation::Prefer(change) => {
                if let Some(job) = host.prefer_job(&change) {
                    self.spawn_mutation(op, move || MutationOutcome::Prefer {
                        change,
                        result: job().map_err(|error| format!("{error:#}")),
                    });
                } else {
                    let result = host
                        .set_preference(change.clone())
                        .map(|ui_options| (ui_options, None))
                        .map_err(|error| format!("{error:#}"));
                    self.finish_prefer(change, result, host, effects);
                }
            }
            SettingsMutation::Calibrate(preset) => {
                if let Some(job) = host.calibrate_job(preset) {
                    self.spawn_mutation(op, move || {
                        MutationOutcome::Calibrate(job().map_err(|error| format!("{error:#}")))
                    });
                } else {
                    let result = host
                        .calibrate_autocompact(preset)
                        .map(|outcome| (outcome, None, None))
                        .map_err(|error| format!("{error:#}"));
                    self.finish_calibrate(result, host, effects);
                }
            }
            SettingsMutation::Tool(change) => {
                if let Some(job) = host.tool_change_job(&change) {
                    self.spawn_mutation(op, move || {
                        MutationOutcome::Tool(job().map_err(|error| format!("{error:#}")))
                    });
                } else {
                    let result = host
                        .change_tool(&change)
                        .map_err(|error| format!("{error:#}"));
                    self.finish_tool(result, host, effects);
                }
            }
            SettingsMutation::Setup(operation) => {
                if let Some(job) = host.setup_apply_job(operation) {
                    self.spawn_mutation(op, move || {
                        MutationOutcome::Setup(job().map_err(|error| format!("{error:#}")))
                    });
                } else {
                    let result = host
                        .apply_setup(operation)
                        .map_err(|error| format!("{error:#}"));
                    self.finish_setup(result, host, effects);
                }
            }
        }
    }

    fn spawn_mutation(
        &mut self,
        op: SettingsMutation,
        work: impl FnOnce() -> MutationOutcome + Send + 'static,
    ) {
        let (tx, rx) = channel();
        std::thread::spawn(move || {
            let _ = tx.send(work());
        });
        self.in_flight = Some(ActiveMutation { op, rx });
    }

    /// Collects any completed read scans (dropping stale generations) and serialized mutations.
    pub(in crate::tui::run) fn poll(
        &mut self,
        host: &mut impl Host,
        effects: &mut SettingsEffects<'_>,
    ) {
        self.poll_reads(host, effects);
        self.poll_mutation(host, effects);
    }

    fn poll_reads(&mut self, host: &mut impl Host, effects: &mut SettingsEffects<'_>) {
        if let Some(job) = &self.prefs_job {
            match job.rx.try_recv() {
                Ok(result) => {
                    let gen_ok = job.generation == self.prefs_gen && self.in_flight.is_none();
                    self.prefs_job = None;
                    if gen_ok {
                        match result {
                            Ok((preferences, calibration_cache)) => {
                                if let Some(report) = calibration_cache {
                                    merge_calibration_only(host, report);
                                }
                                self.cached_prefs = Some(preferences.clone());
                                effects.settings.show(preferences);
                            }
                            Err(error) => effects
                                .settings
                                .set_notice(format!("Could not read the settings: {error}")),
                        }
                    }
                }
                Err(TryRecvError::Empty) => {}
                Err(TryRecvError::Disconnected) => self.prefs_job = None,
            }
        }

        if let Some(job) = &self.tools_job {
            match job.rx.try_recv() {
                Ok(result) => {
                    let gen_ok = job.generation == self.tools_gen && self.in_flight.is_none();
                    self.tools_job = None;
                    if gen_ok {
                        match result {
                            Ok(tools) => {
                                self.cached_tools = Some(tools.clone());
                                effects.settings.set_tools(tools);
                            }
                            Err(error) => effects.settings.set_notice(format!(
                                "Could not read MCP servers and skills: {error}"
                            )),
                        }
                    }
                }
                Err(TryRecvError::Empty) => {}
                Err(TryRecvError::Disconnected) => self.tools_job = None,
            }
        }

        if let Some(job) = &self.providers_job {
            match job.rx.try_recv() {
                Ok(targets) => {
                    let gen_ok = job.generation == self.providers_gen;
                    self.providers_job = None;
                    if gen_ok {
                        self.cached_providers = Some(targets.clone());
                        effects.settings.set_provider_targets(targets);
                    }
                }
                Err(TryRecvError::Empty) => {}
                Err(TryRecvError::Disconnected) => self.providers_job = None,
            }
        }

        if let Some(job) = &self.setup_job {
            match job.rx.try_recv() {
                Ok(result) => {
                    let gen_ok = job.generation == self.setup_gen && self.in_flight.is_none();
                    self.setup_job = None;
                    if gen_ok && let Ok(status) = result {
                        self.cached_setup = Some(status.clone());
                        effects.settings.set_setup_status(status);
                    }
                }
                Err(TryRecvError::Empty) => {}
                Err(TryRecvError::Disconnected) => self.setup_job = None,
            }
        }
    }

    fn poll_mutation(&mut self, host: &mut impl Host, effects: &mut SettingsEffects<'_>) {
        let Some(active) = &self.in_flight else {
            return;
        };
        let outcome = match active.rx.try_recv() {
            Ok(outcome) => outcome,
            Err(TryRecvError::Empty) => return,
            Err(TryRecvError::Disconnected) => {
                self.in_flight = None;
                effects
                    .settings
                    .set_notice("Background save ended unexpectedly.");
                if let Some(next) = self.queue.pop_front() {
                    self.dispatch_mutation(next, host, effects);
                }
                return;
            }
        };
        self.in_flight = None;
        match outcome {
            MutationOutcome::Prefer { change, result } => {
                self.finish_prefer(change, result, host, effects);
            }
            MutationOutcome::Calibrate(result) => self.finish_calibrate(result, host, effects),
            MutationOutcome::Tool(result) => self.finish_tool(result, host, effects),
            MutationOutcome::Setup(result) => self.finish_setup(result, host, effects),
        }
        if let Some(next) = self.queue.pop_front() {
            self.dispatch_mutation(next, host, effects);
        }
    }

    fn finish_prefer(
        &mut self,
        change: PreferenceChange,
        result: Result<PreferenceSave, String>,
        host: &mut impl Host,
        effects: &mut SettingsEffects<'_>,
    ) {
        match result {
            Ok((ui_options, config_opt)) => {
                if let Some(config) = config_opt {
                    self.apply_config_update(&config, None, effects.settings);
                    host.merge_saved_config(config, None);
                } else if let Some(cached) = &self.cached_prefs {
                    let mut updated = AppConfig::default();
                    let _ = (&change, &cached);
                    updated.autocompact = cached.autocompact.clone();
                    change.apply(&mut updated);
                    let mut next = cached.clone();
                    next.autocompact = updated.autocompact;
                    self.cached_prefs = Some(next.clone());
                    effects.settings.show(next);
                }
                *effects.theme = ui_options.theme;
                *effects.mascot = ui_options.mascot();
                *effects.restyled = Some(ui_options);
                *effects.redescribe = true;
                effects.settings.set_notice("Saved.");
                "Saved.".clone_into(effects.status);
            }
            Err(error) => {
                effects
                    .settings
                    .set_notice(format!("Could not save: {error}"));
            }
        }
        if self.queue.is_empty() {
            self.start_preferences(host, effects.settings);
        }
    }

    fn finish_calibrate(
        &mut self,
        result: Result<CalibrationSave, String>,
        host: &mut impl Host,
        effects: &mut SettingsEffects<'_>,
    ) {
        match result {
            Ok((outcome, report_opt, config_opt)) => {
                if let Some(config) = config_opt {
                    let report = report_opt.clone();
                    self.apply_config_update(&config, report.as_ref(), effects.settings);
                    host.merge_saved_config(config, report_opt);
                }
                let notice = format!(
                    "Calibrated ({}): {} adaptive, {} native, {} cleared.",
                    outcome.preset,
                    outcome.adaptive_models_applied,
                    outcome.native_models_kept,
                    outcome.stale_overrides_cleared
                );
                effects.status.clone_from(&notice);
                effects.settings.set_notice(notice);
            }
            Err(error) => {
                effects
                    .settings
                    .set_notice(format!("Calibration failed: {error}"));
            }
        }
        if self.queue.is_empty() {
            self.start_preferences(host, effects.settings);
        }
    }

    fn finish_tool(
        &mut self,
        result: Result<String, String>,
        host: &impl Host,
        effects: &mut SettingsEffects<'_>,
    ) {
        let notice = match result {
            Ok(summary) => summary,
            Err(error) => format!("Could not change it: {error}"),
        };
        effects.status.clone_from(&notice);
        effects.settings.set_notice(notice);
        if self.queue.is_empty() {
            self.start_tools(host, effects.settings);
        }
    }

    fn finish_setup(
        &mut self,
        result: Result<SetupOutcome, String>,
        host: &impl Host,
        effects: &mut SettingsEffects<'_>,
    ) {
        let notice = match result {
            Ok(outcome) => outcome.summary,
            Err(error) => format!("Setup failed: {error}"),
        };
        effects.status.clone_from(&notice);
        effects.settings.set_notice(notice);
        if self.queue.is_empty() {
            self.start_setup_status(host, effects.settings);
        }
    }

    fn apply_config_update(
        &mut self,
        config: &AppConfig,
        report: Option<&CalibrationBatchReport>,
        settings: &mut SettingsState,
    ) {
        let mut next = Preferences::of(config);
        if let Some(prev) = &self.cached_prefs {
            next = next
                .with_observed_models(prev.observed_models.clone())
                .with_calibration_reports(
                    report.map_or_else(|| prev.calibration_reports.clone(), |r| r.models.clone()),
                );
        } else if let Some(report) = report {
            next = next.with_calibration_reports(report.models.clone());
        }
        self.cached_prefs = Some(next.clone());
        settings.show(next);
    }
}

fn merge_calibration_only(host: &mut impl Host, report: CalibrationBatchReport) {
    host.merge_calibration_cache(report);
}
