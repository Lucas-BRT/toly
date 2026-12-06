//! The status line toly gives Claude Code, `agy`, Codex, Copilot and `OpenCode`, when asked to:
//! it records live quota where the provider reports it and shows the user's own status line
//! as if toly were not there.

mod codex;
pub(crate) mod format;

pub(crate) use codex::{CODEX_COMMAND_NAME, CodexStatusline, codex_profile_line};
use format::{LimitNotice, StatusLineModel, account_coat_rgb};
use toly_mascot::ColorMode;

use anyhow::{Context, Result};
use chrono::{DateTime, Utc};
use serde_json::{Map, Value, json};
use std::fs;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use toly_core::{AccountConfig, AccountId, AccountRouter, ModelBucket, ProviderKind, QuotaWindow};
use toly_providers::AdapterRegistry;
use toly_store::{AppConfig, RuntimeState, XdgPaths};
use toly_usage::{AgyStatusLine, CopilotStatusLine, parse_agy_statusline, parse_claude_statusline};

/// Hidden command Claude Code, `agy` and Copilot run as their status line.
pub(crate) const COMMAND_NAME: &str = "__statusline";
/// Hidden command `OpenCode`'s TUI plugin runs to read the formatted status line JSON.
pub(crate) const JSON_COMMAND_NAME: &str = "__statusline-json";
/// Environment variable recording when a `toly`-launched CLI session started (RFC3339).
pub(crate) const ENV_SESSION_STARTED_AT: &str = "TOLY_SESSION_STARTED_AT";
/// Claude Code option that adds settings to one session.
const SETTINGS_OPTION: &str = "--settings";
/// Settings key of the status line.
const STATUS_LINE_KEY: &str = "statusLine";
/// Largest input read; Claude Code sends a few kilobytes.
const MAX_INPUT: u64 = 1024 * 1024;
/// The directory of Claude Code settings in a project and in the home directory.
const SETTINGS_DIR: &str = ".claude";
const SETTINGS_FILE: &str = "settings.json";
const LOCAL_SETTINGS_FILE: &str = "settings.local.json";

/// Where the user may have configured a status line, the one Claude Code would use first.
fn settings_files(paths: &XdgPaths, account: &AccountConfig, project: &Path) -> Vec<PathBuf> {
    let profile = AdapterRegistry
        .adapter_for(account.provider)
        .build_environment(account, &paths.profiles_dir)
        .profile_dir;
    let mut files = vec![
        project.join(SETTINGS_DIR).join(LOCAL_SETTINGS_FILE),
        project.join(SETTINGS_DIR).join(SETTINGS_FILE),
        profile.join(SETTINGS_FILE),
    ];
    // Everything but the login is shared unless the account asks for isolation.
    if !account.isolate_tools {
        files.push(paths.home_dir.join(SETTINGS_DIR).join(SETTINGS_FILE));
    }
    files
}

/// The status line settings the user chose. A file that cannot be read is passed over,
/// as is a status line that is toly's own.
fn users_status_line(files: &[PathBuf]) -> Option<Map<String, Value>> {
    files.iter().find_map(|file| {
        let text = fs::read_to_string(file).ok()?;
        let settings: Value = serde_json::from_str(&text).ok()?;
        let line = settings[STATUS_LINE_KEY].as_object()?;
        let command = line.get("command")?.as_str()?;
        (!command.contains(COMMAND_NAME)).then(|| line.clone())
    })
}

/// `arguments` with toly's status line added for this session, keeping the user's other
/// status line options; `None` when the user passes settings of their own.
pub(crate) fn add_bridge(
    toly: &Path,
    paths: &XdgPaths,
    account: &AccountConfig,
    project: &Path,
    arguments: &[String],
) -> Result<Option<Vec<String>>> {
    let own_settings = arguments.iter().any(|argument| {
        argument
            .strip_prefix(SETTINGS_OPTION)
            .is_some_and(|rest| rest.is_empty() || rest.starts_with('='))
    });
    if own_settings {
        return Ok(None);
    }
    let command = bridge_command(toly, &account.id)?;
    let mut line = users_status_line(&settings_files(paths, account, project)).unwrap_or_default();
    line.insert("type".to_owned(), json!("command"));
    line.insert("command".to_owned(), json!(command));
    let settings = json!({ STATUS_LINE_KEY: line }).to_string();
    let mut added = vec![SETTINGS_OPTION.to_owned(), settings];
    added.extend_from_slice(arguments);
    Ok(Some(added))
}

/// The shell command that runs the bridge for `account`.
pub(crate) fn bridge_command(toly: &Path, account: &AccountId) -> Result<String> {
    let toly = toly.to_str().context("the toly path is not valid UTF-8")?;
    shlex::try_join([toly, COMMAND_NAME, account.as_str()])
        .context("cannot quote the status line command")
}

/// The status line entry of an `agy` account's profile.
pub(crate) fn agy_profile_line(paths: &XdgPaths, account: &AccountConfig) -> AgyStatusLine {
    let profile = AdapterRegistry
        .adapter_for(account.provider)
        .build_environment(account, &paths.profiles_dir);
    AgyStatusLine::new(&profile.profile_dir, &profile.state_root(), COMMAND_NAME)
}

/// The status line entry of a Copilot account's profile (`$COPILOT_HOME/settings.json`).
pub(crate) fn copilot_profile_line(paths: &XdgPaths, account: &AccountConfig) -> CopilotStatusLine {
    let profile = AdapterRegistry
        .adapter_for(account.provider)
        .build_environment(account, &paths.profiles_dir);
    CopilotStatusLine::new(&profile.profile_dir, COMMAND_NAME)
}

/// The TUI status line plugin manager of an `OpenCode` account's profile.
pub(crate) fn opencode_profile_line(
    paths: &XdgPaths,
    account: &AccountConfig,
) -> toly_usage::OpencodeStatusLine {
    let profile = AdapterRegistry
        .adapter_for(account.provider)
        .build_environment(account, &paths.profiles_dir);
    toly_usage::OpencodeStatusLine::new(&profile.profile_dir, &profile.state_root())
}

/// What one status line call reported, and the command the user wants shown.
struct Report {
    windows: Vec<QuotaWindow>,
    users_command: Option<String>,
    session_id: Option<String>,
    transcript_path: Option<PathBuf>,
}

impl Report {
    /// `None` for a provider without a status line bridge.
    fn read(paths: &XdgPaths, account: &AccountConfig, input: &[u8]) -> Option<Self> {
        let reported: Value = serde_json::from_slice(input).unwrap_or_default();
        let session_id = reported["session_id"]
            .as_str()
            .or_else(|| reported["conversation_id"].as_str())
            .or_else(|| reported["sessionId"].as_str())
            .or_else(|| reported["session"]["id"].as_str())
            .filter(|id| !id.is_empty())
            .map(str::to_owned);
        let transcript_path = reported["transcript_path"]
            .as_str()
            .filter(|path| !path.is_empty())
            .map(PathBuf::from);
        match account.provider {
            ProviderKind::Claude => {
                let project = reported["workspace"]["project_dir"]
                    .as_str()
                    .or_else(|| reported["cwd"].as_str())
                    .unwrap_or(".");
                let files = settings_files(paths, account, Path::new(project));
                let users_command = users_status_line(&files)
                    .and_then(|line| Some(line.get("command")?.as_str()?.to_owned()));
                Some(Self {
                    windows: parse_claude_statusline(&reported),
                    users_command,
                    session_id,
                    transcript_path,
                })
            }
            ProviderKind::Agy => Some(Self {
                windows: parse_agy_statusline(&reported),
                users_command: agy_profile_line(paths, account).users_command(),
                session_id,
                transcript_path,
            }),
            ProviderKind::Copilot => Some(Self {
                windows: Vec::new(),
                users_command: copilot_profile_line(paths, account).users_command(),
                session_id,
                transcript_path,
            }),
            _ => None,
        }
    }

    fn scope(&self, started_at: Option<DateTime<Utc>>) -> SessionScope<'_> {
        SessionScope {
            session_id: self.session_id.as_deref(),
            transcript_path: self.transcript_path.as_deref(),
            started_at,
        }
    }
}

/// Shows the status line of one session of an account and records what it reports.
#[derive(Debug, clap::Args)]
pub struct Statusline {
    account: AccountId,
}

impl Statusline {
    /// Runs as a status line. It loads only what it needs and writes nothing
    /// else, because it runs after every response.
    ///
    /// Returns the exit code of the user's status line.
    ///
    /// # Errors
    ///
    /// Returns an error if the input, the configuration or the user's command fails.
    pub(crate) fn run(&self, out: &mut dyn Write) -> Result<i32> {
        let mut input = Vec::new();
        std::io::stdin()
            .take(MAX_INPUT)
            .read_to_end(&mut input)
            .context("failed to read the status line input")?;
        let paths = XdgPaths::from_env().context("failed to resolve XDG directories")?;
        let config = AppConfig::load(&paths.config_file)
            .with_context(|| format!("failed to load {}", paths.config_file.display()))?;
        let (account, report) = config
            .accounts
            .iter()
            .find(|account| account.id == self.account)
            .and_then(|account| Some((account, Report::read(&paths, account, &input)?)))
            .with_context(|| format!("no status line for account '{}'", self.account))?;
        let now = Utc::now();
        let mut recorded = false;
        let (changed, state) = if config.effective_statusline().enabled_for(account.provider) {
            match record(
                &paths.state_file,
                &account.id,
                account.provider,
                &report.windows,
                now,
            ) {
                Ok(outcome) => {
                    recorded = true;
                    (outcome.changed, Some(outcome.state))
                }
                Err(error) => {
                    tracing::debug!(account = %account.id, %error, "status line quota not saved");
                    (false, None)
                }
            }
        } else {
            let state = report
                .windows
                .iter()
                .any(|window| window.is_exhausted_at(now))
                .then(|| RuntimeState::load(&paths.state_file).ok())
                .flatten();
            (false, state)
        };
        let code = if let Some(command) = &report.users_command {
            show(command, &input)?
        } else {
            let notice_windows = recorded
                .then(|| {
                    state
                        .as_ref()
                        .and_then(|runtime| runtime.status_for(&account.id))
                        .map(|status| status.windows.as_slice())
                })
                .flatten()
                .unwrap_or(&report.windows);
            writeln!(
                out,
                "{}",
                own_line(&OwnLineContext {
                    paths: &paths,
                    config: &config,
                    account,
                    windows: &report.windows,
                    notice_windows,
                    scope: report.scope(session_started_at_from_env()),
                    state: state.as_ref(),
                    now,
                })
            )?;
            0
        };
        if changed {
            let _ = crate::ops::telemetry::collect_telemetry_for(
                &config,
                &paths,
                Some(&account.id),
                crate::ops::telemetry::default_max_sessions(),
            );
        }
        Ok(code)
    }
}

/// Prints the formatted status line JSON payload for `account` (used by the `OpenCode` plugin).
#[derive(Debug, clap::Args)]
pub struct StatuslineJson {
    account: AccountId,
    /// Optional explicit `config.toml` path (used when `OpenCode` runs under a fake `HOME`).
    #[arg(long)]
    config: Option<PathBuf>,
    /// Optional explicit `state.json` path (used when `OpenCode` runs under a fake `HOME`).
    #[arg(long)]
    state: Option<PathBuf>,
    /// Optional RFC3339 timestamp marking when this TUI session started.
    #[arg(long)]
    started_at: Option<String>,
}

impl StatuslineJson {
    /// Reads `config.toml` and `state.json` and writes one JSON object to `out`.
    ///
    /// # Errors
    ///
    /// Returns an error if XDG paths, configuration, or writing fails.
    pub(crate) fn run(&self, out: &mut dyn Write) -> Result<()> {
        let (config_file, state_file) =
            if let (Some(config), Some(state)) = (&self.config, &self.state) {
                (config.clone(), state.clone())
            } else {
                let paths = XdgPaths::from_env().context("failed to resolve XDG directories")?;
                (
                    self.config.clone().unwrap_or(paths.config_file),
                    self.state.clone().unwrap_or(paths.state_file),
                )
            };
        let config = AppConfig::load(&config_file)
            .with_context(|| format!("failed to load {}", config_file.display()))?;
        let account = config
            .accounts
            .iter()
            .find(|account| account.id == self.account)
            .with_context(|| format!("unknown account '{}'", self.account))?;
        let mut settings = effective_statusline_for_account(&config, &account.id, account.provider);
        if !settings.enabled_for(account.provider) {
            writeln!(
                out,
                "{{\"segments\":[],\"compact_segments\":[],\"sidebar_lines\":[]}}"
            )?;
            return Ok(());
        }
        let now = Utc::now();
        let state = RuntimeState::load(&state_file).ok();
        let windows = state
            .as_ref()
            .and_then(|s| {
                s.status_for(&account.id)
                    .map(|status| status.windows.clone())
            })
            .unwrap_or_default();
        let coat = account_coat_rgb(&config, &account.id, account.provider);
        let paths = XdgPaths::from_env().ok();
        let started_at = self
            .started_at
            .as_deref()
            .and_then(parse_rfc3339_utc)
            .or_else(session_started_at_from_env);
        let scope = SessionScope {
            started_at,
            ..SessionScope::default()
        };
        let telemetry = paths
            .as_ref()
            .and_then(|p| scoped_session_telemetry(p, account, settings, scope));
        let model_name = telemetry.as_ref().and_then(|s| s.model.as_deref());
        apply_model_compaction_advice(
            &config,
            account.provider,
            &account.id,
            model_name,
            &mut settings,
        );
        let model_profile = config
            .autocompact
            .resolve_model_profile(account.provider, model_name);
        let notice = limit_notice(
            &config,
            state.as_ref(),
            &account.id,
            account.provider,
            &windows,
            now,
        );
        let model = StatusLineModel::build_with_profile(
            &account.id,
            coat,
            &windows,
            telemetry.as_ref().map(|session| (session, &model_profile)),
            notice.as_ref(),
            settings,
            now,
        );
        serde_json::to_writer(&mut *out, &model.render_json_payload())?;
        writeln!(out)?;
        Ok(())
    }
}

/// Runs the user's status line with the same input, its output going where ours would.
fn show(command: &str, input: &[u8]) -> Result<i32> {
    let mut child = Command::new("sh")
        .arg("-c")
        .arg(command)
        .stdin(Stdio::piped())
        .spawn()
        .context("failed to run your status line")?;
    if let Some(mut stdin) = child.stdin.take() {
        // A command that does not read its input may close the pipe first.
        let _ = stdin.write_all(input);
    }
    let status = child
        .wait()
        .context("failed to wait for your status line")?;
    Ok(status.code().unwrap_or(1))
}

/// Narrowing filter matching telemetry to the active CLI session.
#[derive(Debug, Default, Clone, Copy)]
pub(super) struct SessionScope<'a> {
    pub session_id: Option<&'a str>,
    pub transcript_path: Option<&'a Path>,
    pub started_at: Option<DateTime<Utc>>,
}

fn parse_rfc3339_utc(raw: &str) -> Option<DateTime<Utc>> {
    DateTime::parse_from_rfc3339(raw.trim())
        .ok()
        .map(|dt| dt.with_timezone(&Utc))
}

fn session_started_at_from_env() -> Option<DateTime<Utc>> {
    std::env::var(ENV_SESSION_STARTED_AT)
        .ok()
        .as_deref()
        .and_then(parse_rfc3339_utc)
}

fn parse_transcript_file(
    provider: ProviderKind,
    session_id: Option<&str>,
    path: &Path,
) -> Option<toly_core::SessionTelemetrySummary> {
    let bytes = fs::read(path).ok()?;
    let id = session_id.unwrap_or_else(|| {
        path.file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("session")
    });
    match provider {
        ProviderKind::Claude => toly_usage::parse_claude_transcript_bytes(id, &bytes),
        ProviderKind::Agy => toly_usage::parse_agy_transcript_bytes(id, &bytes),
        ProviderKind::Codex => toly_usage::parse_codex_rollout_bytes(id, &bytes),
        ProviderKind::Copilot => toly_usage::parse_copilot_events_bytes(id, &bytes),
        ProviderKind::Opencode => None,
    }
    .filter(|summary| summary.turns > 0)
}

/// Reads the active session's telemetry when `show_telemetry` or `show_compact_warning` is enabled.
pub(super) fn scoped_session_telemetry(
    paths: &XdgPaths,
    account: &AccountConfig,
    settings: toly_store::StatuslineSettings,
    scope: SessionScope<'_>,
) -> Option<toly_core::SessionTelemetrySummary> {
    if !settings.collects_session_telemetry() {
        return None;
    }
    if let Some(transcript_path) = scope.transcript_path
        && let Some(summary) =
            parse_transcript_file(account.provider, scope.session_id, transcript_path)
    {
        return Some(summary);
    }
    let profile = AdapterRegistry
        .adapter_for(account.provider)
        .build_environment(account, &paths.profiles_dir);
    let sessions = toly_usage::collect_account_telemetry(
        account,
        &profile,
        toly_usage::DEFAULT_MAX_TELEMETRY_SESSIONS,
    )
    .recent_sessions;

    if let Some(session_id) = scope.session_id {
        return sessions.into_iter().find(|session| {
            session.turns > 0
                && (session.session_id == session_id || session.session_id.ends_with(session_id))
        });
    }
    if let Some(started_at) = scope.started_at {
        return sessions.into_iter().find(|session| {
            session.turns > 0 && session.last_activity.is_some_and(|ts| ts >= started_at)
        });
    }
    sessions.into_iter().next()
}

/// Enables conservative plain compaction advice across all status-bar providers whenever
/// autocompact is not `Native` and the user left `compact_warning.enabled` on `inherit`.
#[cfg_attr(not(test), allow(dead_code))]
pub(super) fn effective_statusline_for(
    config: &AppConfig,
    provider: ProviderKind,
) -> toly_store::StatuslineSettings {
    let mut settings = config.effective_statusline();
    let effective_mode = config
        .autocompact
        .providers
        .get(&provider)
        .copied()
        .unwrap_or(config.autocompact.mode);
    if settings.providers.enabled_for(provider)
        && effective_mode != toly_core::AutocompactMode::Native
        && settings.telemetry_metrics.compact_warning.enabled.is_none()
    {
        settings.show_compact_warning = true;
    }
    settings
}

/// Account- and model-override-aware status line resolution before session telemetry is read.
pub(super) fn effective_statusline_for_account(
    config: &AppConfig,
    account_id: &AccountId,
    provider: ProviderKind,
) -> toly_store::StatuslineSettings {
    let mut settings = effective_statusline_for(config, provider);
    if settings.providers.enabled_for(provider)
        && settings.telemetry_metrics.compact_warning.enabled.is_none()
    {
        let account_mode = config
            .autocompact
            .accounts
            .get(account_id)
            .or_else(|| config.autocompact.providers.get(&provider))
            .copied()
            .unwrap_or(config.autocompact.mode);
        let provider_prefix = format!("{provider}/");
        let has_non_native_model = config.autocompact.models.iter().any(|(key, ovr)| {
            key.starts_with(&provider_prefix)
                && ovr
                    .mode
                    .is_some_and(|mode| mode != toly_core::AutocompactMode::Native)
        });
        settings.show_compact_warning = config.statusline.show_compact_warning
            || account_mode != toly_core::AutocompactMode::Native
            || has_non_native_model;
    }
    settings
}

/// Refines inherited compaction advice visibility after resolving the active session's model.
pub(super) fn apply_model_compaction_advice(
    config: &AppConfig,
    provider: ProviderKind,
    account_id: &AccountId,
    model_name: Option<&str>,
    settings: &mut toly_store::StatuslineSettings,
) {
    if settings.providers.enabled_for(provider)
        && settings.telemetry_metrics.compact_warning.enabled.is_none()
    {
        let active = config
            .autocompact
            .mode_for_model(provider, account_id, model_name)
            != toly_core::AutocompactMode::Native;
        settings.show_compact_warning = config.statusline.show_compact_warning || active;
    }
}

/// Computes a live rate-limit notice when the active account is exhausted or under a
/// detected cooldown, along with the next account routing would choose right now.
pub(super) fn limit_notice(
    config: &AppConfig,
    state: Option<&RuntimeState>,
    account: &AccountId,
    provider: ProviderKind,
    windows: &[QuotaWindow],
    now: DateTime<Utc>,
) -> Option<LimitNotice> {
    let exhausted: Vec<&QuotaWindow> = windows
        .iter()
        .filter(|window| window.is_exhausted_at(now))
        .collect();
    let default_bucket = ModelBucket::default_bucket();
    let (bucket, resets_at) = if exhausted.is_empty() {
        let cooldown = state
            .and_then(|runtime| runtime.status_for(account))
            .and_then(|status| status.active_cooldown(&default_bucket, now))
            .filter(|entry| entry.is_detected())?;
        (default_bucket, Some(cooldown.resets_at))
    } else {
        let default_exhausted: Vec<&QuotaWindow> = exhausted
            .iter()
            .copied()
            .filter(|window| window.bucket == default_bucket)
            .collect();
        if default_exhausted.is_empty() {
            let first_bucket = &exhausted[0].bucket;
            let same_bucket = exhausted
                .iter()
                .all(|window| &window.bucket == first_bucket);
            let bucket = if same_bucket {
                first_bucket.clone()
            } else {
                default_bucket
            };
            let resets_at = exhausted.iter().filter_map(|window| window.resets_at).max();
            (bucket, resets_at)
        } else {
            let resets_at = default_exhausted
                .iter()
                .filter_map(|window| window.resets_at)
                .max();
            (default_bucket, resets_at)
        }
    };

    let others: Vec<AccountConfig> = config
        .accounts
        .iter()
        .filter(|candidate| &candidate.id != account)
        .cloned()
        .collect();
    let statuses = state.map_or(&[][..], |runtime| runtime.statuses.as_slice());
    let next_account = AccountRouter::new(config.default_policy)
        .select(&others, statuses, provider, &bucket, now)
        .ok()
        .map(|selected| selected.id.clone());

    Some(LimitNotice {
        bucket,
        resets_at,
        next_account,
    })
}

/// Inputs needed to render toly's own status line for one account.
struct OwnLineContext<'a> {
    paths: &'a XdgPaths,
    config: &'a AppConfig,
    account: &'a AccountConfig,
    windows: &'a [QuotaWindow],
    notice_windows: &'a [QuotaWindow],
    scope: SessionScope<'a>,
    state: Option<&'a RuntimeState>,
    now: DateTime<Utc>,
}

/// What is shown when the user has no status line of their own.
fn own_line(ctx: &OwnLineContext<'_>) -> String {
    let OwnLineContext {
        paths,
        config,
        account,
        windows,
        notice_windows,
        scope,
        state,
        now,
    } = *ctx;
    let mut settings = effective_statusline_for_account(config, &account.id, account.provider);
    let coat = account_coat_rgb(config, &account.id, account.provider);
    let telemetry = scoped_session_telemetry(paths, account, settings, scope);
    let model_name = telemetry.as_ref().and_then(|s| s.model.as_deref());
    apply_model_compaction_advice(
        config,
        account.provider,
        &account.id,
        model_name,
        &mut settings,
    );
    let model_profile = config
        .autocompact
        .resolve_model_profile(account.provider, model_name);
    let notice = limit_notice(
        config,
        state,
        &account.id,
        account.provider,
        notice_windows,
        now,
    );
    // Copilot reports no quota on stdin: fall back to the last recorded windows.
    let loaded;
    let stored = if windows.is_empty() {
        loaded = state
            .is_none()
            .then(|| RuntimeState::load(&paths.state_file).ok())
            .flatten();
        let state = state.or(loaded.as_ref());
        state
            .and_then(|state| state.status_for(&account.id))
            .map(|status| status.windows.clone())
    } else {
        None
    };
    let windows = stored.as_deref().unwrap_or(windows);
    let model = StatusLineModel::build_with_profile(
        &account.id,
        coat,
        windows,
        telemetry.as_ref().map(|session| (session, &model_profile)),
        notice.as_ref(),
        settings,
        now,
    );
    let mode = ColorMode::detect(|name| std::env::var_os(name));
    model.render_ansi(mode)
}

/// Outcome of applying a live status-line reading against `state.json`.
pub(super) struct RecordOutcome {
    /// Whether `state.json` was written (window moved forward or cooldown recorded).
    pub(super) changed: bool,
    /// Latest runtime state after applying the reading.
    pub(super) state: RuntimeState,
}

/// Saves what moved forward (and any new exhausted-window cooldown), without writing when
/// nothing changed.
pub(super) fn record(
    state_file: &Path,
    account: &AccountId,
    provider: ProviderKind,
    windows: &[QuotaWindow],
    now: DateTime<Utc>,
) -> Result<RecordOutcome> {
    let mut preview = RuntimeState::load(state_file)?;
    if windows.is_empty()
        || !preview
            .status_for_mut(account)
            .apply_live_windows(provider, windows, now)
    {
        return Ok(RecordOutcome {
            changed: false,
            state: preview,
        });
    }
    let (state, changed) = RuntimeState::update_locked(state_file, |state| {
        state
            .status_for_mut(account)
            .apply_live_windows(provider, windows, now)
    })?;
    Ok(RecordOutcome { changed, state })
}

#[cfg(test)]
mod tests {
    use super::{
        OwnLineContext, Report, SessionScope, effective_statusline_for, own_line, record,
        scoped_session_telemetry,
    };
    use chrono::{DateTime, Local, TimeDelta};
    use std::os::unix::fs::MetadataExt;
    use tempfile::TempDir;
    use toly_core::{AccountConfig, AccountId, AutocompactMode, ModelBucket, ProviderKind};
    use toly_providers::AdapterRegistry;
    use toly_store::{AppConfig, RuntimeState, StatuslineSettings, XdgPaths};

    #[test]
    fn all_statusline_providers_enable_compact_advice_when_autocompact_is_active() {
        let mut config = AppConfig::default();
        config.autocompact.mode = AutocompactMode::Adaptive;
        for provider in [
            ProviderKind::Agy,
            ProviderKind::Claude,
            ProviderKind::Codex,
            ProviderKind::Copilot,
            ProviderKind::Opencode,
        ] {
            assert!(
                effective_statusline_for(&config, provider).show_compact_warning,
                "expected {provider} to enable conservative compaction advice"
            );
        }

        // Explicit per-metric opt-out disables compaction advice across every provider.
        config.statusline.telemetry_metrics.compact_warning.enabled = Some(false);
        for provider in [
            ProviderKind::Agy,
            ProviderKind::Claude,
            ProviderKind::Codex,
            ProviderKind::Copilot,
            ProviderKind::Opencode,
        ] {
            assert!(
                !effective_statusline_for(&config, provider)
                    .effective_telemetry_metrics()
                    .compact_warning
                    .enabled,
                "expected explicit off to suppress {provider}"
            );
        }

        // Native mode keeps compaction advice off by default across all providers.
        config.statusline.telemetry_metrics.compact_warning.enabled = None;
        config.autocompact.mode = AutocompactMode::Native;
        for provider in [
            ProviderKind::Agy,
            ProviderKind::Claude,
            ProviderKind::Codex,
            ProviderKind::Copilot,
            ProviderKind::Opencode,
        ] {
            assert!(
                !effective_statusline_for(&config, provider).show_compact_warning,
                "expected {provider} to stay off in native mode"
            );
        }
    }

    #[test]
    fn copilot_statusline_renders_probed_quota_and_preserves_users_command() {
        use toly_core::{ModelBucket, QuotaWindow, RemainingPercent};
        use toly_store::RuntimeState;

        let dir = TempDir::new().expect("temp dir");
        let paths = XdgPaths::under(dir.path());
        let id: AccountId = "copilot-work".parse().expect("id");
        let account = AccountConfig::new(
            id.clone(),
            ProviderKind::Copilot,
            "Copilot Work".parse().expect("label"),
        );
        let config = AppConfig {
            accounts: vec![account.clone()],
            statusline: StatuslineSettings {
                enabled: true,
                color: toly_store::StatuslineColor::None,
                ..StatuslineSettings::default()
            },
            ..AppConfig::default()
        };

        let mut state = RuntimeState::default();
        state.status_for_mut(&id).windows = vec![QuotaWindow {
            window_name: "premium-interactions".to_owned(),
            bucket: ModelBucket::default_bucket(),
            remaining: Some(RemainingPercent::try_from(82).expect("pct")),
            resets_at: None,
            remaining_hundredths: None,
        }];
        state.save_atomic(&paths.state_file).expect("save state");

        let input = serde_json::json!({ "session_id": "sess-1" });
        let report =
            Report::read(&paths, &account, input.to_string().as_bytes()).expect("copilot report");
        assert!(report.users_command.is_none());
        assert_eq!(report.session_id.as_deref(), Some("sess-1"));
        let line = own_line(&OwnLineContext {
            paths: &paths,
            config: &config,
            account: &account,
            windows: &report.windows,
            notice_windows: &report.windows,
            scope: report.scope(None),
            state: None,
            now: chrono::Utc::now(),
        });
        assert!(line.contains("copilot-work"), "{line}");
        assert!(line.contains("82% left"), "{line}");

        let profile_line = super::copilot_profile_line(&paths, &account);
        let profile = AdapterRegistry
            .adapter_for(ProviderKind::Copilot)
            .build_environment(&account, &paths.profiles_dir);
        std::fs::create_dir_all(&profile.profile_dir).expect("mkdir");
        std::fs::write(
            profile.profile_dir.join("settings.json"),
            r#"{"statusLine":{"type":"command","command":"my-copilot-bar.sh","padding":1}}"#,
        )
        .expect("write settings");
        assert!(
            profile_line
                .install("toly __statusline copilot-work")
                .expect("install")
        );
        let with_user = Report::read(&paths, &account, input.to_string().as_bytes())
            .expect("copilot report with user command");
        assert_eq!(
            with_user.users_command.as_deref(),
            Some("my-copilot-bar.sh")
        );
    }

    #[test]
    fn clean_claude_session_ignores_previous_transcript_telemetry() {
        let dir = TempDir::new().expect("temp dir");
        let paths = XdgPaths::under(dir.path());
        let id: AccountId = "claude-host".parse().expect("id");
        let account = AccountConfig::new(
            id.clone(),
            ProviderKind::Claude,
            "Claude Host".parse().expect("label"),
        );
        let config = AppConfig {
            accounts: vec![account.clone()],
            statusline: StatuslineSettings {
                show_telemetry: true,
                ..StatuslineSettings::default()
            },
            ..AppConfig::default()
        };

        let profile = AdapterRegistry
            .adapter_for(ProviderKind::Claude)
            .build_environment(&account, &paths.profiles_dir);
        let project_dir = profile.state_root().join("projects/demo");
        std::fs::create_dir_all(&project_dir).expect("mkdir");
        let old_transcript = project_dir.join("old-session.jsonl");
        std::fs::write(
            &old_transcript,
            concat!(
                r#"{"timestamp":"2026-12-03T10:00:00Z","type":"assistant","message":{"model":"claude-sonnet-4-6","usage":{"input_tokens":1200,"cache_read_input_tokens":180000,"output_tokens":500}}}"#,
                "\n",
            ),
        )
        .expect("write transcript");

        let clean_input = serde_json::json!({
            "session_id": "new-clean-session",
            "transcript_path": project_dir.join("new-clean-session.jsonl"),
        });
        let report = Report::read(&paths, &account, clean_input.to_string().as_bytes())
            .expect("claude report");
        let started_at = DateTime::parse_from_rfc3339("2026-12-03T12:00:00Z")
            .expect("ts")
            .to_utc();
        let line = own_line(&OwnLineContext {
            paths: &paths,
            config: &config,
            account: &account,
            windows: &report.windows,
            notice_windows: &report.windows,
            scope: report.scope(Some(started_at)),
            state: None,
            now: started_at,
        });
        assert!(!line.contains("181k"), "{line}");
        assert!(!line.contains("t=1"), "{line}");

        // Without transcript_path/session_id, started_at still excludes older transcripts.
        let no_id_telemetry = scoped_session_telemetry(
            &paths,
            &account,
            config.effective_statusline(),
            SessionScope {
                started_at: Some(started_at),
                ..SessionScope::default()
            },
        );
        assert!(no_id_telemetry.is_none());

        // Matching an existing session_id still resolves resumed telemetry.
        let resumed_input = serde_json::json!({ "session_id": "old-session" });
        let resumed_report = Report::read(&paths, &account, resumed_input.to_string().as_bytes())
            .expect("resumed report");
        let resumed_line = own_line(&OwnLineContext {
            paths: &paths,
            config: &config,
            account: &account,
            windows: &resumed_report.windows,
            notice_windows: &resumed_report.windows,
            scope: resumed_report.scope(Some(started_at)),
            state: None,
            now: started_at,
        });
        assert!(resumed_line.contains("181k"), "{resumed_line}");
    }

    #[test]
    fn exhausted_claude_statusline_records_cooldown_and_shows_next_account() {
        let dir = TempDir::new().expect("temp dir");
        let paths = XdgPaths::under(dir.path());
        let primary = AccountConfig::new(
            "claude-work".parse().expect("id"),
            ProviderKind::Claude,
            "Claude Work".parse().expect("label"),
        );
        let backup = AccountConfig::new(
            "claude-alt".parse().expect("id"),
            ProviderKind::Claude,
            "Claude Alt".parse().expect("label"),
        );
        let config = AppConfig {
            accounts: vec![primary.clone(), backup],
            statusline_bridge: true,
            ..AppConfig::default()
        };

        let now = DateTime::parse_from_rfc3339("2026-12-06T12:00:00Z")
            .expect("ts")
            .to_utc();
        let resets_at = now + TimeDelta::hours(3);
        let input = serde_json::json!({
            "rate_limits": {
                "five_hour": {"used_percentage": 100.0, "resets_at": resets_at.timestamp()},
                "seven_day": {"used_percentage": 42.0, "resets_at": (now + TimeDelta::days(3)).timestamp()}
            }
        });
        let report =
            Report::read(&paths, &primary, input.to_string().as_bytes()).expect("claude report");

        let first = record(
            &paths.state_file,
            &primary.id,
            ProviderKind::Claude,
            &report.windows,
            now,
        )
        .expect("first record");
        assert!(first.changed);
        let saved = RuntimeState::load(&paths.state_file).expect("load state");
        let cooldown = saved
            .status_for(&primary.id)
            .and_then(|status| status.active_cooldown(&ModelBucket::default_bucket(), now))
            .expect("cooldown recorded");
        assert_eq!(cooldown.resets_at, resets_at);
        assert_eq!(cooldown.reason, "detected-rate-limit:claude");

        let recorded_windows = &first.state.status_for(&primary.id).expect("status").windows;
        let expected_reset = format!("resets {}", resets_at.with_timezone(&Local).format("%H:%M"));
        let line = own_line(&OwnLineContext {
            paths: &paths,
            config: &config,
            account: &primary,
            windows: &report.windows,
            notice_windows: recorded_windows,
            scope: SessionScope::default(),
            state: Some(&first.state),
            now,
        });
        assert!(
            line.contains(&format!(
                "limit reached · {expected_reset} · next run: claude-alt"
            )),
            "{line}"
        );

        let solo_config = AppConfig {
            accounts: vec![primary.clone()],
            statusline_bridge: true,
            ..AppConfig::default()
        };
        let solo_line = own_line(&OwnLineContext {
            paths: &paths,
            config: &solo_config,
            account: &primary,
            windows: &report.windows,
            notice_windows: recorded_windows,
            scope: SessionScope::default(),
            state: Some(&first.state),
            now,
        });
        assert!(
            solo_line.contains(&format!("limit reached · {expected_reset}")),
            "{solo_line}"
        );
        assert!(!solo_line.contains("next run:"), "{solo_line}");
    }

    #[test]
    fn already_recorded_exhausted_statusline_skips_state_write() {
        let dir = TempDir::new().expect("temp dir");
        let paths = XdgPaths::under(dir.path());
        let primary = AccountConfig::new(
            "claude-work".parse().expect("id"),
            ProviderKind::Claude,
            "Claude Work".parse().expect("label"),
        );
        let now = DateTime::parse_from_rfc3339("2026-12-06T12:00:00Z")
            .expect("ts")
            .to_utc();
        let resets_at = now + TimeDelta::hours(3);
        let input = serde_json::json!({
            "rate_limits": {
                "five_hour": {"used_percentage": 100.0, "resets_at": resets_at.timestamp()}
            }
        });
        let report =
            Report::read(&paths, &primary, input.to_string().as_bytes()).expect("claude report");

        let first = record(
            &paths.state_file,
            &primary.id,
            ProviderKind::Claude,
            &report.windows,
            now,
        )
        .expect("first record");
        assert!(first.changed);

        let inode_before = std::fs::metadata(&paths.state_file)
            .expect("metadata before")
            .ino();
        let second = record(
            &paths.state_file,
            &primary.id,
            ProviderKind::Claude,
            &report.windows,
            now,
        )
        .expect("second record");
        assert!(!second.changed);
        let inode_after = std::fs::metadata(&paths.state_file)
            .expect("metadata after")
            .ino();
        assert_eq!(inode_before, inode_after);
    }

    #[test]
    fn exhausted_agy_family_records_bucket_cooldown_and_names_bucket() {
        let dir = TempDir::new().expect("temp dir");
        let paths = XdgPaths::under(dir.path());
        let primary = AccountConfig::new(
            "agy-main".parse().expect("id"),
            ProviderKind::Agy,
            "AGY Main".parse().expect("label"),
        );
        let backup = AccountConfig::new(
            "agy-alt".parse().expect("id"),
            ProviderKind::Agy,
            "AGY Alt".parse().expect("label"),
        );
        let config = AppConfig {
            accounts: vec![primary.clone(), backup],
            statusline_bridge: true,
            ..AppConfig::default()
        };
        let now = DateTime::parse_from_rfc3339("2026-12-06T12:00:00Z")
            .expect("ts")
            .to_utc();
        let resets_at = now + TimeDelta::hours(2);
        let input = serde_json::json!({
            "quota": {
                "3p-5h": {"remaining_fraction": 0.0, "reset_time": resets_at.to_rfc3339()},
                "gemini-5h": {"remaining_fraction": 0.8, "reset_time": resets_at.to_rfc3339()}
            }
        });
        let report =
            Report::read(&paths, &primary, input.to_string().as_bytes()).expect("agy report");

        let outcome = record(
            &paths.state_file,
            &primary.id,
            ProviderKind::Agy,
            &report.windows,
            now,
        )
        .expect("record");
        assert!(outcome.changed);
        let claude_bucket: ModelBucket = "claude".parse().expect("bucket");
        let cooldown = outcome
            .state
            .status_for(&primary.id)
            .and_then(|status| status.active_cooldown(&claude_bucket, now))
            .expect("claude family cooldown");
        assert_eq!(cooldown.bucket, claude_bucket);
        assert_eq!(cooldown.reason, "detected-rate-limit:agy");

        let line = own_line(&OwnLineContext {
            paths: &paths,
            config: &config,
            account: &primary,
            windows: &report.windows,
            notice_windows: &outcome
                .state
                .status_for(&primary.id)
                .expect("status")
                .windows,
            scope: SessionScope::default(),
            state: Some(&outcome.state),
            now,
        });
        assert!(line.contains("claude limit reached"), "{line}");
        assert!(line.contains("next run: agy-alt"), "{line}");
    }
}
