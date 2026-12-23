use std::env;
use std::fs;
use std::io::{self, Write};
use std::path::Path;
use toly_core::AccountConfig;
use toly_providers::{AdapterRegistry, HostDiscovery};
use toly_store::{AppConfig, RuntimeState, TelemetryStore, XdgPaths};

/// Sensitive credential paths (relative to `state_root`) checked for overly permissive Unix modes.
const SENSITIVE_CRED_FILES: &[&str] = &[
    ".credentials.json",
    ".claude.json",
    "auth.json",
    "service.json",
    "hosts.json",
    ".local/share/opencode/auth.json",
    ".gemini/antigravity-cli/antigravity-oauth-token",
    ".config/antigravity/plugin-secrets.json",
];

/// What the dashboard suggests about each kind of finding that does not say.
const MCP_PROFILE_DRIFT_ADVICE: &str = "With config-sync on (the default), the account's next run takes your home's change; `toly config sync --apply` does it now. A server only the profile has, or one only the profile changed, is kept: delete it in the profile file if it is no longer wanted.";
const MCP_HOST_CONFLICT_ADVICE: &str = "Make the definitions match in every CLI's config, so an agent handing work to another CLI reaches the same server.";
const LEGACY_SHARING_ADVICE: &str = "To separate its login, remove the account and add it again.";
const MISSING_BINARY_ADVICE: &str =
    "Install the CLI, or add the account again with --binary naming where it is.";
const NEW_PROFILE_ADVICE: &str =
    "toly creates it when the account is next probed, run or signed in.";
const ORPHAN_ADVICE: &str =
    "It may hold a login. Keep it, or delete it yourself once you are sure.";
const CORRUPTED_CONFIG_ADVICE: &str =
    "Fix the syntax error in config.toml or restore a backup before running other commands.";
const CORRUPTED_STATE_ADVICE: &str = "Back up or remove the corrupted state.json after closing any active sessions; toly will recreate it.";
const CORRUPTED_TELEMETRY_ADVICE: &str = "Move the damaged telemetry.db aside: toly rebuilds session summaries from the agents' logs, but the turn and quota history it held is lost.";

/// Warning for accounts created before login separation was the default.
const LEGACY_SHARING_WARNING: &str = "created without `sharing = \"allowlist\"`: it may use or overwrite logins from your real home; nothing changes until you recreate it (see docs/safety.md)";

/// Mask matching group/other permission bits on Unix (`0o077`).
#[cfg(unix)]
const GROUP_OTHER_PERM_MASK: u32 = 0o077;

/// Severity of one diagnostic check produced by `toly doctor`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CheckLevel {
    /// Check passed cleanly.
    Ok,
    /// Non-fatal warning worth reviewing.
    Warn,
    /// Broken configuration or missing dependency.
    Error,
}

/// One diagnostic line emitted by [`DoctorReport`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CheckItem {
    /// Severity level.
    pub level: CheckLevel,
    /// Account or subsystem checked.
    pub subject: String,
    /// Human-readable finding.
    pub message: String,
    /// What can be done about it, when the finding itself does not say. Only the
    /// dashboard shows it.
    pub advice: Option<&'static str>,
}

/// Aggregated health diagnostics for all configured `toly` accounts and profiles.
#[derive(Debug, Default, Clone)]
pub struct DoctorReport {
    items: Vec<CheckItem>,
}

impl DoctorReport {
    /// Loads `config.toml` leniently and runs health diagnostics across accounts and storage files.
    ///
    /// Keeps `toly doctor` usable when `config.toml`, `state.json`, or `telemetry.json` is
    /// corrupted so the operator gets a full diagnostic report instead of a startup crash.
    #[must_use]
    pub fn run_diagnostic(paths: &XdgPaths) -> (Option<AppConfig>, Self) {
        match AppConfig::load(&paths.config_file) {
            Ok(config) => {
                let report = Self::run(&config.accounts, paths);
                (Some(config), report)
            }
            Err(err) => {
                let mut report = Self::default();
                report.push(
                    CheckLevel::Error,
                    "config",
                    format!("failed to load {}: {err}", paths.config_file.display()),
                );
                report.advise(CORRUPTED_CONFIG_ADVICE);
                check_storage_files(paths, &mut report);
                (None, report)
            }
        }
    }

    /// Runs health diagnostics across `accounts` and `paths`.
    #[must_use]
    pub fn run(accounts: &[AccountConfig], paths: &XdgPaths) -> Self {
        let mut report = Self::default();
        let path_env = env::var_os("PATH");

        if accounts.is_empty() {
            report.push(
                CheckLevel::Warn,
                "config",
                "no accounts configured; run `toly import` or `toly add`",
            );
        }

        for account in accounts {
            let subject = account.id.to_string();
            let exe = account.executable();
            if let Some(path) =
                HostDiscovery.resolve_executable(exe, &paths.home_dir, path_env.as_deref())
            {
                report.push(
                    CheckLevel::Ok,
                    &subject,
                    format!("binary '{exe}' found at {}", path.display()),
                );
            } else {
                report.push(
                    CheckLevel::Error,
                    &subject,
                    format!("binary '{exe}' not found or not executable"),
                );
                report.advise(MISSING_BINARY_ADVICE);
            }

            if account.sharing.is_legacy() {
                report.push(CheckLevel::Warn, &subject, LEGACY_SHARING_WARNING);
                report.advise(LEGACY_SHARING_ADVICE);
            }

            let adapter = AdapterRegistry.adapter_for(account.provider);
            let env_profile = adapter.build_environment(account, &paths.profiles_dir);
            let state_root = env_profile.state_root();

            for link in env_profile.all_shared_links() {
                if env_profile.profile_dir.is_dir() {
                    let link_path = state_root.join(&link.dest_rel);
                    if link_path.symlink_metadata().is_ok() && !link_path.exists() {
                        report.push(
                            CheckLevel::Error,
                            &subject,
                            format!("broken symlink in profile: {}", link_path.display()),
                        );
                    }
                }
            }

            if !env_profile.profile_dir.is_dir() {
                report.push(
                    CheckLevel::Warn,
                    &subject,
                    format!(
                        "profile directory {} does not exist yet",
                        env_profile.profile_dir.display()
                    ),
                );
                report.advise(NEW_PROFILE_ADVICE);
                continue;
            }

            let mut backups = toly_providers::mirror::find_backups(&state_root);
            // A file in place of a shared link is moved aside next to it, which can be deeper
            // than the directories the mirror scan looks at (agy `.gemini/config`).
            for link in env_profile.all_shared_links() {
                let mut backup = state_root.join(&link.dest_rel).into_os_string();
                backup.push(toly_providers::mirror::BACKUP_SUFFIX);
                let backup = std::path::PathBuf::from(backup);
                if backup.symlink_metadata().is_ok() && !backups.contains(&backup) {
                    backups.push(backup);
                }
            }
            for backup in backups {
                report.push(
                    CheckLevel::Warn,
                    &subject,
                    format!(
                        "mirror moved an existing entry aside: {}; merge or delete it",
                        backup.display()
                    ),
                );
            }

            check_credential_permissions(&state_root, &subject, &mut report);
            check_mcp_profile_drift(&env_profile, &paths.home_dir, &subject, &mut report);
        }

        check_mcp_host_conflicts(&paths.home_dir, &mut report);
        check_orphaned_profiles(accounts, &paths.profiles_dir, &mut report);
        check_storage_files(paths, &mut report);

        report
    }

    /// Returns `true` if any [`CheckLevel::Error`] item was recorded.
    #[must_use]
    pub fn has_errors(&self) -> bool {
        self.items
            .iter()
            .any(|item| item.level == CheckLevel::Error)
    }

    /// Returns `true` if any [`CheckLevel::Warn`] or [`CheckLevel::Error`] item was recorded.
    #[must_use]
    pub fn has_warnings_or_errors(&self) -> bool {
        self.items.iter().any(|item| item.level != CheckLevel::Ok)
    }

    /// Writes the formatted diagnostic report to `writer`.
    ///
    /// # Errors
    ///
    /// Returns any underlying I/O error from `writer`.
    pub fn write_to(&self, writer: &mut impl Write) -> io::Result<()> {
        for item in &self.items {
            let tag = match item.level {
                CheckLevel::Ok => "OK",
                CheckLevel::Warn => "WARN",
                CheckLevel::Error => "ERR",
            };
            writeln!(writer, "[{tag:<4}] {:<18} {}", item.subject, item.message)?;
        }
        Ok(())
    }

    fn push(&mut self, level: CheckLevel, subject: impl Into<String>, message: impl Into<String>) {
        self.items.push(CheckItem {
            level,
            subject: subject.into(),
            message: message.into(),
            advice: None,
        });
    }

    /// Suggests what to do about the finding just added.
    fn advise(&mut self, advice: &'static str) {
        if let Some(finding) = self.items.last_mut() {
            finding.advice = Some(advice);
        }
    }

    /// The findings, in the order of the checks.
    #[must_use]
    pub fn into_items(self) -> Vec<CheckItem> {
        self.items
    }
}

#[cfg(unix)]
fn check_credential_permissions(state_root: &Path, subject: &str, report: &mut DoctorReport) {
    use std::os::unix::fs::PermissionsExt;

    for cred in SENSITIVE_CRED_FILES {
        let candidate = state_root.join(cred);
        if let Ok(meta) = fs::symlink_metadata(&candidate)
            && meta.is_file()
            && (meta.permissions().mode() & GROUP_OTHER_PERM_MASK != 0)
        {
            report.push(
                CheckLevel::Warn,
                subject,
                format!(
                    "credential file {} is readable by group/others; consider `chmod 600`",
                    candidate.display()
                ),
            );
        }
    }
}

#[cfg(not(unix))]
fn check_credential_permissions(_state_root: &Path, _subject: &str, _report: &mut DoctorReport) {}

/// Profile MCP servers that the host's edits or removals never reached (#194).
fn check_mcp_profile_drift(
    env: &toly_providers::ProfileEnvironment,
    home: &Path,
    subject: &str,
    report: &mut DoctorReport,
) {
    use toly_providers::mcp_drift::{ProfileDriftKind, profile_drift};
    // toly adds its own status line server to codex profiles while the bridge is on.
    let added_by_toly = toly_usage::CODEX_STATUSLINE_MCP_SERVER;
    for drift in profile_drift(env, home) {
        if drift.kind == ProfileDriftKind::OnlyInProfile && drift.server == added_by_toly {
            continue;
        }
        let profile_file = drift.profile_file.display();
        let host_file = in_home(&drift.host_file, home);
        let message = match drift.kind {
            ProfileDriftKind::Changed => format!(
                "MCP server '{}' in {profile_file} differs from the one in {host_file}",
                drift.server
            ),
            ProfileDriftKind::OnlyInProfile => format!(
                "MCP server '{}' is in {profile_file} but not in {host_file}",
                drift.server
            ),
        };
        report.push(CheckLevel::Warn, subject, message);
        report.advise(MCP_PROFILE_DRIFT_ADVICE);
    }
}

/// MCP servers that the CLIs' own config files define in different ways (#202). Only file
/// names are shown: the arguments can hold tokens.
fn check_mcp_host_conflicts(home: &Path, report: &mut DoctorReport) {
    for conflict in toly_providers::mcp_drift::host_conflicts(home) {
        let groups: Vec<String> = conflict
            .groups
            .iter()
            .map(|files| {
                let names: Vec<String> = files.iter().map(|file| in_home(file, home)).collect();
                names.join(", ")
            })
            .collect();
        report.push(
            CheckLevel::Warn,
            "mcp",
            format!(
                "MCP server '{}' is defined {} ways: {}",
                conflict.server,
                groups.len(),
                groups.join(" vs ")
            ),
        );
        report.advise(MCP_HOST_CONFLICT_ADVICE);
    }
}

/// `path` written from `~` when it is in `home`.
fn in_home(path: &Path, home: &Path) -> String {
    path.strip_prefix(home).map_or_else(
        |_| path.display().to_string(),
        |rel| format!("~/{}", rel.display()),
    )
}

fn check_storage_files(paths: &XdgPaths, report: &mut DoctorReport) {
    if let Err(err) = RuntimeState::load(&paths.state_file) {
        report.push(
            CheckLevel::Error,
            "state",
            format!("failed to load {}: {err}", paths.state_file.display()),
        );
        report.advise(CORRUPTED_STATE_ADVICE);
    }

    if let Err(err) = TelemetryStore::load(&paths.telemetry_file) {
        // The error names the database file.
        report.push(CheckLevel::Error, "telemetry", err.to_string());
        report.advise(CORRUPTED_TELEMETRY_ADVICE);
    }
}

fn check_orphaned_profiles(
    accounts: &[AccountConfig],
    profiles_dir: &Path,
    report: &mut DoctorReport,
) {
    let Ok(provider_dirs) = fs::read_dir(profiles_dir) else {
        return;
    };
    let mut orphans = Vec::new();
    for provider_entry in provider_dirs.flatten() {
        let provider_path = provider_entry.path();
        if !provider_path.is_dir() {
            continue;
        }
        let provider_name = provider_entry.file_name();
        let Ok(account_dirs) = fs::read_dir(&provider_path) else {
            continue;
        };
        for account_entry in account_dirs.flatten() {
            let account_path = account_entry.path();
            if !account_path.is_dir() {
                continue;
            }
            let account_name = account_entry.file_name();
            let configured = accounts.iter().any(|account| {
                provider_name == account.provider.as_str() && account_name == account.id.as_str()
            });
            if !configured {
                orphans.push(account_path);
            }
        }
    }
    orphans.sort();
    for orphan in orphans {
        report.push(
            CheckLevel::Warn,
            "profiles",
            format!(
                "orphaned profile directory {} (not in config.toml)",
                orphan.display()
            ),
        );
        report.advise(ORPHAN_ADVICE);
    }
}
