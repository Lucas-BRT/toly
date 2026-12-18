//! The settings screen: the global preferences, one tab for each subject.

#[cfg(test)]
mod tests;
mod view;

use crate::ops::autocompact::{
    CalibrationApplyOutcome, CalibrationBatchReport, apply_calibration_to_config,
};
use crate::ops::providers::ProviderUpdateTarget;
use crate::ops::release::ReleaseCheck;
use crate::ops::setup::{SetupOperation, SetupStatus, TIMER_INTERVAL_PRESETS};
use crate::ops::tools::{ToolCell, ToolChange, ToolKind, ToolsView};
use crate::tui::view::TextInput;
use crossterm::event::{KeyCode, KeyModifiers};
use std::cell::Cell;
use std::collections::BTreeMap;
use toly_core::{
    AccountId, AutocompactMode, AutocompactPreset, CalibrationConfidence, ModelCalibrationReport,
    ModelProfileOverride, ModelTelemetryProfile, ProviderKind, SelectionPolicy,
    default_model_profile,
};
use toly_store::{
    AnimationSetting, AppConfig, AutocompactSettings, CalibrationInterval, CalibrationType,
    MascotSetting, ObservedModelStats, RefreshInterval, RefreshSettings, StatuslineColor,
    StatuslineDirection, StatuslineSettings, StatuslineStyle, StatuslineTelemetryDetail,
    StatuslineTelemetryStyle, TelemetryMetric, ThemeSetting, UpdateChannel,
};

pub(super) use view::SettingsFrame;

/// Built-in `<provider>/<model>` presets offered in the autocompact model editor.
const MODEL_PRESETS: [&str; 5] = [
    "claude/claude-opus-5-5",
    "claude/claude-sonnet-5-5",
    "claude/claude-haiku-5-5",
    "codex/gpt-5.3-codex",
    "agy/gemini-4-hydrogen-medium",
];
/// Seconds in a minute, the unit the refresh intervals are offered in.
const MINUTE: u64 = 60;
/// The refresh intervals offered, in minutes. Zero stops the refresh of a provider.
const INTERVAL_MINUTES: [u32; 7] = [1, 2, 5, 10, 15, 30, 60];
/// The providers whose quota is refreshed.
const REFRESHED: [ProviderKind; 5] = [
    ProviderKind::Agy,
    ProviderKind::Claude,
    ProviderKind::Codex,
    ProviderKind::Copilot,
    ProviderKind::Opencode,
];
/// The providers with a status line integration.
const STATUSLINE_PROVIDERS: [ProviderKind; 5] = [
    ProviderKind::Agy,
    ProviderKind::Claude,
    ProviderKind::Codex,
    ProviderKind::Copilot,
    ProviderKind::Opencode,
];

/// The settings as they stand.
#[derive(Debug, Clone, PartialEq)]
#[allow(clippy::struct_excessive_bools)]
pub(crate) struct Preferences {
    pub(crate) default_policy: SelectionPolicy,
    pub(crate) autocompact: AutocompactSettings,
    pub(crate) telemetry_panel: bool,
    pub(crate) animations: AnimationSetting,
    pub(crate) theme: ThemeSetting,
    pub(crate) mascot: MascotSetting,
    pub(crate) mouse: bool,
    pub(crate) refresh: RefreshSettings,
    pub(crate) statusline: StatuslineSettings,
    pub(crate) update_check: bool,
    pub(crate) config_sync: bool,
    pub(crate) update_channel: UpdateChannel,
    pub(crate) telemetry_share: bool,
    /// Real-world per-`<provider>/<model>` observations loaded from `telemetry.json`.
    pub(crate) observed_models: BTreeMap<String, ObservedModelStats>,
    /// Empirical per-`<provider>/<model>` calibration reports for the active preset.
    pub(crate) calibration_reports: Vec<ModelCalibrationReport>,
    /// Accounts shown for per-account autocompact overrides.
    pub(crate) autocompact_accounts: Vec<AccountId>,
    /// Accounts that still share as before the present default.
    pub(crate) older_accounts: usize,
}

impl Preferences {
    pub(crate) fn of(config: &AppConfig) -> Self {
        let mut autocompact_accounts: Vec<AccountId> = config
            .accounts
            .iter()
            .map(|account| account.id.clone())
            .collect();
        for id in config.autocompact.accounts.keys() {
            if !autocompact_accounts.contains(id) {
                autocompact_accounts.push(id.clone());
            }
        }
        Self {
            default_policy: config.default_policy,
            autocompact: config.autocompact.clone(),
            telemetry_panel: config.telemetry_panel,
            animations: config.animations,
            theme: config.theme,
            mascot: config.mascot,
            mouse: config.mouse,
            refresh: config.refresh,
            statusline: config.effective_statusline(),
            update_check: config.update_check,
            config_sync: config.config_sync,
            update_channel: config.update_channel,
            telemetry_share: config.telemetry_share,
            observed_models: BTreeMap::new(),
            calibration_reports: Vec::new(),
            autocompact_accounts,
            older_accounts: config
                .accounts
                .iter()
                .filter(|account| account.sharing.is_legacy())
                .count(),
        }
    }

    pub(crate) fn with_observed_models(
        mut self,
        observed_models: BTreeMap<String, ObservedModelStats>,
    ) -> Self {
        self.observed_models = observed_models;
        self
    }

    pub(crate) fn with_calibration_reports(
        mut self,
        calibration_reports: Vec<ModelCalibrationReport>,
    ) -> Self {
        self.calibration_reports = calibration_reports;
        self
    }

    /// Simulates applying calibration to a copy of the current autocompact config, without saving.
    pub(super) fn preview_calibration(&self) -> CalibrationConsequences {
        let batch = CalibrationBatchReport {
            preset: self.autocompact.preset,
            scanned_accounts: self.autocompact_accounts.len(),
            scanned_sessions: self
                .calibration_reports
                .iter()
                .map(|r| r.metrics.clean_sessions)
                .sum(),
            quota_samples_loaded: self
                .calibration_reports
                .iter()
                .map(|r| r.metrics.quota_burn_samples)
                .sum(),
            models: self.calibration_reports.clone(),
        };
        let mut simulated = AppConfig {
            autocompact: self.autocompact.clone(),
            ..AppConfig::default()
        };
        let outcome = apply_calibration_to_config(&mut simulated, &batch);
        let rows = self
            .calibration_reports
            .iter()
            .map(|report| {
                let before = self.autocompact.models.get(&report.model_key);
                let after = simulated.autocompact.models.get(&report.model_key);
                let preserved_manual = before.is_some_and(|m| !m.auto_calibrated);
                let summary = if preserved_manual {
                    "manual override preserved (unchanged)".to_owned()
                } else if let Some(after_ovr) = after
                    && (after_ovr.warm_trigger_tokens.is_some()
                        || after_ovr.cold_trigger_tokens.is_some())
                {
                    let before_mode = before
                        .and_then(|m| m.mode)
                        .map_or_else(|| "inherit".to_owned(), |m| m.to_string());
                    let after_mode = after_ovr
                        .mode
                        .map_or_else(|| "inherit".to_owned(), |m| m.to_string());
                    let warm = after_ovr
                        .warm_trigger_tokens
                        .map_or_else(|| "-".to_owned(), |t| format!("{}k", t / 1_000));
                    let cold = after_ovr
                        .cold_trigger_tokens
                        .map_or_else(|| "-".to_owned(), |t| format!("{}k", t / 1_000));
                    format!("{before_mode} -> {after_mode} (warm {warm} / cold {cold})")
                } else if before.is_some_and(|m| {
                    m.warm_trigger_tokens.is_some()
                        || m.cold_trigger_tokens.is_some()
                        || m.mode.is_some()
                }) {
                    "clear stale auto-triggers -> inherit".to_owned()
                } else {
                    "keep native (no override added)".to_owned()
                };
                let conf = match report.confidence {
                    CalibrationConfidence::High => "high",
                    CalibrationConfidence::Medium => "medium",
                    CalibrationConfidence::Low => "low",
                };
                let est_save = if report.replay.replayed_sessions > 0 {
                    format!("est. {:+.0}%", report.replay.savings_pct)
                } else {
                    "no replay".to_owned()
                };
                let impact = format!(
                    "{conf} conf, {} turns, {est_save}",
                    report.metrics.clean_turns
                );
                CalibrationChangeRow {
                    model_key: report.model_key.clone(),
                    summary,
                    impact,
                    preserved_manual,
                }
            })
            .collect();
        CalibrationConsequences { outcome, rows }
    }
}

/// Unsaved consequences of running auto-calibration with the active preset.
#[derive(Debug, Clone)]
pub(super) struct CalibrationConsequences {
    pub(super) outcome: CalibrationApplyOutcome,
    pub(super) rows: Vec<CalibrationChangeRow>,
}

/// One model's before/after summary in the calibration preview modal.
#[derive(Debug, Clone)]
pub(super) struct CalibrationChangeRow {
    pub(super) model_key: String,
    pub(super) summary: String,
    pub(super) impact: String,
    pub(super) preserved_manual: bool,
}

/// One setting to save.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum PreferenceChange {
    DefaultPolicy(SelectionPolicy),
    Autocompact(AutocompactMode),
    AutocompactPreset(AutocompactPreset),
    AutocompactCalibrationType(CalibrationType),
    AutocompactCalibrationInterval(CalibrationInterval),
    AutocompactHideDefer(bool),
    AutocompactProvider(ProviderKind, Option<AutocompactMode>),
    AutocompactAccount(AccountId, Option<AutocompactMode>),
    AutocompactTtl(u64),
    AutocompactWarmMargin(u64),
    AutocompactColdMargin(u64),
    AutocompactHorizon(u64),
    ModelMode(String, Option<AutocompactMode>),
    ModelContextWindow(String, Option<u64>),
    ModelCliff(String, Option<u64>),
    ModelLongContextInputMult(String, Option<f64>),
    ModelLongContextOutputMult(String, Option<f64>),
    ModelTtl(String, Option<u64>),
    ModelMinCache(String, Option<u64>),
    ModelReadWeight(String, Option<f64>),
    ModelWriteWeight(String, Option<f64>),
    ModelOutputWeight(String, Option<f64>),
    ModelInputUsd(String, Option<f64>),
    ModelOutputUsd(String, Option<f64>),
    ModelWarmMargin(String, Option<f64>),
    ModelColdMargin(String, Option<f64>),
    ModelHorizon(String, Option<u64>),
    ModelReset(String),
    TelemetryPanel(bool),
    Animations(AnimationSetting),
    Theme(ThemeSetting),
    Mascot(MascotSetting),
    Mouse(bool),
    AutoRefresh(bool),
    /// How often a provider is read again.
    Interval(ProviderKind, RefreshInterval),
    StatuslineBridge(bool),
    StatuslineDirection(StatuslineDirection),
    StatuslineStyle(StatuslineStyle),
    StatuslineColor(StatuslineColor),
    StatuslineShowReset(bool),
    StatuslineTelemetry(bool),
    StatuslineTelemetryDetail(StatuslineTelemetryDetail),
    StatuslineTelemetryStyle(StatuslineTelemetryStyle),
    StatuslineCompactDiagnostics(bool),
    StatuslineCompactSavings(bool),
    StatuslineCompactBreakEven(bool),
    StatuslineMetricEnabled(TelemetryMetric, Option<bool>),
    StatuslineMetricStyle(TelemetryMetric, StatuslineTelemetryStyle),
    StatuslineProvider(ProviderKind, bool),
    UpdateCheck(bool),
    ConfigSync(bool),
    UpdateChannel(UpdateChannel),
    TelemetryShare(bool),
}

impl PreferenceChange {
    #[allow(clippy::too_many_lines)]
    pub(crate) fn apply(self, config: &mut AppConfig) {
        match self {
            Self::DefaultPolicy(policy) => config.default_policy = policy,
            Self::Autocompact(mode) => config.autocompact.mode = mode,
            Self::AutocompactPreset(preset) => config.autocompact.preset = preset,
            Self::AutocompactCalibrationType(kind) => {
                config.autocompact.calibration_type = kind;
            }
            Self::AutocompactCalibrationInterval(interval) => {
                config.autocompact.calibration_interval = interval;
            }
            Self::AutocompactHideDefer(enabled) => config.autocompact.hide_defer_advice = enabled,
            Self::AutocompactProvider(provider, mode) => match mode {
                Some(value) => {
                    config.autocompact.providers.insert(provider, value);
                }
                None => {
                    config.autocompact.providers.remove(&provider);
                }
            },
            Self::AutocompactAccount(account, mode) => match mode {
                Some(value) => {
                    config.autocompact.accounts.insert(account, value);
                }
                None => {
                    config.autocompact.accounts.remove(&account);
                }
            },
            Self::AutocompactTtl(secs) => config.autocompact.provider_ttl_secs = secs,
            Self::AutocompactWarmMargin(units) => config.autocompact.warm_min_savings_eq = units,
            Self::AutocompactColdMargin(units) => config.autocompact.cold_min_savings_eq = units,
            Self::AutocompactHorizon(turns) => config.autocompact.payback_turns = turns,
            Self::ModelMode(key, val) => update_model_override(config, &key, |o| {
                o.mode = val;
            }),
            Self::ModelContextWindow(key, val) => update_model_override(config, &key, |o| {
                o.context_window = val;
            }),
            Self::ModelCliff(key, val) => update_model_override(config, &key, |o| {
                o.long_context_cliff = val;
            }),
            Self::ModelLongContextInputMult(key, val) => update_model_override(config, &key, |o| {
                o.long_context_input_mult = val;
            }),
            Self::ModelLongContextOutputMult(key, val) => {
                update_model_override(config, &key, |o| {
                    o.long_context_output_mult = val;
                });
            }
            Self::ModelTtl(key, val) => update_model_override(config, &key, |o| {
                o.cache_ttl_secs = val;
            }),
            Self::ModelMinCache(key, val) => update_model_override(config, &key, |o| {
                o.min_cache_tokens = val;
            }),
            Self::ModelReadWeight(key, val) => update_model_override(config, &key, |o| {
                o.read_weight = val;
            }),
            Self::ModelWriteWeight(key, val) => update_model_override(config, &key, |o| {
                o.write_weight = val;
            }),
            Self::ModelOutputWeight(key, val) => update_model_override(config, &key, |o| {
                o.output_weight = val;
            }),
            Self::ModelInputUsd(key, val) => update_model_override(config, &key, |o| {
                o.input_usd_per_mtok = val;
            }),
            Self::ModelOutputUsd(key, val) => update_model_override(config, &key, |o| {
                o.output_usd_per_mtok = val;
            }),
            Self::ModelWarmMargin(key, val) => update_model_override(config, &key, |o| {
                o.warm_min_savings_eq = val;
            }),
            Self::ModelColdMargin(key, val) => update_model_override(config, &key, |o| {
                o.cold_min_savings_eq = val;
            }),
            Self::ModelHorizon(key, val) => update_model_override(config, &key, |o| {
                o.payback_turns = val;
            }),
            Self::ModelReset(key) => {
                config.autocompact.models.remove(&key);
            }
            Self::TelemetryPanel(show) => config.telemetry_panel = show,
            Self::Animations(animations) => config.animations = animations,
            Self::Theme(theme) => config.theme = theme,
            Self::Mascot(mascot) => config.mascot = mascot,
            Self::Mouse(mouse) => config.mouse = mouse,
            Self::AutoRefresh(enabled) => config.refresh.enabled = enabled,
            Self::Interval(provider, interval) => config.refresh.choose(provider, interval),
            Self::StatuslineBridge(bridge) => config.set_statusline_enabled(bridge),
            Self::StatuslineDirection(direction) => config.statusline.direction = direction,
            Self::StatuslineStyle(style) => config.statusline.style = style,
            Self::StatuslineColor(color) => config.statusline.color = color,
            Self::StatuslineShowReset(show) => config.statusline.show_reset = show,
            Self::StatuslineTelemetry(show) => config.statusline.show_telemetry = show,
            Self::StatuslineTelemetryDetail(detail) => config.statusline.telemetry_detail = detail,
            Self::StatuslineTelemetryStyle(style) => config.statusline.telemetry_style = style,
            Self::StatuslineCompactDiagnostics(show) => {
                config.statusline.show_compact_diagnostics = show;
            }
            Self::StatuslineCompactSavings(show) => config.statusline.show_compact_savings = show,
            Self::StatuslineCompactBreakEven(show) => {
                config.statusline.show_compact_break_even = show;
            }
            Self::StatuslineMetricEnabled(metric, enabled) => {
                config.statusline.telemetry_metrics.get_mut(metric).enabled = enabled;
            }
            Self::StatuslineMetricStyle(metric, style) => {
                config.statusline.telemetry_metrics.get_mut(metric).style = style;
            }
            Self::StatuslineProvider(provider, enabled) => {
                config.statusline.providers.set(provider, enabled);
            }
            Self::UpdateCheck(check) => config.update_check = check,
            Self::ConfigSync(sync) => config.config_sync = sync,
            Self::UpdateChannel(channel) => config.update_channel = channel,
            Self::TelemetryShare(share) => config.telemetry_share = share,
        }
    }
}

fn update_model_override(
    config: &mut AppConfig,
    key: &str,
    mutate: impl FnOnce(&mut ModelProfileOverride),
) {
    let entry = config.autocompact.models.entry(key.to_owned()).or_default();
    mutate(entry);
    entry.auto_calibrated = false;
    if entry.is_empty() {
        config.autocompact.models.remove(key);
    }
}

/// An interval as the screen writes it.
fn interval_label(interval: RefreshInterval) -> String {
    match interval.as_secs() {
        0 => "off".to_owned(),
        seconds if seconds.is_multiple_of(MINUTE) => format!("every {} min", seconds / MINUTE),
        seconds => format!("every {seconds} s"),
    }
}

const fn on_or_off(value: bool) -> &'static str {
    if value { "on" } else { "off" }
}

/// Default timer preset index (`15 min`) used by Background timer installation.
const DEFAULT_TIMER_PRESET_IDX: usize = 2;

/// Release check status displayed inside Settings -> Updates.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(super) enum ReleaseStatus {
    #[default]
    Idle,
    Checking,
    UpToDate,
    Available(String),
    Failed(String),
}

/// Maintenance status hydrated into Settings (Updates and Background categories).
#[derive(Debug, Clone)]
pub(super) struct MaintenanceInfo {
    pub(super) release: ReleaseStatus,
    pub(super) providers: Vec<ProviderUpdateTarget>,
    pub(super) setup: Option<SetupStatus>,
    /// Index into [`TIMER_INTERVAL_PRESETS`] for background probe timer installation.
    pub(super) timer_preset_idx: usize,
}

impl Default for MaintenanceInfo {
    fn default() -> Self {
        Self {
            release: ReleaseStatus::default(),
            providers: Vec::new(),
            setup: None,
            timer_preset_idx: DEFAULT_TIMER_PRESET_IDX,
        }
    }
}

impl MaintenanceInfo {
    pub(super) fn selected_timer_minutes(&self) -> crate::minutes::Minutes {
        let last = TIMER_INTERVAL_PRESETS.len().saturating_sub(1);
        TIMER_INTERVAL_PRESETS[self.timer_preset_idx.min(last)]
    }
}

/// A settings category in the left-hand sidebar.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(in crate::tui) enum Tab {
    #[default]
    Interface,
    Statusline,
    Quota,
    Autocompact,
    Routing,
    Profiles,
    Tools,
    Privacy,
    Updates,
    Background,
    Advanced,
}

impl Tab {
    const ALL: [Self; 11] = [
        Self::Interface,
        Self::Statusline,
        Self::Quota,
        Self::Autocompact,
        Self::Routing,
        Self::Profiles,
        Self::Tools,
        Self::Privacy,
        Self::Updates,
        Self::Background,
        Self::Advanced,
    ];

    const fn name(self) -> &'static str {
        match self {
            Self::Interface => "Interface",
            Self::Statusline => "Status line",
            Self::Quota => "Quota checks",
            Self::Autocompact => "Autocompact",
            Self::Routing => "Routing",
            Self::Profiles => "Profiles",
            Self::Tools => "Tools",
            Self::Privacy => "Privacy",
            Self::Updates => "Updates",
            Self::Background => "Background",
            Self::Advanced => "Advanced",
        }
    }

    const fn description(self) -> &'static str {
        match self {
            Self::Interface => "Appearance and input in the dashboard.",
            Self::Statusline => "Quota and telemetry inside each agent.",
            Self::Quota => "Refresh cached quota while the dashboard is open.",
            Self::Autocompact => "Context limits, cost curves and calibration.",
            Self::Routing => "Choose a project policy, account preference or fallback chain.",
            Self::Profiles => "Shared configuration across isolated profiles.",
            Self::Tools => "MCP servers and skills shared with agent profiles.",
            Self::Privacy => "Control anonymous sharing of numeric quota samples.",
            Self::Updates => "Release channel and installed provider CLIs.",
            Self::Background => "Probe timer, completion and shell wrappers.",
            Self::Advanced => "Per-model overrides and status line metrics.",
        }
    }

    pub(super) fn lines(self, now: Option<&Preferences>) -> Vec<Setting> {
        match self {
            Self::Interface => vec![
                Setting::Theme,
                Setting::Animations,
                Setting::Mascot,
                Setting::Mouse,
            ],
            Self::Statusline => {
                let mut rows = vec![Setting::StatuslineBridge];
                rows.extend(
                    STATUSLINE_PROVIDERS
                        .into_iter()
                        .map(Setting::StatuslineProvider),
                );
                rows.extend([
                    Setting::StatuslineDirection,
                    Setting::StatuslineStyle,
                    Setting::StatuslineShowReset,
                    Setting::StatuslineColor,
                    Setting::StatuslineTelemetry,
                    Setting::StatuslineTelemetryDetail,
                    Setting::StatuslineTelemetryStyle,
                ]);
                rows
            }
            Self::Quota => std::iter::once(Setting::AutoRefresh)
                .chain(REFRESHED.map(Setting::Interval))
                .collect(),
            Self::Autocompact => vec![
                Setting::Autocompact,
                Setting::AutocompactPreset,
                Setting::AutocompactCalibrationType,
                Setting::AutocompactCalibrationInterval,
                Setting::ModelSelect,
                Setting::AutocompactActionsRow,
            ],
            Self::Routing => vec![Setting::DefaultPolicy, Setting::RoutingOpenRow],
            Self::Profiles => vec![Setting::ConfigSync],
            // Servers and skills expand per provider in `visible_settings`.
            Self::Tools => vec![
                Setting::ToolAddServer,
                Setting::ToolAddSkill,
                Setting::ToolSync,
            ],
            Self::Privacy => vec![
                Setting::TelemetryShare,
                Setting::PrivacyViewSent,
                Setting::PrivacyViewLedger,
            ],
            Self::Updates => vec![
                Setting::UpdatesActionsRow,
                Setting::UpdateCheck,
                Setting::UpdateChannel,
                Setting::ProviderUpdatesRow,
            ],
            Self::Background => vec![
                Setting::BackgroundTimerInterval,
                Setting::BackgroundInstallTimer,
                Setting::BackgroundEnableTimer,
                Setting::BackgroundInstallShell,
                Setting::BackgroundInstallCompletion,
            ],
            Self::Advanced => advanced_lines(now),
        }
    }
}

fn advanced_lines(now: Option<&Preferences>) -> Vec<Setting> {
    let mut rows = vec![
        Setting::StatuslineCompactDiagnostics,
        Setting::StatuslineCompactSavings,
        Setting::StatuslineCompactBreakEven,
    ];
    for metric in TelemetryMetric::ALL {
        rows.push(Setting::StatuslineMetricEnabled(metric));
        rows.push(Setting::StatuslineMetricStyle(metric));
    }
    rows.extend([
        Setting::AutocompactHideDefer,
        Setting::TelemetryPanel,
        Setting::AutocompactTtl,
        Setting::AutocompactWarmMargin,
        Setting::AutocompactColdMargin,
        Setting::AutocompactHorizon,
    ]);
    rows.extend(REFRESHED.map(Setting::AutocompactProvider));
    rows.extend(
        (0..now.map_or(0, |prefs| prefs.autocompact_accounts.len()))
            .map(Setting::AutocompactAccount),
    );
    rows.extend([
        Setting::ModelMode,
        Setting::ModelContextWindow,
        Setting::ModelCliff,
        Setting::ModelLongContextInputMult,
        Setting::ModelLongContextOutputMult,
        Setting::ModelTtl,
        Setting::ModelMinCache,
        Setting::ModelReadWeight,
        Setting::ModelWriteWeight,
        Setting::ModelOutputWeight,
        Setting::ModelInputUsd,
        Setting::ModelOutputUsd,
        Setting::ModelWarmMargin,
        Setting::ModelColdMargin,
        Setting::ModelHorizon,
        Setting::ModelReset,
    ]);
    rows
}

/// Which pane has keyboard focus in Settings.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(super) enum SettingsPane {
    #[default]
    Categories,
    Items,
}

/// A selectable row inside a settings category.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Setting {
    DefaultPolicy,
    Autocompact,
    AutocompactPreset,
    AutocompactCalibrationType,
    AutocompactCalibrationInterval,
    AutocompactActionsRow,
    AutocompactHideDefer,
    AutocompactProvider(ProviderKind),
    AutocompactAccount(usize),
    AutocompactTtl,
    AutocompactWarmMargin,
    AutocompactColdMargin,
    AutocompactHorizon,
    ModelSelect,
    ModelMode,
    ModelContextWindow,
    ModelCliff,
    ModelLongContextInputMult,
    ModelLongContextOutputMult,
    ModelTtl,
    ModelMinCache,
    ModelReadWeight,
    ModelWriteWeight,
    ModelOutputWeight,
    ModelInputUsd,
    ModelOutputUsd,
    ModelWarmMargin,
    ModelColdMargin,
    ModelHorizon,
    ModelReset,
    TelemetryPanel,
    Animations,
    Theme,
    Mouse,
    Mascot,
    AutoRefresh,
    Interval(ProviderKind),
    StatuslineBridge,
    StatuslineProvider(ProviderKind),
    StatuslineDirection,
    StatuslineStyle,
    StatuslineColor,
    StatuslineShowReset,
    StatuslineTelemetry,
    StatuslineTelemetryDetail,
    StatuslineTelemetryStyle,
    StatuslineCompactDiagnostics,
    StatuslineCompactSavings,
    StatuslineCompactBreakEven,
    StatuslineMetricEnabled(TelemetryMetric),
    StatuslineMetricStyle(TelemetryMetric),
    UpdateCheck,
    UpdateChannel,
    UpdatesActionsRow,
    ProviderUpdatesRow,
    BackgroundTimerInterval,
    BackgroundInstallTimer,
    BackgroundEnableTimer,
    BackgroundInstallShell,
    BackgroundInstallCompletion,
    RoutingOpenRow,
    TelemetryShare,
    PrivacyViewSent,
    PrivacyViewLedger,
    ConfigSync,
    ToolAddServer,
    ToolAddSkill,
    ToolSync,
    /// One (server, provider) toggle row.
    ToolServerCell {
        item: usize,
        provider: usize,
    },
    /// One (skill, provider) toggle row.
    ToolSkillCell {
        item: usize,
        provider: usize,
    },
}

/// A value a setting can take, and whether it is the one in force.
type Choice = (String, PreferenceChange, bool);

fn switch(now: bool, change: fn(bool) -> PreferenceChange) -> Vec<Choice> {
    [true, false]
        .map(|value| (on_or_off(value).to_owned(), change(value), value == now))
        .to_vec()
}

fn choice_list<T: Copy + PartialEq + ToString>(
    items: &[T],
    now: T,
    change: fn(T) -> PreferenceChange,
) -> Vec<Choice> {
    items
        .iter()
        .map(|&value| (value.to_string(), change(value), value == now))
        .collect()
}

fn interval_choices(now: &Preferences, provider: ProviderKind) -> Vec<Choice> {
    let stored = now.refresh.chosen(provider);
    let mut intervals: Vec<_> = std::iter::once(RefreshInterval::OFF)
        .chain(INTERVAL_MINUTES.map(RefreshInterval::from_mins))
        .collect();
    // A value written by hand stays on offer.
    if !intervals.contains(&stored) {
        intervals.push(stored);
        intervals.sort_unstable();
    }
    intervals
        .into_iter()
        .map(|value| {
            (
                interval_label(value),
                PreferenceChange::Interval(provider, value),
                value == stored,
            )
        })
        .collect()
}

impl Setting {
    /// Section heading printed above this row inside its category.
    pub(super) const fn group(self) -> &'static str {
        match self {
            Self::Theme | Self::Animations | Self::Mascot => "APPEARANCE",
            Self::Mouse => "INPUT",
            Self::StatuslineBridge | Self::StatuslineProvider(_) => "GENERAL",
            Self::StatuslineDirection
            | Self::StatuslineStyle
            | Self::StatuslineShowReset
            | Self::StatuslineColor => "QUOTA",
            Self::StatuslineTelemetry
            | Self::StatuslineTelemetryDetail
            | Self::StatuslineTelemetryStyle => "SESSION SUMMARY",
            Self::AutoRefresh | Self::Interval(_) => "DASHBOARD REFRESH",
            Self::Autocompact
            | Self::AutocompactPreset
            | Self::AutocompactCalibrationType
            | Self::AutocompactCalibrationInterval => "POLICY",
            Self::ModelSelect | Self::AutocompactActionsRow => "MODEL & ACTIONS",
            Self::DefaultPolicy | Self::RoutingOpenRow => "DEFAULT POLICY",
            Self::TelemetryShare | Self::PrivacyViewSent | Self::PrivacyViewLedger => "SHARING",
            Self::ConfigSync => "SETTINGS",
            Self::ToolServerCell { .. } => "MCP SERVERS",
            Self::ToolAddServer | Self::ToolAddSkill | Self::ToolSync => "TOOLS",
            Self::ToolSkillCell { .. } => "SKILLS",
            Self::UpdatesActionsRow | Self::UpdateCheck | Self::UpdateChannel => "TOLY",
            Self::ProviderUpdatesRow => "PROVIDER CLIS",
            Self::BackgroundTimerInterval
            | Self::BackgroundInstallTimer
            | Self::BackgroundEnableTimer => "PROBE TIMER",
            Self::BackgroundInstallShell | Self::BackgroundInstallCompletion => "SHELL INTEGRATION",
            Self::StatuslineCompactDiagnostics
            | Self::StatuslineCompactSavings
            | Self::StatuslineCompactBreakEven => "COMPACTION HINTS",
            Self::StatuslineMetricEnabled(_) | Self::StatuslineMetricStyle(_) => {
                "METRICS IN STATUS LINE"
            }
            Self::AutocompactHideDefer
            | Self::TelemetryPanel
            | Self::AutocompactTtl
            | Self::AutocompactWarmMargin
            | Self::AutocompactColdMargin
            | Self::AutocompactHorizon
            | Self::AutocompactProvider(_)
            | Self::AutocompactAccount(_)
            | Self::ModelMode
            | Self::ModelContextWindow
            | Self::ModelCliff
            | Self::ModelLongContextInputMult
            | Self::ModelLongContextOutputMult
            | Self::ModelTtl
            | Self::ModelMinCache
            | Self::ModelReadWeight
            | Self::ModelWriteWeight
            | Self::ModelOutputWeight
            | Self::ModelInputUsd
            | Self::ModelOutputUsd
            | Self::ModelWarmMargin
            | Self::ModelColdMargin
            | Self::ModelHorizon
            | Self::ModelReset => "AUTOCOMPACT TUNING",
        }
    }

    /// Whether this row renders as an inline `●` / `○` boolean checkbox.
    pub(super) const fn is_boolean(self) -> bool {
        matches!(
            self,
            Self::Mouse
                | Self::AutoRefresh
                | Self::StatuslineBridge
                | Self::StatuslineProvider(_)
                | Self::StatuslineShowReset
                | Self::StatuslineTelemetry
                | Self::StatuslineCompactDiagnostics
                | Self::StatuslineCompactSavings
                | Self::StatuslineCompactBreakEven
                | Self::AutocompactHideDefer
                | Self::TelemetryPanel
                | Self::UpdateCheck
                | Self::TelemetryShare
                | Self::ConfigSync
        )
    }

    /// Current boolean value when [`Self::is_boolean`] is true.
    pub(super) const fn bool_value(self, now: &Preferences) -> Option<bool> {
        match self {
            Self::Mouse => Some(now.mouse),
            Self::AutoRefresh => Some(now.refresh.enabled),
            Self::StatuslineBridge => Some(now.statusline.enabled),
            Self::StatuslineProvider(provider) => {
                Some(now.statusline.providers.enabled_for(provider))
            }
            Self::StatuslineShowReset => Some(now.statusline.show_reset),
            Self::StatuslineTelemetry => Some(now.statusline.show_telemetry),
            Self::StatuslineCompactDiagnostics => Some(now.statusline.show_compact_diagnostics),
            Self::StatuslineCompactSavings => Some(now.statusline.show_compact_savings),
            Self::StatuslineCompactBreakEven => Some(now.statusline.show_compact_break_even),
            Self::AutocompactHideDefer => Some(now.autocompact.hide_defer_advice),
            Self::TelemetryPanel => Some(now.telemetry_panel),
            Self::UpdateCheck => Some(now.update_check),
            Self::TelemetryShare => Some(now.telemetry_share),
            Self::ConfigSync => Some(now.config_sync),
            _ => None,
        }
    }

    /// Short muted helper text displayed to the right of select enum values.
    pub(super) fn inline_note(self, now: &Preferences) -> Option<&'static str> {
        match self {
            Self::StatuslineDirection => Some("(left / used)"),
            Self::StatuslineTelemetryDetail => Some(match now.statusline.telemetry_detail {
                StatuslineTelemetryDetail::Compact => "cache, context",
                StatuslineTelemetryDetail::Standard => "cache, context + window",
                StatuslineTelemetryDetail::Full => "cache, context, turns, cost",
            }),
            _ => None,
        }
    }

    fn name(self, now: Option<&Preferences>) -> String {
        match self {
            Self::DefaultPolicy => "Default policy".to_owned(),
            Self::Autocompact => "Mode".to_owned(),
            Self::AutocompactPreset => "Preset".to_owned(),
            Self::AutocompactCalibrationType => "Calibration".to_owned(),
            Self::AutocompactCalibrationInterval => "Calibration interval".to_owned(),
            Self::AutocompactActionsRow
            | Self::PrivacyViewSent
            | Self::PrivacyViewLedger
            | Self::UpdatesActionsRow
            | Self::ProviderUpdatesRow
            | Self::BackgroundInstallTimer
            | Self::BackgroundEnableTimer
            | Self::BackgroundInstallShell
            | Self::BackgroundInstallCompletion
            | Self::RoutingOpenRow
            | Self::ToolAddServer
            | Self::ToolAddSkill
            | Self::ToolSync => String::new(),
            Self::BackgroundTimerInterval => "Timer interval".to_owned(),
            Self::AutocompactHideDefer => "Hide defer advice".to_owned(),
            Self::AutocompactProvider(provider) | Self::Interval(provider) => {
                format!("{provider}")
            }
            Self::AutocompactAccount(index) => now
                .and_then(|prefs| prefs.autocompact_accounts.get(index))
                .map_or_else(|| "account".to_owned(), ToString::to_string),
            Self::AutocompactTtl => "Cache TTL".to_owned(),
            Self::AutocompactWarmMargin => "Warm min savings".to_owned(),
            Self::AutocompactColdMargin => "Cold min savings".to_owned(),
            Self::AutocompactHorizon => "Payback horizon".to_owned(),
            Self::ModelSelect => "Model profile".to_owned(),
            Self::ModelMode => "Model mode".to_owned(),
            Self::ModelContextWindow => "Context window".to_owned(),
            Self::ModelCliff => "Long-context cliff".to_owned(),
            Self::ModelLongContextInputMult => "Long-ctx in mult".to_owned(),
            Self::ModelLongContextOutputMult => "Long-ctx out mult".to_owned(),
            Self::ModelTtl => "Model cache TTL".to_owned(),
            Self::ModelMinCache => "Min cache tokens".to_owned(),
            Self::ModelReadWeight => "Cache read mult".to_owned(),
            Self::ModelWriteWeight => "Cache write mult".to_owned(),
            Self::ModelOutputWeight => "Output mult".to_owned(),
            Self::ModelInputUsd => "Input $/MTok".to_owned(),
            Self::ModelOutputUsd => "Output $/MTok".to_owned(),
            Self::ModelWarmMargin => "Model warm savings".to_owned(),
            Self::ModelColdMargin => "Model cold savings".to_owned(),
            Self::ModelHorizon => "Model horizon".to_owned(),
            Self::ModelReset => "Reset model".to_owned(),
            Self::TelemetryPanel => "Account stats panel".to_owned(),
            Self::Animations => "Animations".to_owned(),
            Self::Theme => "Theme".to_owned(),
            Self::Mouse => "Mouse".to_owned(),
            Self::Mascot => "Mascot".to_owned(),
            Self::AutoRefresh => "Refresh while open".to_owned(),
            Self::StatuslineBridge => "Show status line".to_owned(),
            Self::StatuslineProvider(provider) => format!("Show for {provider}"),
            Self::StatuslineDirection => "Count".to_owned(),
            Self::StatuslineStyle => "Format".to_owned(),
            Self::StatuslineColor => "Color".to_owned(),
            Self::StatuslineShowReset => "Show reset time".to_owned(),
            Self::StatuslineTelemetry => "Show summary".to_owned(),
            Self::StatuslineTelemetryDetail => "Detail".to_owned(),
            Self::StatuslineTelemetryStyle => "Summary format".to_owned(),
            Self::StatuslineCompactDiagnostics => "Diagnostics".to_owned(),
            Self::StatuslineCompactSavings => "Savings estimate".to_owned(),
            Self::StatuslineCompactBreakEven => "Break-even point".to_owned(),
            Self::StatuslineMetricEnabled(metric) => metric_plain_name(metric).to_owned(),
            Self::StatuslineMetricStyle(metric) => {
                format!("{} style", metric_plain_name(metric))
            }
            Self::UpdateCheck => "Check for updates".to_owned(),
            Self::UpdateChannel => "Release channel".to_owned(),
            Self::TelemetryShare => "Share quota telemetry".to_owned(),
            Self::ConfigSync => "Sync from your home".to_owned(),
            Self::ToolServerCell { .. } => "MCP server".to_owned(),
            Self::ToolSkillCell { .. } => "Skill".to_owned(),
        }
    }

    /// What the line says about itself in the bottom description pane.
    #[allow(clippy::too_many_lines)]
    fn hint(self, now: Option<&Preferences>) -> &'static str {
        match self {
            Self::DefaultPolicy => "How an account is chosen where no project says otherwise.",
            Self::Autocompact => match now.map(|prefs| prefs.autocompact.mode) {
                Some(AutocompactMode::Native) => "Using the provider CLI's default compaction.",
                Some(AutocompactMode::Observe) => {
                    "Track context and advise when compaction pays off."
                }
                Some(AutocompactMode::Adaptive) | None => {
                    "Auto-tune compaction thresholds from local session logs."
                }
            },
            Self::AutocompactPreset => match now.map(|prefs| prefs.autocompact.preset) {
                Some(AutocompactPreset::Economic) => "Compact earlier to cut estimated token cost.",
                Some(AutocompactPreset::Balanced) | None => {
                    "Balance token savings against compaction pauses."
                }
                Some(AutocompactPreset::Focus) => {
                    "Compact less often to preserve uninterrupted context."
                }
            },
            Self::AutocompactCalibrationType => {
                match now.map(|prefs| prefs.autocompact.calibration_type) {
                    Some(CalibrationType::Manual) => {
                        "Recalibrate thresholds only when triggered manually."
                    }
                    Some(CalibrationType::Periodic) => {
                        "Recalibrate thresholds automatically on the configured interval."
                    }
                    Some(CalibrationType::Auto) | None => {
                        "Recalibrate thresholds automatically on startup."
                    }
                }
            }
            Self::AutocompactCalibrationInterval => {
                "Minimum elapsed time between periodic automatic calibrations."
            }
            Self::AutocompactActionsRow => {
                "Calibrate previews per-model triggers inline before saving; the cost curve updates live below."
            }
            Self::AutocompactHideDefer => {
                "Hide 'keep going' tips in Usage; show advice only when compacting saves estimated cost."
            }
            Self::AutocompactProvider(_) => {
                "Per-provider autocompact override (default uses the global mode)."
            }
            Self::AutocompactAccount(_) => {
                "Per-account autocompact override (default uses the provider or global mode)."
            }
            Self::AutocompactTtl => {
                "Prompt-cache lifetime (TTL) used to distinguish warm cache hits from expired cold cache."
            }
            Self::AutocompactWarmMargin => {
                "Minimum estimated weighted-token savings before recommending compaction while cache is warm."
            }
            Self::AutocompactColdMargin => {
                "Minimum estimated weighted-token savings before recommending compaction after cache expires."
            }
            Self::AutocompactHorizon => {
                "Turns ahead to amortize compaction overhead when estimating whether compacting pays off."
            }
            Self::ModelSelect => {
                "Choose which <provider>/<model> profile to preview or tune (advanced overrides live under Advanced)."
            }
            Self::ModelMode => {
                "Per-model autocompact mode override (default uses account, provider, or global mode)."
            }
            Self::ModelContextWindow => "Maximum context window size for the selected model.",
            Self::ModelCliff => "Token threshold where long-context pricing kicks in (if any).",
            Self::ModelLongContextInputMult => {
                "Input/cache cost multiplier applied above the long-context cliff."
            }
            Self::ModelLongContextOutputMult => {
                "Output cost multiplier applied above the long-context cliff."
            }
            Self::ModelTtl => "Prompt-cache TTL for the selected model.",
            Self::ModelMinCache => "Minimum tokens required before prompt caching activates.",
            Self::ModelReadWeight => "Cache-read cost multiplier relative to uncached input.",
            Self::ModelWriteWeight => "Cache-write cost multiplier relative to uncached input.",
            Self::ModelOutputWeight => "Output token cost multiplier relative to uncached input.",
            Self::ModelInputUsd => "Base uncached input price ($ per million tokens).",
            Self::ModelOutputUsd => "Base uncached output price ($ per million tokens).",
            Self::ModelWarmMargin | Self::ModelColdMargin => {
                "Net equivalent-token saving margin required before recommending compaction."
            }
            Self::ModelHorizon => "Post-compaction payback horizon (in turns) for this model.",
            Self::ModelReset => {
                "Clear manual overrides for this model and restore researched defaults."
            }
            Self::TelemetryPanel => {
                "Show the side-by-side usage summary panel next to quota in Account Details."
            }
            Self::Animations => {
                "Full animations by default; choose reduced or off for a still mascot."
            }
            Self::Theme => {
                "Auto picks a theme from the terminal background; dark and light paint the Mata palette."
            }
            Self::Mouse => "With the mouse on, the terminal no longer selects text itself.",
            Self::Mascot => "Use text only where the armadillo drawing does not render well.",
            Self::AutoRefresh => {
                "Auto-probe while the dashboard is open. For background probes when closed, use /setup."
            }
            Self::Interval(_) => {
                "Dashboard-only cadence while open (not the systemd timer). Too frequent may rate-limit."
            }
            Self::StatuslineBridge => {
                "Shows account and quota in launched sessions; records quota without extra polling."
            }
            Self::StatuslineProvider(_) => {
                "Toggle toly's status line integration for this provider."
            }
            Self::StatuslineDirection => "Show quota left until limit or quota already used.",
            Self::StatuslineStyle => "How each quota window is drawn in the status line.",
            Self::StatuslineColor => {
                "Mascot uses each session's armadillo coat; theme follows CLI colors."
            }
            Self::StatuslineShowReset => "Include the time until the quota window resets.",
            Self::StatuslineTelemetry => {
                "Append live cache and context summary from the active session."
            }
            Self::StatuslineTelemetryDetail => {
                "Summary detail: compact (cache, context), standard (+window size), or full (+turns, cost)."
            }
            Self::StatuslineTelemetryStyle => {
                "Format for summary meters (default follows the quota format)."
            }
            Self::StatuslineCompactDiagnostics => {
                "Show cache state and explain why compaction advice was suppressed."
            }
            Self::StatuslineCompactSavings => {
                "Append estimated compaction savings (~USD or ~eq tokens; never guaranteed)."
            }
            Self::StatuslineCompactBreakEven => {
                "Append estimated break-even turns alongside compaction advice."
            }
            Self::StatuslineMetricEnabled(metric) => match metric {
                TelemetryMetric::Hit => "Override cache hit % visibility in the status line.",
                TelemetryMetric::Ctx => "Override context window visibility in the status line.",
                TelemetryMetric::Tokens => {
                    "Override token breakdown (read/write/new/out) visibility."
                }
                TelemetryMetric::Cost => "Override reported session cost visibility.",
                TelemetryMetric::Ttft => "Override average first-token latency diagnostic.",
                TelemetryMetric::Turns => "Override turn and compaction counts visibility.",
                TelemetryMetric::CompactWarning => "Override compaction hint visibility.",
            },
            Self::StatuslineMetricStyle(metric) => match metric {
                TelemetryMetric::Hit => "Display format for the cache hit % metric.",
                TelemetryMetric::Ctx => "Display format for the context window metric.",
                TelemetryMetric::Tokens => "Display format for the token breakdown metric.",
                TelemetryMetric::Cost => "Display format for the reported session cost metric.",
                TelemetryMetric::Ttft => "Display format for the first-token latency metric.",
                TelemetryMetric::Turns => {
                    "Display format for the turn and compaction count metric."
                }
                TelemetryMetric::CompactWarning => "Display format for the compaction hint metric.",
            },
            Self::UpdateCheck => "Check for newer toly releases in the background once per day.",
            Self::ConfigSync => {
                "Before each run, profiles take your home's settings. What a profile changed itself is kept."
            }
            Self::ToolAddServer => {
                "Takes what follows `toly mcp add` (for example `mem -- npx -y mem-server`)."
            }
            Self::ToolAddSkill => {
                "Takes what follows `toly skill add` (path or repo URL to a skill directory)."
            }
            Self::ToolSync => "Sync your home's MCP servers and skills across registered profiles.",
            Self::ToolServerCell { .. } => {
                "Toggle this MCP server in the named CLI's home and profile config files."
            }
            Self::ToolSkillCell { .. } => {
                "Link or unlink this skill from toly's store for the named CLI (`own` is left untouched)."
            }
            Self::UpdateChannel => {
                "stable: tagged releases from main. preview: rolling developer builds from develop."
            }
            Self::UpdatesActionsRow => {
                "Check for newer toly releases or install an available update."
            }
            Self::ProviderUpdatesRow => {
                "Run built-in self-updaters for discovered host provider CLIs."
            }
            Self::BackgroundTimerInterval => {
                "How often the systemd user timer probes account quotas in the background."
            }
            Self::BackgroundInstallTimer => {
                "Install or update the systemd user timer at the chosen interval."
            }
            Self::BackgroundEnableTimer => "Enable and start the installed systemd user timer now.",
            Self::BackgroundInstallShell => {
                "Install toly shell wrappers into your shell configuration."
            }
            Self::BackgroundInstallCompletion => {
                "Install tab completion scripts into your shell configuration."
            }
            Self::RoutingOpenRow => {
                "Open the full Routing screen to inspect provider queues, project overrides, and chains."
            }
            Self::TelemetryShare => {
                "Opt-in: share anonymous numeric quota drops so community quota weights stay accurate."
            }
            Self::PrivacyViewSent => "Inspect the exact numeric fields included in shared samples.",
            Self::PrivacyViewLedger => "Open the Usage screen to browse your local usage ledger.",
        }
    }

    #[allow(clippy::too_many_lines)]
    fn choices(self, now: &Preferences) -> Vec<Choice> {
        match self {
            Self::DefaultPolicy => choice_list(
                &[
                    SelectionPolicy::MostQuota,
                    SelectionPolicy::Priority,
                    SelectionPolicy::SoonestReset,
                ],
                now.default_policy,
                PreferenceChange::DefaultPolicy,
            ),
            Self::Autocompact
            | Self::AutocompactPreset
            | Self::AutocompactCalibrationType
            | Self::AutocompactCalibrationInterval
            | Self::AutocompactHideDefer
            | Self::AutocompactProvider(_)
            | Self::AutocompactAccount(_)
            | Self::AutocompactTtl
            | Self::AutocompactWarmMargin
            | Self::AutocompactColdMargin
            | Self::AutocompactHorizon
            | Self::TelemetryPanel => autocompact_choices(self, now),
            Self::AutocompactActionsRow
            | Self::PrivacyViewSent
            | Self::PrivacyViewLedger
            | Self::UpdatesActionsRow
            | Self::ProviderUpdatesRow
            | Self::BackgroundTimerInterval
            | Self::BackgroundInstallTimer
            | Self::BackgroundEnableTimer
            | Self::BackgroundInstallShell
            | Self::BackgroundInstallCompletion
            | Self::RoutingOpenRow
            | Self::ModelSelect
            | Self::ModelMode
            | Self::ModelContextWindow
            | Self::ModelCliff
            | Self::ModelLongContextInputMult
            | Self::ModelLongContextOutputMult
            | Self::ModelTtl
            | Self::ModelMinCache
            | Self::ModelReadWeight
            | Self::ModelWriteWeight
            | Self::ModelOutputWeight
            | Self::ModelInputUsd
            | Self::ModelOutputUsd
            | Self::ModelWarmMargin
            | Self::ModelColdMargin
            | Self::ModelHorizon
            | Self::ModelReset
            | Self::ToolAddServer
            | Self::ToolAddSkill
            | Self::ToolSync
            | Self::ToolServerCell { .. }
            | Self::ToolSkillCell { .. } => Vec::new(),
            Self::StatuslineProvider(provider) => {
                let current = now.statusline.providers.enabled_for(provider);
                [true, false]
                    .map(|val| {
                        (
                            on_or_off(val).to_owned(),
                            PreferenceChange::StatuslineProvider(provider, val),
                            val == current,
                        )
                    })
                    .to_vec()
            }
            Self::StatuslineMetricEnabled(metric) => statusline_metric_enabled_choices(metric, now),
            Self::StatuslineMetricStyle(metric) => statusline_metric_style_choices(metric, now),
            Self::Animations => [
                ("auto", AnimationSetting::Auto),
                ("full", AnimationSetting::Full),
                ("reduced", AnimationSetting::Reduced),
                ("off", AnimationSetting::Off),
            ]
            .map(|(label, value)| {
                (
                    label.to_owned(),
                    PreferenceChange::Animations(value),
                    value == now.animations,
                )
            })
            .to_vec(),
            Self::Theme => [
                ("auto", ThemeSetting::Auto),
                ("dark", ThemeSetting::Dark),
                ("light", ThemeSetting::Light),
            ]
            .map(|(label, value)| {
                (
                    label.to_owned(),
                    PreferenceChange::Theme(value),
                    value == now.theme,
                )
            })
            .to_vec(),
            Self::Mouse => switch(now.mouse, PreferenceChange::Mouse),
            Self::Mascot => [
                ("drawn", MascotSetting::Armadillo),
                ("text only", MascotSetting::Text),
            ]
            .map(|(label, value)| {
                (
                    label.to_owned(),
                    PreferenceChange::Mascot(value),
                    value == now.mascot,
                )
            })
            .to_vec(),
            Self::AutoRefresh => switch(now.refresh.enabled, PreferenceChange::AutoRefresh),
            Self::Interval(provider) => interval_choices(now, provider),
            Self::StatuslineBridge
            | Self::StatuslineDirection
            | Self::StatuslineStyle
            | Self::StatuslineColor
            | Self::StatuslineShowReset
            | Self::StatuslineTelemetry
            | Self::StatuslineTelemetryDetail
            | Self::StatuslineTelemetryStyle
            | Self::StatuslineCompactDiagnostics
            | Self::StatuslineCompactSavings
            | Self::StatuslineCompactBreakEven => statusline_choices(self, now),
            Self::UpdateCheck => switch(now.update_check, PreferenceChange::UpdateCheck),
            Self::ConfigSync => switch(now.config_sync, PreferenceChange::ConfigSync),
            Self::UpdateChannel => choice_list(
                &[UpdateChannel::Stable, UpdateChannel::Preview],
                now.update_channel,
                PreferenceChange::UpdateChannel,
            ),
            Self::TelemetryShare => switch(now.telemetry_share, PreferenceChange::TelemetryShare),
        }
    }
}

/// Plain-language display name for each status-line metric row in Advanced.
const fn metric_plain_name(metric: TelemetryMetric) -> &'static str {
    match metric {
        TelemetryMetric::Hit => "Cache hits",
        TelemetryMetric::Ctx => "Context used",
        TelemetryMetric::Tokens => "Token breakdown",
        TelemetryMetric::Cost => "Cost",
        TelemetryMetric::Ttft => "First-token latency",
        TelemetryMetric::Turns => "Turns",
        TelemetryMetric::CompactWarning => "Compaction hint",
    }
}

/// Ordered telemetry style options offered in Settings.
const TELEMETRY_STYLE_CHOICES: [StatuslineTelemetryStyle; 4] = [
    StatuslineTelemetryStyle::Inherit,
    StatuslineTelemetryStyle::Percent,
    StatuslineTelemetryStyle::Blocks,
    StatuslineTelemetryStyle::Compact,
];

/// Plain-language label for a [`StatuslineTelemetryStyle`] (`default` instead of `inherit`).
const fn telemetry_style_label(style: StatuslineTelemetryStyle) -> &'static str {
    match style {
        StatuslineTelemetryStyle::Inherit => "default",
        StatuslineTelemetryStyle::Percent => "percent",
        StatuslineTelemetryStyle::Blocks => "blocks",
        StatuslineTelemetryStyle::Compact => "compact",
    }
}

/// Choices of a status line appearance setting.
#[allow(clippy::too_many_lines)]
fn statusline_choices(setting: Setting, now: &Preferences) -> Vec<Choice> {
    match setting {
        Setting::StatuslineBridge => {
            switch(now.statusline.enabled, PreferenceChange::StatuslineBridge)
        }
        Setting::StatuslineDirection => [
            ("left", StatuslineDirection::Remaining),
            ("used", StatuslineDirection::Used),
        ]
        .map(|(label, value)| {
            (
                label.to_owned(),
                PreferenceChange::StatuslineDirection(value),
                value == now.statusline.direction,
            )
        })
        .to_vec(),
        Setting::StatuslineStyle => choice_list(
            &[
                StatuslineStyle::Percent,
                StatuslineStyle::Blocks,
                StatuslineStyle::Compact,
            ],
            now.statusline.style,
            PreferenceChange::StatuslineStyle,
        ),
        Setting::StatuslineColor => choice_list(
            &[
                StatuslineColor::Mascot,
                StatuslineColor::Theme,
                StatuslineColor::Fixed,
                StatuslineColor::None,
            ],
            now.statusline.color,
            PreferenceChange::StatuslineColor,
        ),
        Setting::StatuslineShowReset => switch(
            now.statusline.show_reset,
            PreferenceChange::StatuslineShowReset,
        ),
        Setting::StatuslineTelemetry => switch(
            now.statusline.show_telemetry,
            PreferenceChange::StatuslineTelemetry,
        ),
        Setting::StatuslineTelemetryDetail => choice_list(
            &[
                StatuslineTelemetryDetail::Compact,
                StatuslineTelemetryDetail::Standard,
                StatuslineTelemetryDetail::Full,
            ],
            now.statusline.telemetry_detail,
            PreferenceChange::StatuslineTelemetryDetail,
        ),
        Setting::StatuslineTelemetryStyle => TELEMETRY_STYLE_CHOICES
            .into_iter()
            .map(|value| {
                (
                    telemetry_style_label(value).to_owned(),
                    PreferenceChange::StatuslineTelemetryStyle(value),
                    value == now.statusline.telemetry_style,
                )
            })
            .collect(),
        Setting::StatuslineCompactDiagnostics => switch(
            now.statusline.show_compact_diagnostics,
            PreferenceChange::StatuslineCompactDiagnostics,
        ),
        Setting::StatuslineCompactSavings => switch(
            now.statusline.show_compact_savings,
            PreferenceChange::StatuslineCompactSavings,
        ),
        Setting::StatuslineCompactBreakEven => switch(
            now.statusline.show_compact_break_even,
            PreferenceChange::StatuslineCompactBreakEven,
        ),
        _ => Vec::new(),
    }
}

/// Choices for toggling one per-metric visibility override (plain language: `default (off)`).
pub(super) fn statusline_metric_enabled_choices(
    metric: TelemetryMetric,
    now: &Preferences,
) -> Vec<Choice> {
    let enabled = now.statusline.telemetry_metrics.get(metric).enabled;
    let inherited = now.statusline.inherited_metric_enabled(metric);
    [
        (format!("default ({})", on_or_off(inherited)), None),
        ("on".to_owned(), Some(true)),
        ("off".to_owned(), Some(false)),
    ]
    .into_iter()
    .map(|(label, value)| {
        (
            label,
            PreferenceChange::StatuslineMetricEnabled(metric, value),
            value == enabled,
        )
    })
    .collect()
}

/// Choices for one per-metric style override (plain language: `default` instead of `inherit`).
pub(super) fn statusline_metric_style_choices(
    metric: TelemetryMetric,
    now: &Preferences,
) -> Vec<Choice> {
    let current = now.statusline.telemetry_metrics.get(metric).style;
    TELEMETRY_STYLE_CHOICES
        .into_iter()
        .map(|value| {
            (
                telemetry_style_label(value).to_owned(),
                PreferenceChange::StatuslineMetricStyle(metric, value),
                value == current,
            )
        })
        .collect()
}

/// Choices of the autocompact tab.
fn autocompact_choices(setting: Setting, now: &Preferences) -> Vec<Choice> {
    match setting {
        Setting::Autocompact => choice_list(
            &[
                AutocompactMode::Native,
                AutocompactMode::Observe,
                AutocompactMode::Adaptive,
            ],
            now.autocompact.mode,
            PreferenceChange::Autocompact,
        ),
        Setting::AutocompactPreset => choice_list(
            &AutocompactPreset::all(),
            now.autocompact.preset,
            PreferenceChange::AutocompactPreset,
        ),
        Setting::AutocompactCalibrationType => choice_list(
            &CalibrationType::all(),
            now.autocompact.calibration_type,
            PreferenceChange::AutocompactCalibrationType,
        ),
        Setting::AutocompactCalibrationInterval => calibration_interval_choices(now),
        Setting::AutocompactHideDefer => switch(
            now.autocompact.hide_defer_advice,
            PreferenceChange::AutocompactHideDefer,
        ),
        Setting::TelemetryPanel => switch(now.telemetry_panel, PreferenceChange::TelemetryPanel),
        Setting::AutocompactTtl => [180, 300, 600, 1800, 86_400]
            .into_iter()
            .map(|secs| {
                let label = if secs >= 3_600 {
                    format!("{} h", secs / 3_600)
                } else {
                    format!("{} min", secs / MINUTE)
                };
                (
                    label,
                    PreferenceChange::AutocompactTtl(secs),
                    secs == now.autocompact.provider_ttl_secs,
                )
            })
            .collect(),
        Setting::AutocompactWarmMargin => [5_000, 10_000, 15_000, 25_000, 40_000]
            .into_iter()
            .map(|units| {
                (
                    format!("{}k wt", units / 1_000),
                    PreferenceChange::AutocompactWarmMargin(units),
                    units == now.autocompact.warm_min_savings_eq,
                )
            })
            .collect(),
        Setting::AutocompactColdMargin => [0, 2_000, 5_000, 10_000]
            .into_iter()
            .map(|units| {
                let label = if units == 0 {
                    "0 wt".to_owned()
                } else {
                    format!("{}k wt", units / 1_000)
                };
                (
                    label,
                    PreferenceChange::AutocompactColdMargin(units),
                    units == now.autocompact.cold_min_savings_eq,
                )
            })
            .collect(),
        Setting::AutocompactHorizon => [4, 6, 8, 12, 16]
            .into_iter()
            .map(|turns| {
                (
                    format!("{turns} turns"),
                    PreferenceChange::AutocompactHorizon(turns),
                    turns == now.autocompact.payback_turns,
                )
            })
            .collect(),
        Setting::AutocompactProvider(provider) => {
            let stored = now.autocompact.providers.get(&provider).copied();
            autocompact_mode_choices("default".to_owned(), stored, |value| {
                PreferenceChange::AutocompactProvider(provider, value)
            })
        }
        Setting::AutocompactAccount(index) => {
            let Some(account) = now.autocompact_accounts.get(index) else {
                return Vec::new();
            };
            let stored = now.autocompact.accounts.get(account).copied();
            autocompact_mode_choices("default".to_owned(), stored, |value| {
                PreferenceChange::AutocompactAccount(account.clone(), value)
            })
        }
        _ => Vec::new(),
    }
}

fn calibration_interval_choices(now: &Preferences) -> Vec<Choice> {
    let stored = now.autocompact.calibration_interval;
    let mut intervals = CalibrationInterval::PRESETS.to_vec();
    if !intervals.contains(&stored) {
        intervals.push(stored);
        intervals.sort_unstable();
    }
    intervals
        .into_iter()
        .map(|interval| {
            (
                interval.label(),
                PreferenceChange::AutocompactCalibrationInterval(interval),
                interval == stored,
            )
        })
        .collect()
}

/// Choices for an optional per-provider or per-account [`AutocompactMode`] override.
fn autocompact_mode_choices(
    inherit_label: String,
    stored: Option<AutocompactMode>,
    make_change: impl Fn(Option<AutocompactMode>) -> PreferenceChange,
) -> Vec<Choice> {
    [
        (inherit_label, None),
        ("native".to_owned(), Some(AutocompactMode::Native)),
        ("observe".to_owned(), Some(AutocompactMode::Observe)),
        ("adaptive".to_owned(), Some(AutocompactMode::Adaptive)),
    ]
    .into_iter()
    .map(|(label, value)| (label, make_change(value), value == stored))
    .collect()
}

fn known_models(now: &Preferences) -> Vec<String> {
    let mut keys: Vec<String> = MODEL_PRESETS.iter().map(|s| (*s).to_owned()).collect();
    let push_unique = |keys: &mut Vec<String>, candidate: &str| {
        if !keys.iter().any(|existing| existing == candidate) {
            keys.push(candidate.to_owned());
        }
    };
    for key in now.observed_models.keys() {
        push_unique(&mut keys, key);
    }
    for report in &now.calibration_reports {
        push_unique(&mut keys, &report.model_key);
    }
    for provider in REFRESHED {
        push_unique(&mut keys, &format!("{provider}/*"));
    }
    for key in now.autocompact.models.keys() {
        push_unique(&mut keys, key);
    }
    keys
}

/// Builds choices for a floating-point [`ModelProfileOverride`] field, keeping any hand-written value.
fn f64_model_choices(
    default_label: String,
    presets: &[f64],
    stored: Option<f64>,
    tol: f64,
    format_val: impl Fn(f64) -> String,
    make_change: impl Fn(Option<f64>) -> PreferenceChange,
) -> Vec<Choice> {
    let mut values: Vec<f64> = presets.to_vec();
    if let Some(custom) = stored
        && !values.iter().any(|&v| (v - custom).abs() < tol)
    {
        values.push(custom);
        values.sort_by(f64::total_cmp);
    }
    let mut choices = vec![(default_label, make_change(None), stored.is_none())];
    for value in values {
        let in_force = stored.is_some_and(|v| (v - value).abs() < tol);
        choices.push((format_val(value), make_change(Some(value)), in_force));
    }
    choices
}

/// Builds choices for an integer [`ModelProfileOverride`] field, keeping any hand-written value.
fn u64_model_choices(
    default_label: String,
    presets: &[u64],
    stored: Option<u64>,
    format_val: impl Fn(u64) -> String,
    make_change: impl Fn(Option<u64>) -> PreferenceChange,
) -> Vec<Choice> {
    let mut values: Vec<u64> = presets.to_vec();
    if let Some(custom) = stored
        && !values.contains(&custom)
    {
        values.push(custom);
        values.sort_unstable();
    }
    let mut choices = vec![(default_label, make_change(None), stored.is_none())];
    for value in values {
        choices.push((
            format_val(value),
            make_change(Some(value)),
            stored == Some(value),
        ));
    }
    choices
}

pub(super) fn parse_model_key(key: &str) -> (ProviderKind, Option<&str>) {
    match key.split_once('/') {
        Some((prov, model)) if let Ok(kind) = prov.parse::<ProviderKind>() => {
            let model_opt = (!model.is_empty() && model != "*").then_some(model);
            (kind, model_opt)
        }
        _ => (ProviderKind::Claude, Some(key)),
    }
}

fn resolved_model_profile(now: &Preferences, key: &str) -> ModelTelemetryProfile {
    let (provider, model) = parse_model_key(key);
    let base = default_model_profile(provider, model);
    now.autocompact
        .models
        .get(key)
        .map_or(base, |ovr| ovr.apply_to(&base))
}

#[allow(clippy::too_many_lines)]
fn model_choices(setting: Setting, now: &Preferences, model_key: &str) -> Vec<Choice> {
    if setting == Setting::ModelSelect {
        return known_models(now)
            .into_iter()
            .map(|key| {
                let in_force = key == model_key;
                (key.clone(), PreferenceChange::ModelReset(key), in_force)
            })
            .collect();
    }
    let ovr = now.autocompact.models.get(model_key);
    let eff = resolved_model_profile(now, model_key);
    let key = model_key.to_owned();
    let format_k = |tokens: u64| {
        if tokens >= 1_000_000 && tokens.is_multiple_of(1_000_000) {
            format!("{}M", tokens / 1_000_000)
        } else if tokens.is_multiple_of(1_000) {
            format!("{}k", tokens / 1_000)
        } else {
            format!("{tokens}")
        }
    };
    let format_ttl = |secs: u64| match secs {
        300 => "5 min".to_owned(),
        1_800 => "30 min".to_owned(),
        3_600 => "1 h".to_owned(),
        86_400 => "24 h".to_owned(),
        _ => format!("{secs}s"),
    };
    match setting {
        Setting::ModelMode => {
            autocompact_mode_choices("default".to_owned(), ovr.and_then(|o| o.mode), |v| {
                PreferenceChange::ModelMode(key.clone(), v)
            })
        }
        Setting::ModelContextWindow => u64_model_choices(
            format!("default ({}k)", eff.context_window / 1_000),
            &[100_000, 200_000, 272_000, 400_000, 1_000_000],
            ovr.and_then(|o| o.context_window),
            format_k,
            |v| PreferenceChange::ModelContextWindow(key.clone(), v),
        ),
        Setting::ModelCliff => u64_model_choices(
            eff.long_context_cliff.map_or_else(
                || "default (none)".to_owned(),
                |c| format!("default ({}k)", c / 1_000),
            ),
            &[100_000, 200_000, 272_000, 500_000],
            ovr.and_then(|o| o.long_context_cliff),
            format_k,
            |v| PreferenceChange::ModelCliff(key.clone(), v),
        ),
        Setting::ModelLongContextInputMult => f64_model_choices(
            format!("default ({:.1}x)", eff.long_context_input_mult),
            &[1.0, 1.5, 2.0, 5.0],
            ovr.and_then(|o| o.long_context_input_mult),
            1e-6,
            |v| format!("{v:.1}x"),
            |v| PreferenceChange::ModelLongContextInputMult(key.clone(), v),
        ),
        Setting::ModelLongContextOutputMult => f64_model_choices(
            format!("default ({:.1}x)", eff.long_context_output_mult),
            &[1.0, 1.5, 2.0, 5.0],
            ovr.and_then(|o| o.long_context_output_mult),
            1e-6,
            |v| format!("{v:.1}x"),
            |v| PreferenceChange::ModelLongContextOutputMult(key.clone(), v),
        ),
        Setting::ModelTtl => u64_model_choices(
            format!("default ({})", format_ttl(eff.cache_ttl_secs)),
            &[300, 1_800, 3_600, 86_400],
            ovr.and_then(|o| o.cache_ttl_secs),
            format_ttl,
            |v| PreferenceChange::ModelTtl(key.clone(), v),
        ),
        Setting::ModelMinCache => u64_model_choices(
            format!("default ({} tok)", eff.min_cache_tokens),
            &[1_024, 2_048, 4_096, 8_192],
            ovr.and_then(|o| o.min_cache_tokens),
            |tokens| format!("{tokens} tok"),
            |v| PreferenceChange::ModelMinCache(key.clone(), v),
        ),
        Setting::ModelReadWeight => f64_model_choices(
            format!("default ({:.2}x)", eff.read_weight),
            &[0.05, 0.10, 0.25, 0.50],
            ovr.and_then(|o| o.read_weight),
            1e-6,
            |w| format!("{w:.2}x"),
            |v| PreferenceChange::ModelReadWeight(key.clone(), v),
        ),
        Setting::ModelWriteWeight => f64_model_choices(
            format!("default ({:.2}x)", eff.write_weight),
            &[1.00, 1.25, 2.00, 2.50],
            ovr.and_then(|o| o.write_weight),
            1e-6,
            |w| format!("{w:.2}x"),
            |v| PreferenceChange::ModelWriteWeight(key.clone(), v),
        ),
        Setting::ModelOutputWeight => f64_model_choices(
            format!("default ({:.1}x)", eff.output_weight),
            &[2.0, 4.0, 5.0, 8.0],
            ovr.and_then(|o| o.output_weight),
            1e-6,
            |w| format!("{w:.1}x"),
            |v| PreferenceChange::ModelOutputWeight(key.clone(), v),
        ),
        Setting::ModelInputUsd => f64_model_choices(
            format!("default (${:.2}/M)", eff.input_usd_per_mtok),
            &[0.10, 0.50, 1.25, 2.00, 4.00, 8.00],
            ovr.and_then(|o| o.input_usd_per_mtok),
            1e-6,
            |usd| format!("${usd:.2}/M"),
            |v| PreferenceChange::ModelInputUsd(key.clone(), v),
        ),
        Setting::ModelOutputUsd => f64_model_choices(
            format!("default (${:.2}/M)", eff.output_usd_per_mtok),
            &[0.50, 0.60, 5.00, 10.00, 15.00, 20.00],
            ovr.and_then(|o| o.output_usd_per_mtok),
            1e-6,
            |usd| format!("${usd:.2}/M"),
            |v| PreferenceChange::ModelOutputUsd(key.clone(), v),
        ),
        Setting::ModelWarmMargin => f64_model_choices(
            format!("default ({:.0}k)", eff.warm_min_savings_eq / 1_000.0),
            &[5_000.0, 10_000.0, 15_000.0, 25_000.0, 40_000.0],
            ovr.and_then(|o| o.warm_min_savings_eq),
            1.0,
            |u| format!("{:.0}k wt", u / 1_000.0),
            |v| PreferenceChange::ModelWarmMargin(key.clone(), v),
        ),
        Setting::ModelColdMargin => f64_model_choices(
            format!("default ({:.0}k)", eff.cold_min_savings_eq / 1_000.0),
            &[0.0, 2_000.0, 5_000.0, 10_000.0],
            ovr.and_then(|o| o.cold_min_savings_eq),
            1.0,
            |u| format!("{:.0}k wt", u / 1_000.0),
            |v| PreferenceChange::ModelColdMargin(key.clone(), v),
        ),
        Setting::ModelHorizon => u64_model_choices(
            format!("default ({} turns)", eff.payback_turns),
            &[4, 6, 8, 12, 16],
            ovr.and_then(|o| o.payback_turns),
            |turns| format!("{turns} turns"),
            |v| PreferenceChange::ModelHorizon(key.clone(), v),
        ),
        Setting::ModelReset => vec![
            (
                "keep current".to_owned(),
                PreferenceChange::ModelReset(key.clone()),
                true,
            ),
            (
                "reset to defaults".to_owned(),
                PreferenceChange::ModelReset(key),
                false,
            ),
        ],
        _ => Vec::new(),
    }
}

/// A vertical list of choices for a single setting (`Up/Down` moves, `Enter` saves, `Esc` cancels).
#[derive(Debug, Clone)]
pub(super) struct ChoiceListState {
    pub(super) setting: Setting,
    pub(super) choices: Vec<Choice>,
    pub(super) cursor: usize,
}

/// What a key on this screen asks the event loop to do.
#[derive(Debug, Clone, PartialEq)]
pub(super) enum SettingsEffect {
    None,
    /// Return focus to the top tab bar.
    Back,
    Quit,
    Save(PreferenceChange),
    CalibrateAutocompact(AutocompactPreset),
    /// Open the Usage (telemetry) screen to inspect the local ledger.
    OpenTelemetry,
    /// Open the full Routing screen.
    OpenRouting,
    /// Open the Doctor diagnostics screen.
    OpenDoctor,
    /// Check GitHub for a newer toly release.
    CheckRelease,
    /// Install an available toly release tag.
    UpdateToly(String),
    /// Run built-in updaters for all discovered provider CLIs.
    UpdateProviders,
    /// Apply a background probe timer or shell integration setup step.
    ApplySetup(SetupOperation),
    /// Change an MCP server or skill from the Tools category.
    Tool(ToolChange),
}

/// Inline calibration diff confirmation state (no modal).
#[derive(Debug, Clone, Default)]
pub(super) struct CalibrationPreviewState {
    pub(super) scroll: usize,
    pub(super) confirm: bool,
}

/// Scrollable release update confirmation state (Cancel initially selected).
#[derive(Debug, Clone, Default)]
pub(super) struct UpdateConfirmState {
    pub(super) tag: String,
    pub(super) scroll: usize,
    pub(super) confirm: bool,
}

/// Active overlay or inline confirmation on the Settings screen.
#[derive(Debug, Clone, Default)]
pub(super) enum SettingsOverlay {
    #[default]
    None,
    Help,
    PrivacyInfo,
    CalibrationInline(CalibrationPreviewState),
    UpdateConfirm(UpdateConfirmState),
    ChoiceList(ChoiceListState),
    /// The words after `toly mcp add` or `toly skill add`, being typed.
    ToolInput {
        kind: ToolKind,
        input: TextInput,
    },
}

/// Page step when scrolling review panes (calibration diff or update review).
const CALIBRATION_PREVIEW_PAGE: usize = 6;

/// What the user has chosen on the settings screen.
#[derive(Debug, Clone, Default)]
pub(super) struct SettingsState {
    /// Absent until it is read, or when it cannot be.
    preferences: Option<Preferences>,
    tab: Tab,
    /// Whether the `Doctor` destination row at the end of the Settings index is selected.
    doctor_selected: bool,
    pane: SettingsPane,
    line: usize,
    model_cursor: usize,
    help_scroll: usize,
    calibration_max_scroll: Cell<Option<usize>>,
    update_max_scroll: Cell<Option<usize>>,
    maintenance: MaintenanceInfo,
    overlay: SettingsOverlay,
    notice: Option<String>,
    /// MCP servers and skills × CLI, for the Tools category.
    tools: ToolsView,
}

/// The place one step from `at` among `count`, wrapping around.
fn stepped(at: usize, count: usize, forward: bool) -> usize {
    if count == 0 {
        return 0;
    }
    (at + if forward { 1 } else { count - 1 }) % count
}

impl SettingsState {
    /// Starts the screen over, before the settings are read.
    pub(super) fn open(&mut self) {
        let maintenance = std::mem::take(&mut self.maintenance);
        *self = Self::default();
        self.maintenance = maintenance;
    }

    /// Opens Settings directly on a specific category (e.g., `/setup` -> `Background`, `/update` -> `Updates`).
    pub(in crate::tui) fn open_tab(&mut self, tab: Tab) {
        self.open();
        self.tab = tab;
        self.pane = SettingsPane::Items;
    }

    pub(in crate::tui) fn set_release_result(&mut self, result: Result<ReleaseCheck, String>) {
        self.maintenance.release = match result {
            Ok(check) if check.is_newer => ReleaseStatus::Available(check.latest),
            Ok(_) => ReleaseStatus::UpToDate,
            Err(err) => ReleaseStatus::Failed(err),
        };
    }

    pub(in crate::tui) fn set_provider_targets(&mut self, targets: Vec<ProviderUpdateTarget>) {
        self.maintenance.providers = targets;
    }

    pub(in crate::tui) fn set_setup_status(&mut self, status: SetupStatus) {
        if let Some(mins) = status.systemd_interval
            && let Some(pos) = TIMER_INTERVAL_PRESETS.iter().position(|&p| p == mins)
        {
            self.maintenance.timer_preset_idx = pos;
        }
        self.maintenance.setup = Some(status);
    }

    /// Returns the footer verb for the currently focused Settings row.
    pub(in crate::tui) fn selected_action(&self) -> &'static str {
        if self.pane == SettingsPane::Categories {
            return "Open";
        }
        match self.visible_settings().get(self.line).copied() {
            Some(
                Setting::ToolAddServer
                | Setting::ToolAddSkill
                | Setting::ToolSync
                | Setting::ToolServerCell { .. }
                | Setting::ToolSkillCell { .. },
            ) => "Configure",
            Some(
                Setting::RoutingOpenRow | Setting::PrivacyViewSent | Setting::PrivacyViewLedger,
            ) => "Open",
            _ => "Change",
        }
    }

    pub(in crate::tui) const fn captures_digits(&self) -> bool {
        !matches!(self.overlay, SettingsOverlay::None)
    }

    pub(super) fn show(&mut self, preferences: Preferences) {
        self.preferences = Some(preferences);
        let len = self.visible_settings().len();
        self.line = self.line.min(len.saturating_sub(1));
    }

    /// Replaces what the Tools category shows, keeping the cursor inside it.
    pub(in crate::tui) fn set_tools(&mut self, tools: ToolsView) {
        self.tools = tools;
        if self.tab == Tab::Tools {
            self.line = self
                .line
                .min(self.visible_settings().len().saturating_sub(1));
        }
    }

    pub(super) fn visible_settings(&self) -> Vec<Setting> {
        if self.tab == Tab::Tools {
            let mut rows = vec![
                Setting::ToolAddServer,
                Setting::ToolAddSkill,
                Setting::ToolSync,
            ];
            let prov_count = self.tools.providers.len();
            for item in 0..self.tools.servers.len() {
                for provider in 0..prov_count {
                    rows.push(Setting::ToolServerCell { item, provider });
                }
            }
            for item in 0..self.tools.skills.len() {
                for provider in 0..prov_count {
                    rows.push(Setting::ToolSkillCell { item, provider });
                }
            }
            return rows;
        }
        self.tab.lines(self.preferences.as_ref())
    }

    /// Details of a per-provider server or skill row behind `setting`, if it is one.
    pub(super) fn tool_cell_info(
        &self,
        setting: Setting,
    ) -> Option<(ToolKind, &str, ProviderKind, ToolCell)> {
        let (kind, item, prov_idx, rows) = match setting {
            Setting::ToolServerCell { item, provider } => {
                (ToolKind::Server, item, provider, &self.tools.servers)
            }
            Setting::ToolSkillCell { item, provider } => {
                (ToolKind::Skill, item, provider, &self.tools.skills)
            }
            _ => return None,
        };
        let row = rows.get(item)?;
        let &provider = self.tools.providers.get(prov_idx)?;
        let &cell = row.cells.get(prov_idx)?;
        Some((kind, row.name.as_str(), provider, cell))
    }

    /// Display name for a setting row, including `(provider)` for per-provider Tools cells.
    pub(super) fn row_label(&self, setting: Setting, now: Option<&Preferences>) -> String {
        if let Some((_, name, provider, _)) = self.tool_cell_info(setting) {
            return format!("{name} ({provider})");
        }
        setting.name(now)
    }

    /// Space / Enter on a named `(tool, provider)` row: turns it on or off for that CLI.
    fn toggle_tool(&mut self, setting: Setting) -> SettingsEffect {
        let Some((kind, name_str, provider, cell)) = self.tool_cell_info(setting) else {
            return SettingsEffect::None;
        };
        let name = name_str.to_owned();
        if cell == ToolCell::Own {
            self.notice = Some(format!(
                "{provider} has its own '{name}'; toly leaves it alone."
            ));
            return SettingsEffect::None;
        }
        SettingsEffect::Tool(ToolChange::Toggle {
            kind,
            name,
            provider,
            on: cell == ToolCell::Off,
        })
    }

    /// Keys while typing the words of an Add.
    fn handle_tool_input_key(&mut self, code: KeyCode, modifiers: KeyModifiers) -> SettingsEffect {
        let SettingsOverlay::ToolInput { kind, input } = &mut self.overlay else {
            return SettingsEffect::None;
        };
        match code {
            KeyCode::Esc => {
                self.overlay = SettingsOverlay::None;
                SettingsEffect::None
            }
            KeyCode::Enter => {
                let change = ToolChange::Add {
                    kind: *kind,
                    words: input.as_str().to_owned(),
                };
                self.overlay = SettingsOverlay::None;
                SettingsEffect::Tool(change)
            }
            _ => {
                input.handle_key(code, modifiers);
                SettingsEffect::None
            }
        }
    }

    const fn is_model_setting(setting: Setting) -> bool {
        matches!(
            setting,
            Setting::ModelSelect
                | Setting::ModelMode
                | Setting::ModelContextWindow
                | Setting::ModelCliff
                | Setting::ModelLongContextInputMult
                | Setting::ModelLongContextOutputMult
                | Setting::ModelTtl
                | Setting::ModelMinCache
                | Setting::ModelReadWeight
                | Setting::ModelWriteWeight
                | Setting::ModelOutputWeight
                | Setting::ModelInputUsd
                | Setting::ModelOutputUsd
                | Setting::ModelWarmMargin
                | Setting::ModelColdMargin
                | Setting::ModelHorizon
                | Setting::ModelReset
        )
    }

    /// Replaces the answer to the last choice.
    pub(super) fn set_notice(&mut self, notice: impl Into<String>) {
        self.notice = Some(notice.into());
    }

    /// Returns `true` when `setting` has no effect under the current parent toggle/mode.
    pub(super) fn is_setting_inactive(&self, setting: Setting, now: &Preferences) -> bool {
        self.disabled_reason(setting, now).is_some()
    }

    /// Plain-language explanation when `setting` has no effect or cannot be changed directly.
    pub(super) fn disabled_reason(&self, setting: Setting, now: &Preferences) -> Option<String> {
        match setting {
            Setting::AutocompactPreset
            | Setting::AutocompactCalibrationType
            | Setting::AutocompactCalibrationInterval
            | Setting::AutocompactHideDefer
            | Setting::AutocompactTtl
            | Setting::AutocompactWarmMargin
            | Setting::AutocompactColdMargin
            | Setting::AutocompactHorizon
                if now.autocompact.mode == AutocompactMode::Native =>
            {
                Some(
                    "Disabled: Autocompact mode is native (choose observe or adaptive in Autocompact)."
                        .to_owned(),
                )
            }
            Setting::StatuslineProvider(_)
            | Setting::StatuslineDirection
            | Setting::StatuslineStyle
            | Setting::StatuslineColor
            | Setting::StatuslineShowReset
            | Setting::StatuslineTelemetry
            | Setting::StatuslineTelemetryDetail
            | Setting::StatuslineTelemetryStyle
            | Setting::StatuslineCompactDiagnostics
            | Setting::StatuslineCompactSavings
            | Setting::StatuslineCompactBreakEven
            | Setting::StatuslineMetricEnabled(_)
            | Setting::StatuslineMetricStyle(_)
                if !now.statusline.enabled =>
            {
                Some(
                    "Disabled: Show status line is off (enable it in Status line).".to_owned(),
                )
            }
            Setting::StatuslineTelemetryDetail | Setting::StatuslineTelemetryStyle
                if !now.statusline.show_telemetry =>
            {
                Some("Disabled: Show summary is off (enable it in Status line).".to_owned())
            }
            Setting::StatuslineMetricStyle(metric)
                if !metric_effectively_enabled(metric, now) =>
            {
                Some(format!(
                    "Disabled: {} is off (enable it above before styling it).",
                    metric_plain_name(metric)
                ))
            }
            Setting::ToolServerCell { .. } | Setting::ToolSkillCell { .. } => {
                if let Some((_, name, provider, ToolCell::Own)) = self.tool_cell_info(setting) {
                    Some(format!(
                        "Disabled: {provider} owns '{name}' in its native config; toly leaves it alone."
                    ))
                } else {
                    None
                }
            }
            _ => None,
        }
    }

    /// Selected `<provider>/<model>` key in the autocompact model editor.
    fn selected_model_key(&self, now: &Preferences) -> String {
        let models = known_models(now);
        models
            .get(self.model_cursor.min(models.len().saturating_sub(1)))
            .cloned()
            .unwrap_or_else(|| MODEL_PRESETS[0].to_owned())
    }

    /// Model key and effective autocompact config, reflecting any highlighted chooser choice.
    pub(super) fn preview_autocompact(&self, now: &Preferences) -> (String, AutocompactSettings) {
        let mut model_key = self.selected_model_key(now);
        let mut preview = now.autocompact.clone();
        if let SettingsOverlay::ChoiceList(list) = &self.overlay {
            if list.setting == Setting::ModelSelect {
                let models = known_models(now);
                if let Some(key) = models.get(list.cursor) {
                    model_key.clone_from(key);
                }
            } else if let Some((_, change, _)) = list.choices.get(list.cursor) {
                let mut temp = AppConfig {
                    autocompact: preview,
                    ..AppConfig::default()
                };
                change.clone().apply(&mut temp);
                preview = temp.autocompact;
            }
        }
        (model_key, preview)
    }

    fn choices_for(&self, setting: Setting, now: &Preferences) -> Vec<Choice> {
        if setting == Setting::BackgroundTimerInterval {
            return TIMER_INTERVAL_PRESETS
                .iter()
                .enumerate()
                .map(|(idx, &mins)| {
                    (
                        format!("{mins}m"),
                        PreferenceChange::Mouse(false),
                        idx == self.maintenance.timer_preset_idx,
                    )
                })
                .collect();
        }
        if Self::is_model_setting(setting) {
            let key = self.selected_model_key(now);
            model_choices(setting, now, &key)
        } else {
            setting.choices(now)
        }
    }

    pub(super) fn setting_value(&self, setting: Setting, now: &Preferences) -> String {
        self.choices_for(setting, now)
            .into_iter()
            .find_map(|(label, _, in_force)| in_force.then_some(label))
            .unwrap_or_default()
    }

    fn handle_calibration_preview_key(&mut self, code: KeyCode) -> SettingsEffect {
        let max_scroll = self.calibration_max_scroll.get();
        let SettingsOverlay::CalibrationInline(modal) = &mut self.overlay else {
            return SettingsEffect::None;
        };
        match code {
            KeyCode::Esc | KeyCode::Char('q') => {
                self.overlay = SettingsOverlay::None;
            }
            KeyCode::Left
            | KeyCode::Right
            | KeyCode::Char('h' | 'l')
            | KeyCode::Tab
            | KeyCode::BackTab => {
                modal.confirm = !modal.confirm;
            }
            KeyCode::Down | KeyCode::Char('j') => {
                let next = modal.scroll.saturating_add(1);
                modal.scroll = max_scroll.map_or(next, |max| next.min(max));
            }
            KeyCode::PageDown => {
                let next = modal.scroll.saturating_add(CALIBRATION_PREVIEW_PAGE);
                modal.scroll = max_scroll.map_or(next, |max| next.min(max));
            }
            KeyCode::Up | KeyCode::Char('k') => {
                let cur = max_scroll.map_or(modal.scroll, |max| modal.scroll.min(max));
                modal.scroll = cur.saturating_sub(1);
            }
            KeyCode::PageUp => {
                let cur = max_scroll.map_or(modal.scroll, |max| modal.scroll.min(max));
                modal.scroll = cur.saturating_sub(CALIBRATION_PREVIEW_PAGE);
            }
            KeyCode::Home => modal.scroll = 0,
            KeyCode::End => {
                if let Some(max) = max_scroll {
                    modal.scroll = max;
                }
            }
            KeyCode::Enter => {
                let confirm = modal.confirm;
                self.overlay = SettingsOverlay::None;
                if confirm && let Some(preferences) = &self.preferences {
                    return SettingsEffect::CalibrateAutocompact(preferences.autocompact.preset);
                }
            }
            _ => {}
        }
        SettingsEffect::None
    }

    fn handle_update_confirm_key(&mut self, code: KeyCode) -> SettingsEffect {
        let max_scroll = self.update_max_scroll.get();
        let SettingsOverlay::UpdateConfirm(modal) = &mut self.overlay else {
            return SettingsEffect::None;
        };
        match code {
            KeyCode::Esc | KeyCode::Char('q') => {
                self.overlay = SettingsOverlay::None;
            }
            KeyCode::Tab
            | KeyCode::BackTab
            | KeyCode::Left
            | KeyCode::Right
            | KeyCode::Char('h' | 'l') => {
                modal.confirm = !modal.confirm;
            }
            KeyCode::Down | KeyCode::Char('j') => {
                if let Some(max) = max_scroll
                    && modal.scroll < max
                {
                    modal.scroll += 1;
                } else if max_scroll.is_none() || max_scroll == Some(0) {
                    modal.confirm = !modal.confirm;
                }
            }
            KeyCode::Up | KeyCode::Char('k') => {
                if modal.scroll > 0 {
                    modal.scroll -= 1;
                } else {
                    modal.confirm = !modal.confirm;
                }
            }
            KeyCode::PageDown => {
                let next = modal.scroll.saturating_add(CALIBRATION_PREVIEW_PAGE);
                modal.scroll = max_scroll.map_or(next, |max| next.min(max));
            }
            KeyCode::PageUp => {
                let cur = max_scroll.map_or(modal.scroll, |max| modal.scroll.min(max));
                modal.scroll = cur.saturating_sub(CALIBRATION_PREVIEW_PAGE);
            }
            KeyCode::Home => modal.scroll = 0,
            KeyCode::End => {
                if let Some(max) = max_scroll {
                    modal.scroll = max;
                }
            }
            KeyCode::Enter => {
                let confirmed = modal.confirm;
                let chosen_tag = modal.tag.clone();
                self.overlay = SettingsOverlay::None;
                if confirmed {
                    return SettingsEffect::UpdateToly(chosen_tag);
                }
            }
            _ => {}
        }
        SettingsEffect::None
    }

    fn handle_choice_list_key(&mut self, code: KeyCode) -> SettingsEffect {
        let SettingsOverlay::ChoiceList(list) = &mut self.overlay else {
            return SettingsEffect::None;
        };
        let count = list.choices.len();
        match code {
            KeyCode::Down | KeyCode::Char('j' | 'l') | KeyCode::Tab | KeyCode::Right => {
                list.cursor = stepped(list.cursor, count, true);
            }
            KeyCode::Up | KeyCode::Char('k') | KeyCode::BackTab => {
                list.cursor = stepped(list.cursor, count, false);
            }
            KeyCode::Home => list.cursor = 0,
            KeyCode::End => list.cursor = count.saturating_sub(1),
            KeyCode::Esc | KeyCode::Left | KeyCode::Char('h' | 'q') => {
                self.overlay = SettingsOverlay::None;
            }
            KeyCode::Enter | KeyCode::Char(' ') => {
                let setting = list.setting;
                let cursor = list.cursor;
                if setting == Setting::ModelSelect {
                    self.model_cursor = cursor;
                    self.overlay = SettingsOverlay::None;
                    return SettingsEffect::None;
                }
                if setting == Setting::BackgroundTimerInterval {
                    let max_idx = TIMER_INTERVAL_PRESETS.len().saturating_sub(1);
                    self.maintenance.timer_preset_idx = cursor.min(max_idx);
                    self.overlay = SettingsOverlay::None;
                    return SettingsEffect::None;
                }
                let picked = list
                    .choices
                    .get(cursor)
                    .filter(|(.., in_force)| !in_force)
                    .map(|(_, change, _)| change.clone());
                self.overlay = SettingsOverlay::None;
                if let Some(change) = picked {
                    return SettingsEffect::Save(change);
                }
            }
            _ => {}
        }
        SettingsEffect::None
    }

    /// Handles one key.
    pub(super) fn handle_key(&mut self, code: KeyCode, modifiers: KeyModifiers) -> SettingsEffect {
        if modifiers.contains(KeyModifiers::CONTROL) {
            return if code == KeyCode::Char('c') {
                SettingsEffect::Quit
            } else {
                SettingsEffect::None
            };
        }
        let closes = matches!(code, KeyCode::Char('q') | KeyCode::Esc);
        match &self.overlay {
            SettingsOverlay::Help => {
                if closes || code == KeyCode::Char('?') {
                    self.overlay = SettingsOverlay::None;
                } else {
                    match code {
                        KeyCode::Down | KeyCode::Char('j') => {
                            self.help_scroll = self.help_scroll.saturating_add(1);
                        }
                        KeyCode::Up | KeyCode::Char('k') => {
                            self.help_scroll = self.help_scroll.saturating_sub(1);
                        }
                        KeyCode::PageDown => {
                            self.help_scroll =
                                self.help_scroll.saturating_add(CALIBRATION_PREVIEW_PAGE);
                        }
                        KeyCode::PageUp => {
                            self.help_scroll =
                                self.help_scroll.saturating_sub(CALIBRATION_PREVIEW_PAGE);
                        }
                        KeyCode::Home => self.help_scroll = 0,
                        _ => {}
                    }
                }
                return SettingsEffect::None;
            }
            SettingsOverlay::PrivacyInfo => {
                if closes || code == KeyCode::Enter {
                    self.overlay = SettingsOverlay::None;
                }
                return SettingsEffect::None;
            }
            SettingsOverlay::CalibrationInline(_) => {
                return self.handle_calibration_preview_key(code);
            }
            SettingsOverlay::UpdateConfirm(_) => {
                return self.handle_update_confirm_key(code);
            }
            SettingsOverlay::ChoiceList(_) => return self.handle_choice_list_key(code),
            SettingsOverlay::ToolInput { .. } => {
                return self.handle_tool_input_key(code, modifiers);
            }
            SettingsOverlay::None => {}
        }
        if code == KeyCode::Char('q') {
            return SettingsEffect::Quit;
        }
        if code == KeyCode::Char('?') {
            self.help_scroll = 0;
            self.overlay = SettingsOverlay::Help;
            return SettingsEffect::None;
        }
        match self.pane {
            SettingsPane::Categories => self.handle_category_key(code),
            SettingsPane::Items => self.handle_item_key(code),
        }
    }

    fn index_cursor(&self) -> usize {
        if self.doctor_selected {
            Tab::ALL.len()
        } else {
            Tab::ALL
                .iter()
                .position(|tab| *tab == self.tab)
                .unwrap_or_default()
        }
    }

    fn set_index_cursor(&mut self, index: usize) {
        if index >= Tab::ALL.len() {
            self.doctor_selected = true;
        } else {
            self.doctor_selected = false;
            self.tab = Tab::ALL[index];
        }
        self.line = 0;
        self.notice = None;
    }

    fn handle_category_key(&mut self, code: KeyCode) -> SettingsEffect {
        match code {
            KeyCode::Down | KeyCode::Char('j') | KeyCode::Tab => self.switch_tab(true),
            KeyCode::Up | KeyCode::Char('k') | KeyCode::BackTab => self.switch_tab(false),
            KeyCode::Home => self.set_index_cursor(0),
            KeyCode::End => self.set_index_cursor(Tab::ALL.len()),
            KeyCode::Right | KeyCode::Char('l') | KeyCode::Enter => {
                if self.doctor_selected {
                    return SettingsEffect::OpenDoctor;
                }
                if self.tab == Tab::Routing {
                    return SettingsEffect::OpenRouting;
                }
                self.pane = SettingsPane::Items;
            }
            KeyCode::Left | KeyCode::Char('h') | KeyCode::Esc => return SettingsEffect::Back,
            _ => {}
        }
        SettingsEffect::None
    }

    fn handle_item_key(&mut self, code: KeyCode) -> SettingsEffect {
        match code {
            KeyCode::Esc | KeyCode::Left | KeyCode::Char('h') => {
                self.pane = SettingsPane::Categories;
                self.notice = None;
                SettingsEffect::None
            }
            KeyCode::Home => {
                self.line = 0;
                self.notice = None;
                SettingsEffect::None
            }
            KeyCode::End => {
                self.line = self.visible_settings().len().saturating_sub(1);
                self.notice = None;
                SettingsEffect::None
            }
            KeyCode::Down | KeyCode::Char('j') | KeyCode::Tab => {
                let count = self.visible_settings().len();
                self.line = stepped(self.line, count, true);
                self.notice = None;
                SettingsEffect::None
            }
            KeyCode::Up | KeyCode::Char('k') | KeyCode::BackTab => {
                let count = self.visible_settings().len();
                self.line = stepped(self.line, count, false);
                self.notice = None;
                SettingsEffect::None
            }
            KeyCode::Right | KeyCode::Char('l') => {
                self.notice = None;
                SettingsEffect::None
            }
            KeyCode::Char(' ') | KeyCode::Enter => self.activate_selected(),
            _ => SettingsEffect::None,
        }
    }

    fn switch_tab(&mut self, forward: bool) {
        let count = Tab::ALL.len() + 1;
        let next = stepped(self.index_cursor(), count, forward);
        self.set_index_cursor(next);
    }

    fn activate_button(&mut self, setting: Setting) -> SettingsEffect {
        self.notice = None;
        match setting {
            Setting::AutocompactActionsRow => {
                self.calibration_max_scroll.set(None);
                self.overlay = SettingsOverlay::CalibrationInline(CalibrationPreviewState {
                    scroll: 0,
                    confirm: false,
                });
                SettingsEffect::None
            }
            Setting::PrivacyViewSent => {
                self.overlay = SettingsOverlay::PrivacyInfo;
                SettingsEffect::None
            }
            Setting::PrivacyViewLedger => SettingsEffect::OpenTelemetry,
            Setting::RoutingOpenRow => SettingsEffect::OpenRouting,
            Setting::UpdatesActionsRow => match &self.maintenance.release {
                ReleaseStatus::Checking => SettingsEffect::None,
                ReleaseStatus::Available(tag) => {
                    self.update_max_scroll.set(None);
                    self.overlay = SettingsOverlay::UpdateConfirm(UpdateConfirmState {
                        tag: tag.clone(),
                        scroll: 0,
                        confirm: false,
                    });
                    SettingsEffect::None
                }
                ReleaseStatus::Idle | ReleaseStatus::UpToDate | ReleaseStatus::Failed(_) => {
                    self.maintenance.release = ReleaseStatus::Checking;
                    SettingsEffect::CheckRelease
                }
            },
            Setting::ProviderUpdatesRow => SettingsEffect::UpdateProviders,
            Setting::BackgroundInstallTimer => {
                let mins = self.maintenance.selected_timer_minutes();
                SettingsEffect::ApplySetup(SetupOperation::InstallTimer(mins))
            }
            Setting::BackgroundEnableTimer => {
                SettingsEffect::ApplySetup(SetupOperation::EnableTimer)
            }
            Setting::BackgroundInstallShell => {
                SettingsEffect::ApplySetup(SetupOperation::InstallShell)
            }
            Setting::BackgroundInstallCompletion => {
                SettingsEffect::ApplySetup(SetupOperation::InstallCompletion)
            }
            _ => SettingsEffect::None,
        }
    }

    /// `Space` / `Enter` toggles booleans, runs actions, or opens a vertical choice list.
    fn activate_selected(&mut self) -> SettingsEffect {
        let Some(preferences) = &self.preferences else {
            return SettingsEffect::None;
        };
        let Some(setting) = self.visible_settings().get(self.line).copied() else {
            return SettingsEffect::None;
        };
        self.notice = None;
        match setting {
            Setting::ToolAddServer => {
                self.overlay = SettingsOverlay::ToolInput {
                    kind: ToolKind::Server,
                    input: TextInput::default(),
                };
                return SettingsEffect::None;
            }
            Setting::ToolAddSkill => {
                self.overlay = SettingsOverlay::ToolInput {
                    kind: ToolKind::Skill,
                    input: TextInput::default(),
                };
                return SettingsEffect::None;
            }
            Setting::ToolSync => return SettingsEffect::Tool(ToolChange::Sync),
            Setting::ToolServerCell { .. } | Setting::ToolSkillCell { .. } => {
                return self.toggle_tool(setting);
            }
            Setting::AutocompactActionsRow
            | Setting::PrivacyViewSent
            | Setting::PrivacyViewLedger
            | Setting::RoutingOpenRow
            | Setting::UpdatesActionsRow
            | Setting::ProviderUpdatesRow
            | Setting::BackgroundInstallTimer
            | Setting::BackgroundEnableTimer
            | Setting::BackgroundInstallShell
            | Setting::BackgroundInstallCompletion => {
                return self.activate_button(setting);
            }
            _ if setting.is_boolean() => {
                let choices = self.choices_for(setting, preferences);
                return cycle_choices(&choices, true);
            }
            _ => {}
        }
        let choices = self.choices_for(setting, preferences);
        if choices.is_empty() {
            return SettingsEffect::None;
        }
        let cursor = choices
            .iter()
            .position(|(.., in_force)| *in_force)
            .unwrap_or_default();
        self.overlay = SettingsOverlay::ChoiceList(ChoiceListState {
            setting,
            choices,
            cursor,
        });
        SettingsEffect::None
    }
}

/// Whether `metric` currently resolves to enabled under `now.statusline`.
const fn metric_effectively_enabled(metric: TelemetryMetric, now: &Preferences) -> bool {
    let resolved = now.statusline.effective_telemetry_metrics();
    match metric {
        TelemetryMetric::Hit => resolved.hit.enabled,
        TelemetryMetric::Ctx => resolved.ctx.enabled,
        TelemetryMetric::Tokens => resolved.tokens.enabled,
        TelemetryMetric::Cost => resolved.cost.enabled,
        TelemetryMetric::Ttft => resolved.ttft.enabled,
        TelemetryMetric::Turns => resolved.turns.enabled,
        TelemetryMetric::CompactWarning => resolved.compact_warning.enabled,
    }
}

/// Steps to the next or previous choice relative to the active choice.
fn cycle_choices(choices: &[Choice], forward: bool) -> SettingsEffect {
    if choices.len() < 2 {
        return SettingsEffect::None;
    }
    let current = choices
        .iter()
        .position(|(.., in_force)| *in_force)
        .unwrap_or_default();
    let next = stepped(current, choices.len(), forward);
    choices
        .get(next)
        .map_or(SettingsEffect::None, |(_, change, _)| {
            SettingsEffect::Save(change.clone())
        })
}
