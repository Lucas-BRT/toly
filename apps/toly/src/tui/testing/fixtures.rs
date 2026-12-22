//! Deterministic clock, account data, text edge cases, and isolated path fixtures for TUI tests.

use chrono::{DateTime, TimeDelta, Utc};
use std::collections::BTreeMap;
use std::ffi::OsString;
use std::path::PathBuf;
use tempfile::TempDir;
use toly_core::{
    AccountConfig, AccountStatus, CooldownEntry, ModelBucket, ProbeFailure, ProviderKind,
    QuotaWindow, RemainingPercent,
};

/// Fixed UTC instant so ages, resets, and countdowns are deterministic across runs.
pub(in crate::tui) const FIXED_NOW_RFC3339: &str = "2026-01-15T12:00:00Z";

/// Default age of a sample reading in fake status fixtures.
const SAMPLE_AGE_MINUTES: i64 = 12;

/// Wide CJK/kana fixture string occupying two terminal cells per character.
pub(in crate::tui) const SAMPLE_WIDE_TEXT: &str = "日本語ワークスペース";

/// Decomposed combining-character fixture string (`e` + U+0301) where scalar count exceeds cell width.
pub(in crate::tui) const SAMPLE_COMBINING_TEXT: &str = "cafe\u{0301}-re\u{0301}sume\u{0301}";

/// Long filesystem path exceeding an 80-column viewport.
pub(in crate::tui) const SAMPLE_LONG_PATH: &str = "/home/developer/workspaces/acme-platform/services/billing-core/src/handlers/subscription_renewal.rs";

/// Returns the fixed test clock [`FIXED_NOW_RFC3339`].
pub(in crate::tui) fn fixed_now() -> DateTime<Utc> {
    FIXED_NOW_RFC3339.parse().expect("valid fixed instant")
}

/// Deterministic builder for fake `(Vec<AccountConfig>, Vec<AccountStatus>)` datasets anchored at
/// [`fixed_now`].
#[derive(Debug, Clone)]
pub(in crate::tui) struct FakeAccounts {
    now: DateTime<Utc>,
    accounts: Vec<AccountConfig>,
    statuses: Vec<AccountStatus>,
}

impl Default for FakeAccounts {
    fn default() -> Self {
        Self::new(fixed_now())
    }
}

impl FakeAccounts {
    /// Creates an empty fixture anchored at `now`.
    pub(in crate::tui) const fn new(now: DateTime<Utc>) -> Self {
        Self {
            now,
            accounts: Vec::new(),
            statuses: Vec::new(),
        }
    }

    /// Standard multi-account mix covering ready, cooling, auth-error, and disabled states.
    pub(in crate::tui) fn standard_mix() -> Self {
        Self::default()
            .add_ready("claude-work", ProviderKind::Claude, "Work", 72)
            .add_cooling("codex-home", ProviderKind::Codex, "Home", 90)
            .add_auth_error(
                "claude-backup",
                ProviderKind::Claude,
                "Backup",
                "login expired",
            )
            .add_disabled("codex-lab", ProviderKind::Codex, "Lab")
    }

    /// Appends a configured account and an empty status entry.
    pub(in crate::tui) fn add_unmeasured(
        mut self,
        id: &str,
        provider: ProviderKind,
        label: &str,
    ) -> Self {
        let mut account = AccountConfig::new(
            id.parse().expect("valid account id"),
            provider,
            label.parse().expect("valid account label"),
        );
        let offset = i64::try_from(self.accounts.len()).expect("fixture count fits i64");
        account.connected_at = Some(self.now - TimeDelta::days(1) + TimeDelta::seconds(offset));
        let status = AccountStatus::empty(account.id.clone());
        self.accounts.push(account);
        self.statuses.push(status);
        self
    }

    /// Appends an enabled account with a fresh `5h` quota reading at `remaining_percent`.
    pub(in crate::tui) fn add_ready(
        mut self,
        id: &str,
        provider: ProviderKind,
        label: &str,
        remaining_percent: u8,
    ) -> Self {
        self = self.add_unmeasured(id, provider, label);
        let status = self.statuses.last_mut().expect("just pushed status");
        status.last_probed_at = Some(self.now - TimeDelta::minutes(SAMPLE_AGE_MINUTES));
        status.windows.push(QuotaWindow {
            window_name: "5h".to_owned(),
            bucket: ModelBucket::default_bucket(),
            remaining: Some(RemainingPercent::try_from(remaining_percent).expect("valid percent")),
            resets_at: Some(self.now + TimeDelta::hours(4)),
            remaining_hundredths: None,
        });
        self
    }

    /// Appends an account currently in cooldown for `reset_minutes`.
    pub(in crate::tui) fn add_cooling(
        mut self,
        id: &str,
        provider: ProviderKind,
        label: &str,
        reset_minutes: i64,
    ) -> Self {
        self = self.add_unmeasured(id, provider, label);
        let status = self.statuses.last_mut().expect("just pushed status");
        status.last_probed_at = Some(self.now - TimeDelta::minutes(SAMPLE_AGE_MINUTES));
        status.set_cooldown(CooldownEntry {
            bucket: ModelBucket::default_bucket(),
            resets_at: self.now + TimeDelta::minutes(reset_minutes),
            reason: "rate limit".to_owned(),
            ran_model: None,
        });
        self
    }

    /// Appends an account whose last probe failed authentication.
    pub(in crate::tui) fn add_auth_error(
        mut self,
        id: &str,
        provider: ProviderKind,
        label: &str,
        reason: &str,
    ) -> Self {
        self = self.add_unmeasured(id, provider, label);
        let status = self.statuses.last_mut().expect("just pushed status");
        status.last_probe_error = Some(ProbeFailure::authentication(reason));
        self
    }

    /// Appends a disabled account with no measured quota.
    pub(in crate::tui) fn add_disabled(
        mut self,
        id: &str,
        provider: ProviderKind,
        label: &str,
    ) -> Self {
        self = self.add_unmeasured(id, provider, label);
        self.accounts
            .last_mut()
            .expect("just pushed account")
            .enabled = false;
        self
    }

    /// Pinned clock for the fixture.
    pub(in crate::tui) const fn now(&self) -> DateTime<Utc> {
        self.now
    }

    /// Configured accounts in insertion order.
    pub(in crate::tui) fn accounts(&self) -> &[AccountConfig] {
        &self.accounts
    }

    /// Account statuses paired with [`Self::accounts`].
    pub(in crate::tui) fn statuses(&self) -> &[AccountStatus] {
        &self.statuses
    }
}

/// Isolated temporary `HOME` and XDG directories so tests never touch real user configuration
/// or accounts.
#[derive(Debug)]
pub(in crate::tui) struct IsolatedTestPaths {
    _root: TempDir,
    home: PathBuf,
    xdg_config_home: PathBuf,
    xdg_data_home: PathBuf,
    xdg_cache_home: PathBuf,
    xdg_state_home: PathBuf,
}

impl IsolatedTestPaths {
    /// Creates fresh isolated `HOME` and XDG directories under a temporary directory.
    pub(in crate::tui) fn new() -> Self {
        let root = TempDir::new().expect("create isolated test temp dir");
        let home = root.path().join("home");
        let xdg_config_home = root.path().join("xdg-config");
        let xdg_data_home = root.path().join("xdg-data");
        let xdg_cache_home = root.path().join("xdg-cache");
        let xdg_state_home = root.path().join("xdg-state");
        for dir in [
            &home,
            &xdg_config_home,
            &xdg_data_home,
            &xdg_cache_home,
            &xdg_state_home,
        ] {
            std::fs::create_dir_all(dir).expect("create isolated subdirectory");
        }
        Self {
            _root: root,
            home,
            xdg_config_home,
            xdg_data_home,
            xdg_cache_home,
            xdg_state_home,
        }
    }

    /// Returns a map of `HOME` and XDG environment variables pointing inside the temp root.
    pub(in crate::tui) fn env_map(&self) -> BTreeMap<&'static str, OsString> {
        BTreeMap::from([
            ("HOME", self.home.as_os_str().to_os_string()),
            (
                "XDG_CONFIG_HOME",
                self.xdg_config_home.as_os_str().to_os_string(),
            ),
            (
                "XDG_DATA_HOME",
                self.xdg_data_home.as_os_str().to_os_string(),
            ),
            (
                "XDG_CACHE_HOME",
                self.xdg_cache_home.as_os_str().to_os_string(),
            ),
            (
                "XDG_STATE_HOME",
                self.xdg_state_home.as_os_str().to_os_string(),
            ),
        ])
    }

    /// Root temporary home directory path.
    pub(in crate::tui) fn home(&self) -> &std::path::Path {
        &self.home
    }

    /// Isolated XDG config directory path.
    pub(in crate::tui) fn xdg_config_home(&self) -> &std::path::Path {
        &self.xdg_config_home
    }
}
