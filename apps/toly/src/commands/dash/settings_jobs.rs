//! Owned background job factories for Settings and maintenance scans and mutations.

use crate::app::App;
use crate::commands::dash::location::shorten_home;
use crate::ops::autocompact::{
    CALIBRATION_SCAN_SESSIONS, CalibrationApplyOutcome, CalibrationBatchReport, calibrate_all,
    calibrate_and_apply_owned,
};
use crate::ops::providers::{ProviderUpdateTarget, discover_update_targets_for};
use crate::ops::setup::{SetupOperation, SetupOutcome, SetupStatus, apply_setup_owned};
use crate::ops::tools::{self, ToolChange, ToolKind, ToolsView};
use crate::tui::{PreferenceChange, Preferences, UiOptions};
use anyhow::{Context, Result};
use std::env;
use toly_store::{AppConfig, RuntimeState, TelemetryStore, XdgPaths};

/// Fast non-blocking preferences view from in-memory `config` and cached calibration.
pub(in crate::commands::dash) fn cached_preferences(
    config: &AppConfig,
    calibration_cache: Option<&CalibrationBatchReport>,
) -> Preferences {
    let reports = calibration_cache
        .filter(|cached| cached.preset == config.autocompact.preset)
        .map_or_default(|cached| cached.models.clone());
    Preferences::of(config).with_calibration_reports(reports)
}

/// Scans `config.toml`, `telemetry.json`, and empirical calibration off the input thread.
pub(in crate::commands::dash) fn scan_preferences(
    paths: &XdgPaths,
    existing_cache: Option<CalibrationBatchReport>,
) -> Result<(Preferences, Option<CalibrationBatchReport>)> {
    let config = AppConfig::load(&paths.config_file).context("failed to load config.toml")?;
    let observed = TelemetryStore::load(&paths.telemetry_file).map_or_default(|store| store.models);
    let preset = config.autocompact.preset;
    let calibration_cache = match existing_cache {
        Some(cached) if cached.preset == preset => cached,
        _ => calibrate_all(&config, paths, preset, None, CALIBRATION_SCAN_SESSIONS),
    };
    let reports = calibration_cache.models.clone();
    let preferences = Preferences::of(&config)
        .with_observed_models(observed)
        .with_calibration_reports(reports);
    Ok((preferences, Some(calibration_cache)))
}

/// Applies one preference change under `config.lock` without writing stale whole `App` state.
pub(in crate::commands::dash) fn save_preference(
    paths: &XdgPaths,
    change: &PreferenceChange,
) -> Result<(UiOptions, Option<AppConfig>)> {
    let (config, ()) =
        AppConfig::update_locked(&paths.config_file, |cfg| change.clone().apply(cfg))
            .with_context(|| format!("failed to save {}", paths.config_file.display()))?;
    let ui_options = UiOptions::resolve(&config, |name| env::var_os(name));
    Ok((ui_options, Some(config)))
}

/// Runs calibration and atomically persists calibrated overrides off the input thread.
pub(in crate::commands::dash) fn calibrate_and_save(
    config: &AppConfig,
    paths: &XdgPaths,
    preset: toly_core::AutocompactPreset,
) -> Result<(
    CalibrationApplyOutcome,
    Option<CalibrationBatchReport>,
    Option<AppConfig>,
)> {
    let (updated, report, outcome) = calibrate_and_apply_owned(config, paths, preset)?;
    Ok((outcome, Some(report), Some(updated)))
}

/// Discovers installed provider CLI updaters using owned path and accounts.
pub(in crate::commands::dash) fn scan_provider_targets(
    home_dir: &std::path::Path,
    accounts: &[toly_core::AccountConfig],
) -> Vec<ProviderUpdateTarget> {
    discover_update_targets_for(home_dir, accounts, None)
}

/// Inspects `systemd --user` timer and shell integration files off the input thread.
pub(in crate::commands::dash) fn scan_setup_status(
    config: AppConfig,
    paths: XdgPaths,
) -> Result<SetupStatus> {
    let home = paths.home_dir.clone();
    let mut status = SetupStatus::inspect_owned(config, paths)?;
    for item in status
        .shell_installed
        .iter_mut()
        .chain(&mut status.completion_installed)
    {
        *item = shorten_home(item, &home);
    }
    Ok(status)
}

/// Runs one setup operation off the input thread.
pub(in crate::commands::dash) fn run_setup_operation(
    config: AppConfig,
    paths: XdgPaths,
    operation: SetupOperation,
) -> Result<SetupOutcome> {
    apply_setup_owned(config, paths, operation)
}

/// Scans MCP servers and skills off the input thread.
pub(in crate::commands::dash) fn scan_tools(
    paths: &XdgPaths,
    fallback_config: &AppConfig,
) -> Result<ToolsView> {
    tools::read_owned(paths, fallback_config)
}

/// Runs one Tools change off the input thread against fresh config and runtime state.
pub(in crate::commands::dash) fn apply_tool_change(
    paths: XdgPaths,
    fallback_config: AppConfig,
    change: &ToolChange,
) -> Result<String> {
    let config = AppConfig::load(&paths.config_file).unwrap_or(fallback_config);
    let state = RuntimeState::load(&paths.state_file).unwrap_or_default();
    let mut app = App {
        paths,
        config,
        state,
    };
    let ToolChange::Add { kind, words } = change else {
        return tools::apply(&app, change);
    };
    let words = tools::add_words(*kind, words)?;
    let mut out = Vec::new();
    match kind {
        ToolKind::Server => crate::commands::mcp::run_words(&mut app, &words, &mut out)?,
        ToolKind::Skill => crate::commands::skill::run_words(&mut app, &words, &mut out)?,
    }
    Ok(tools::summary(&String::from_utf8_lossy(&out)))
}
