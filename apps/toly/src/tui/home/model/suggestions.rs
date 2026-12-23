//! Launch decision, quota/age summary, repair priority, and single-issue status.

use crate::run::agents::{AgentRoute, AgentTarget};
use crate::run::decision::{Selection, SelectionReason};
use crate::tui::QUOTA_LOW_PERCENT;
use crate::tui::home::model::{
    Action, Entry, HomeData, HomeProblem, LaunchDecision, PrimaryLaunch, Reading, RepairSummary,
};
use crate::tui::quota::{QuotaFreshness, QuotaReading, all_buckets_left, span, window_label};
use crate::tui::theme::ThemeRole;
use chrono::TimeDelta;
use std::fmt::Write as _;
use toly_core::{
    AccountConfig, AccountHealth, AccountStatus, ModelBucket, ProviderKind, StatusLookup,
};

/// Maximum quota windows summarised on the Launch decision card.
const MAX_LAUNCH_WINDOWS: usize = 3;

/// Plain-language provider name shown on Launch headings and primary buttons.
pub(in crate::tui::home) const fn provider_display_name(provider: ProviderKind) -> &'static str {
    match provider {
        ProviderKind::Agy => "Antigravity",
        ProviderKind::Claude => "Claude Code",
        ProviderKind::Codex => "Codex",
        ProviderKind::Copilot => "Copilot",
        ProviderKind::Opencode => "OpenCode",
    }
}

/// Short provider noun used inside selection-reason sentences.
#[allow(dead_code)]
pub(in crate::tui::home) const fn provider_short_name(provider: ProviderKind) -> &'static str {
    match provider {
        ProviderKind::Agy => "Antigravity",
        ProviderKind::Claude => "Claude",
        ProviderKind::Codex => "Codex",
        ProviderKind::Copilot => "Copilot",
        ProviderKind::Opencode => "OpenCode",
    }
}

impl HomeData<'_> {
    /// Entry representing one `AgentRoute` for Menu / universal search.
    pub(in crate::tui::home::model) fn run_entry(&self, route: &AgentRoute) -> Entry {
        match &route.selection {
            Ok(selection) => {
                let provider = provider_display_name(selection.account.provider);
                let label = match &route.target {
                    AgentTarget::Chain(chain) => {
                        format!("Run {provider} (chain {chain}): {}", selection.account.id)
                    }
                    AgentTarget::Provider(_) => {
                        format!("Run {provider} on {}", selection.account.id)
                    }
                };
                Entry::new(
                    label,
                    self.route_search_detail(selection),
                    Action::Run(route.target.clone()),
                )
                .with_aliases(&["launch", "start", "exec", "agent"])
            }
            Err(reason) => {
                let label = match &route.target {
                    AgentTarget::Provider(provider) => {
                        format!("Run {}", provider_display_name(*provider))
                    }
                    AgentTarget::Chain(chain) => format!("Run {chain}"),
                };
                Entry::new(label, "no account ready", Action::Explain(reason.clone()))
            }
        }
    }

    fn route_search_detail(&self, selection: &Selection) -> String {
        if selection.reason == SelectionReason::PaidUsage
            || self
                .statuses
                .status_for(&selection.account.id)
                .is_some_and(|status| {
                    status
                        .paid_usage_offer(&selection.bucket, self.now)
                        .is_some()
                })
        {
            return "paid usage, asks first".to_owned();
        }
        if let Some(status) = self.statuses.status_for(&selection.account.id)
            && status.last_probe_error.is_none()
            && let Some(buckets) = all_buckets_left(status, self.now)
        {
            return buckets;
        }
        let (text, _) = self.quota_summary(
            selection.account.provider,
            self.statuses.status_for(&selection.account.id),
            &selection.bucket,
            selection.reason,
        );
        text
    }

    pub(in crate::tui::home::model) fn probe_entry(&self, readings: &[Reading<'_>]) -> Entry {
        let detail = if self.probed.is_some() {
            "in progress".to_owned()
        } else {
            readings
                .iter()
                .filter_map(|reading| reading.status?.last_probed_at)
                .max()
                .map_or_else(
                    || "never checked".to_owned(),
                    |at| {
                        let age = self.now.signed_duration_since(at).max(TimeDelta::zero());
                        format!("checked {} ago", span(age))
                    },
                )
        };
        Entry::new("Probe quotas", detail, Action::Probe)
            .with_aliases(&["refresh", "check", "quota", "sync", "poll"])
    }

    /// Resolves the Launch decision and ordered actionable rows directly from `self.routes`
    /// without reconstructing or re-sorting a second account list.
    pub(in crate::tui::home::model) fn launch_plan(
        &self,
        readings: &[Reading<'_>],
    ) -> (LaunchDecision, Vec<Entry>, Option<AccountConfig>) {
        if readings.is_empty() {
            let decision = LaunchDecision::Repair(RepairSummary {
                headline: "No accounts configured".to_owned(),
                reason: "Import an existing CLI login or add an isolated account.".to_owned(),
                quota_text: None,
                quota_role: ThemeRole::Supporting,
            });
            let rows = vec![
                Entry::new(
                    "Import installed CLIs",
                    "copy existing CLI logins",
                    Action::Import,
                )
                .in_section("PRIMARY"),
                Entry::new("Add account", "new isolated profile", Action::Add)
                    .in_section("PRIMARY"),
            ];
            return (decision, rows, None);
        }

        if let Some((route, selection)) = self
            .routes
            .iter()
            .find_map(|route| route.selection.as_ref().ok().map(|sel| (route, sel)))
        {
            let status = self.statuses.status_for(&selection.account.id);
            let (quota_text, quota_role) = self.quota_summary(
                selection.account.provider,
                status,
                &selection.bucket,
                selection.reason,
            );
            let provider_name = provider_display_name(selection.account.provider);
            let headline = match &route.target {
                AgentTarget::Provider(_) => format!("{provider_name} on {}", selection.account.id),
                AgentTarget::Chain(chain) => {
                    format!(
                        "{provider_name} on {} (chain {chain})",
                        selection.account.id
                    )
                }
            };
            let run_label = match &route.target {
                AgentTarget::Provider(_) => format!("Run {provider_name}"),
                AgentTarget::Chain(chain) => format!("Run {provider_name} (chain {chain})"),
            };
            let id = selection.account.id.clone();
            let primary = PrimaryLaunch {
                target: route.target.clone(),
                account: selection.account.clone(),
                bucket: selection.bucket.clone(),
                reason: selection.reason,
                headline,
                quota_text,
                quota_role,
            };
            let rows = vec![
                Entry::new(run_label, "", Action::Run(route.target.clone())).in_section("PRIMARY"),
                Entry::new(format!("Continue last on {id}"), "", Action::ResumeLast(id))
                    .in_section("PRIMARY"),
                Entry::new(
                    "Run with options",
                    "",
                    Action::OptionsTarget(Some(route.target.clone())),
                )
                .in_section("PRIMARY"),
                Entry::new(
                    format!("Accounts ({})", readings.len()),
                    "",
                    Action::Accounts(None),
                )
                .in_section("SECONDARY"),
                Entry::new("Sessions", "", Action::Sessions(None)).in_section("SECONDARY"),
            ];
            let mascot_account = Some(selection.account.clone());
            return (LaunchDecision::Primary(primary), rows, mascot_account);
        }

        // No eligible route exists: select the first appropriate repair based on actual cause.
        self.no_route_repair(readings)
    }

    fn no_route_repair(
        &self,
        readings: &[Reading<'_>],
    ) -> (LaunchDecision, Vec<Entry>, Option<AccountConfig>) {
        let total = readings.len();
        let enabled_count = readings.iter().filter(|r| r.account.enabled).count();
        if enabled_count == 0
            && !readings.iter().any(|r| {
                matches!(
                    r.health,
                    AccountHealth::AuthRequired | AccountHealth::ProbeError
                )
            })
        {
            let rows = vec![
                Entry::new("Open accounts", "", Action::Accounts(None)).in_section("PRIMARY"),
                Entry::new("Add account", "", Action::Add).in_section("PRIMARY"),
                Entry::new("Import installed CLIs", "", Action::Import).in_section("PRIMARY"),
            ];
            return (
                LaunchDecision::Repair(RepairSummary {
                    headline: "No enabled accounts".to_owned(),
                    reason: "Enable an account in Accounts or add a new one.".to_owned(),
                    quota_text: None,
                    quota_role: ThemeRole::Supporting,
                }),
                rows,
                None,
            );
        }

        let (headline, reason, quota_role, primary_row, mascot_account) =
            self.repair_cause(readings);
        let mut rows = vec![primary_row];
        if rows[0].action != Action::Probe {
            rows.push(self.probe_entry(readings).in_section("PRIMARY"));
        }
        rows.push(
            Entry::new(
                "Run with options",
                "",
                Action::OptionsTarget(self.routes.first().map(|r| r.target.clone())),
            )
            .in_section("PRIMARY"),
        );
        rows.push(
            Entry::new(format!("Accounts ({total})"), "", Action::Accounts(None))
                .in_section("SECONDARY"),
        );
        rows.push(Entry::new("Sessions", "", Action::Sessions(None)).in_section("SECONDARY"));
        (
            LaunchDecision::Repair(RepairSummary {
                headline,
                reason,
                quota_text: None,
                quota_role,
            }),
            rows,
            mascot_account,
        )
    }

    fn repair_cause(
        &self,
        readings: &[Reading<'_>],
    ) -> (String, String, ThemeRole, Entry, Option<AccountConfig>) {
        if let Some(auth) = readings
            .iter()
            .find(|r| r.health == AccountHealth::AuthRequired)
        {
            let auth_count = readings
                .iter()
                .filter(|r| r.health == AccountHealth::AuthRequired)
                .count();
            let reason = if auth_count == 1 {
                format!("{} needs login before running.", auth.account.id)
            } else {
                format!(
                    "{} and {} more need login.",
                    auth.account.id,
                    auth_count - 1
                )
            };
            let row = Entry::new(
                format!("Log in to {}", auth.account.id),
                "",
                Action::Login(auth.account.id.clone()),
            )
            .in_section("PRIMARY");
            return (
                "No eligible account".to_owned(),
                reason,
                ThemeRole::Attention,
                row,
                Some(auth.account.clone()),
            );
        }
        if let Some(err) = readings
            .iter()
            .find(|r| r.health == AccountHealth::ProbeError)
        {
            return (
                "No eligible account".to_owned(),
                format!("{} probe failed.", err.account.id),
                ThemeRole::Failure,
                self.probe_entry(readings).in_section("PRIMARY"),
                Some(err.account.clone()),
            );
        }
        if let Some((cooling, left)) = readings.iter().find_map(|r| match r.health {
            AccountHealth::Cooling(left) => Some((r, left)),
            _ => None,
        }) {
            let reason = left.map_or_else(
                || format!("{} is in cooldown.", cooling.account.id),
                |duration| format!("{} resets in {}.", cooling.account.id, span(duration)),
            );
            let row = Entry::new(
                format!("View cooldown on {}", cooling.account.id),
                "",
                Action::Accounts(Some(cooling.account.id.clone())),
            )
            .in_section("PRIMARY");
            return (
                "All accounts in cooldown".to_owned(),
                reason,
                ThemeRole::Attention,
                row,
                Some(cooling.account.clone()),
            );
        }
        if let Some(exhausted) = readings
            .iter()
            .find(|r| r.health == AccountHealth::Exhausted)
        {
            let row = Entry::new(
                format!("View quota for {}", exhausted.account.id),
                "",
                Action::Accounts(Some(exhausted.account.id.clone())),
            )
            .in_section("PRIMARY");
            return (
                "All accounts out of quota".to_owned(),
                format!("{} has no included quota left.", exhausted.account.id),
                ThemeRole::Failure,
                row,
                Some(exhausted.account.clone()),
            );
        }
        let reason = self
            .routes
            .iter()
            .find_map(|r| r.selection.as_ref().err().cloned())
            .unwrap_or_else(|| "No account is ready right now.".to_owned());
        let first_enabled = readings
            .iter()
            .find(|r| r.account.enabled)
            .map(|r| r.account.clone());
        (
            "No eligible route".to_owned(),
            reason,
            ThemeRole::Attention,
            self.probe_entry(readings).in_section("PRIMARY"),
            first_enabled,
        )
    }

    /// Formats labelled quota windows and checked age for the displayed route without ever
    /// claiming measured quota for unknown accounts or free quota for paid usage.
    pub(in crate::tui::home::model) fn quota_summary(
        &self,
        provider: ProviderKind,
        status: Option<&AccountStatus>,
        bucket: &ModelBucket,
        reason: SelectionReason,
    ) -> (String, ThemeRole) {
        if reason == SelectionReason::PaidUsage
            || status.is_some_and(|s| s.paid_usage_offer(bucket, self.now).is_some())
        {
            let age = status
                .and_then(|s| s.last_probed_at)
                .map(|at| self.now.signed_duration_since(at).max(TimeDelta::zero()));
            let text = age.map_or_else(
                || "Paid usage, asks before launch".to_owned(),
                |age| format!("Paid usage, asks before launch, Checked {} ago", span(age)),
            );
            return (text, ThemeRole::Attention);
        }
        let Some(status) = status else {
            return (
                "Quota unknown, not yet checked".to_owned(),
                ThemeRole::Supporting,
            );
        };
        let probed_at = status.last_probed_at;
        let probe_failed = status.last_probe_error.is_some();
        let (mut parts, mut role) = self.window_parts(provider, status, bucket);

        if parts.is_empty() {
            if let Some(budget) = status.key_budget.as_ref() {
                role = worse_role(
                    role,
                    if probe_failed {
                        ThemeRole::Attention
                    } else {
                        ThemeRole::Healthy
                    },
                );
                parts.push(budget.summary_line(probe_failed));
            }
            for metric in &status.metrics {
                let expired = metric.request_quota_expired_at(self.now);
                role = worse_role(
                    role,
                    if probe_failed || expired {
                        ThemeRole::Attention
                    } else {
                        ThemeRole::Healthy
                    },
                );
                parts.push(metric.summary_line(probe_failed || expired));
            }
        }

        if parts.is_empty() {
            return self.unmeasured_summary(status, bucket, probed_at, probe_failed);
        }

        let mut summary = parts.join(", ");
        if probe_failed {
            summary.push_str(", Probe failed");
            role = worse_role(role, ThemeRole::Failure);
        } else if let Some(at) = probed_at {
            let age = self.now.signed_duration_since(at).max(TimeDelta::zero());
            let _ = write!(summary, ", Checked {} ago", span(age));
        }
        (summary, role)
    }

    fn window_parts(
        &self,
        provider: ProviderKind,
        status: &AccountStatus,
        bucket: &ModelBucket,
    ) -> (Vec<String>, ThemeRole) {
        let probed_at = status.last_probed_at;
        let probe_failed = status.last_probe_error.is_some();
        let default_bucket = ModelBucket::default_bucket();
        let mut windows: Vec<_> = status
            .windows
            .iter()
            .filter(|w| w.bucket == *bucket || w.bucket == default_bucket)
            .filter(|w| w.remaining.is_some() || w.is_unlimited())
            .collect();
        if windows.is_empty() && *bucket == default_bucket {
            windows = status
                .windows
                .iter()
                .filter(|w| w.remaining.is_some() || w.is_unlimited())
                .collect();
        }
        let mut parts = Vec::new();
        let mut role = ThemeRole::Supporting;
        for window in windows.into_iter().take(MAX_LAUNCH_WINDOWS) {
            let label = window_label(Some(provider), window);
            let reading = QuotaReading::from_window(window, probed_at, probe_failed, self.now);
            role = worse_role(role, reading.role(false));
            parts.push(format_window_piece(&label, reading));
        }
        (parts, role)
    }

    fn unmeasured_summary(
        &self,
        status: &AccountStatus,
        bucket: &ModelBucket,
        probed_at: Option<chrono::DateTime<chrono::Utc>>,
        probe_failed: bool,
    ) -> (String, ThemeRole) {
        if status.has_unlimited_quota(bucket) {
            return ("Unlimited".to_owned(), ThemeRole::Healthy);
        }
        if probe_failed {
            return ("Quota unknown, probe failed".to_owned(), ThemeRole::Failure);
        }
        if let Some(at) = probed_at {
            let age = self.now.signed_duration_since(at).max(TimeDelta::zero());
            return (
                format!("Quota unknown, checked {} ago", span(age)),
                ThemeRole::Supporting,
            );
        }
        (
            "Quota unknown, not yet checked".to_owned(),
            ThemeRole::Supporting,
        )
    }

    /// Single highest-priority issue for the status row (Row 22), naming the problem account
    /// when login is required. A release notice never displaces a runnable primary action.
    pub(in crate::tui::home::model) fn first_issue(
        &self,
        readings: &[Reading<'_>],
        primary_account: Option<&AccountConfig>,
    ) -> Option<HomeProblem> {
        let auth: Vec<_> = readings
            .iter()
            .filter(|r| r.health == AccountHealth::AuthRequired)
            .collect();
        if let Some(first) = auth.first() {
            let text = match auth.len() {
                1 => format!("{} needs login.  l Log in", first.account.id),
                n => format!(
                    "{} and {} more need login.  l Log in",
                    first.account.id,
                    n - 1
                ),
            };
            return Some(HomeProblem {
                text,
                login_account: Some(first.account.id.clone()),
                role: ThemeRole::Attention,
                action: Action::Login(first.account.id.clone()),
            });
        }
        if let Some(err) = readings
            .iter()
            .find(|r| r.health == AccountHealth::ProbeError)
        {
            return Some(HomeProblem {
                text: format!("{} probe failed.  r Probe", err.account.id),
                login_account: None,
                role: ThemeRole::Failure,
                action: Action::Probe,
            });
        }
        if let Some(ex) = readings
            .iter()
            .find(|r| r.health == AccountHealth::Exhausted)
        {
            return Some(HomeProblem {
                text: format!("{} out of quota.", ex.account.id),
                login_account: None,
                role: ThemeRole::Failure,
                action: Action::Accounts(Some(ex.account.id.clone())),
            });
        }
        if let Some(account) = primary_account
            && let Some(route) = self
                .routes
                .iter()
                .find_map(|r| r.selection.as_ref().ok())
                .filter(|sel| sel.account.id == account.id)
            && route.reason != SelectionReason::PaidUsage
            && let Some(status) = self.statuses.status_for(&account.id)
            && let Some(left) = status.lowest_remaining_percent(&route.bucket, self.now)
            && left.value() < QUOTA_LOW_PERCENT
        {
            return Some(HomeProblem {
                text: format!("{} low quota: {left} left.", account.id),
                login_account: None,
                role: ThemeRole::Attention,
                action: Action::Accounts(Some(account.id.clone())),
            });
        }
        self.update.map(|version| HomeProblem {
            text: format!("toly {version} is out.  /update"),
            login_account: None,
            role: ThemeRole::Attention,
            action: Action::Maintenance(crate::tui::maintenance::MaintenanceStart::Menu),
        })
    }
}

const fn worse_role(current: ThemeRole, candidate: ThemeRole) -> ThemeRole {
    const fn rank(role: ThemeRole) -> u8 {
        match role {
            ThemeRole::Failure => 3,
            ThemeRole::Attention => 2,
            ThemeRole::Healthy => 1,
            _ => 0,
        }
    }
    if rank(candidate) > rank(current) {
        candidate
    } else {
        current
    }
}

fn format_window_piece(label: &str, reading: QuotaReading) -> String {
    match reading {
        QuotaReading::Measured {
            remaining,
            freshness: QuotaFreshness::Fresh,
            ..
        } => format!("{label} {remaining} left"),
        QuotaReading::Measured {
            remaining,
            freshness: QuotaFreshness::Stale,
            ..
        } => format!("{label} ~{remaining} left"),
        QuotaReading::Measured {
            remaining,
            freshness: QuotaFreshness::ProbeFailed,
            ..
        } => format!("{label} {remaining} left (stale)"),
        QuotaReading::ResetExpected => format!("{label} reset expected (unverified)"),
        QuotaReading::Unlimited => format!("{label} unlimited"),
        QuotaReading::Unknown { .. } => format!("{label} unknown"),
    }
}
