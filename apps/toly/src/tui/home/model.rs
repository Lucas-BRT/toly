//! Launch decision model, single mascot state, and reusable Menu search entries.

mod entry;
use entry::login_entry;
pub(in crate::tui) use entry::{Action, Entry};
mod herd;
mod search;
mod suggestions;
pub(in crate::tui::home) use suggestions::{provider_display_name, provider_short_name};

use crate::run::agents::{AgentRoute, AgentTarget};
use crate::run::decision::SelectionReason;
use crate::tui::home::OptionsStart;
use crate::tui::maintenance::MaintenanceStart;
use crate::tui::quota::health_label;
use crate::tui::theme::ThemeRole;
use chrono::{DateTime, TimeDelta, Utc};
use std::collections::HashSet;
use toly_core::{AccountConfig, AccountHealth, AccountId, AccountStatus, ModelBucket};
use toly_mascot::{Coat, Posture};

/// For how long after being connected an account rolls in.
const JUST_CONNECTED: TimeDelta = TimeDelta::minutes(10);

/// Prefix that opens the slash-command view inside Menu.
pub(in crate::tui::home) const PALETTE_PREFIX: char = '/';

/// Coat and posture of the single Launch mascot beside the recommendation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::tui::home) struct LaunchMascot {
    pub(in crate::tui::home) coat: Coat,
    pub(in crate::tui::home) posture: Posture,
    pub(in crate::tui::home) has_alert: bool,
}

/// Resolved runnable route displayed on Launch.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::tui::home) struct PrimaryLaunch {
    pub(in crate::tui::home) target: AgentTarget,
    pub(in crate::tui::home) account: AccountConfig,
    #[allow(dead_code)]
    pub(in crate::tui::home) bucket: ModelBucket,
    pub(in crate::tui::home) reason: SelectionReason,
    pub(in crate::tui::home) headline: String,
    pub(in crate::tui::home) quota_text: String,
    pub(in crate::tui::home) quota_role: ThemeRole,
}

#[allow(dead_code)]
impl PrimaryLaunch {
    /// Plain-language sentence explaining why this route was selected.
    pub(in crate::tui::home) fn reason_sentence(&self, folder: &str) -> String {
        match self.reason {
            SelectionReason::Forced => "Explicit account selection.".to_owned(),
            SelectionReason::Chain => match &self.target {
                AgentTarget::Chain(name) => {
                    format!("Fallback chain {name}, ranked by policy.")
                }
                AgentTarget::Provider(_) => {
                    "First available fallback target, ranked by policy.".to_owned()
                }
            },
            SelectionReason::Resume => "Previous account for this conversation.".to_owned(),
            SelectionReason::ProjectPreference => format!(
                "Project preference for {} in {folder}.",
                provider_short_name(self.account.provider)
            ),
            SelectionReason::Policy => "Highest-ranked available account.".to_owned(),
            SelectionReason::PaidUsage => {
                "Paid usage fallback: included quota exhausted.".to_owned()
            }
        }
    }
}

/// Summary shown when no eligible route can run right now.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::tui::home) struct RepairSummary {
    pub(in crate::tui::home) headline: String,
    pub(in crate::tui::home) reason: String,
    pub(in crate::tui::home) quota_text: Option<String>,
    pub(in crate::tui::home) quota_role: ThemeRole,
}

impl Default for RepairSummary {
    fn default() -> Self {
        Self {
            headline: String::new(),
            reason: String::new(),
            quota_text: None,
            quota_role: ThemeRole::Supporting,
        }
    }
}

/// Top-of-screen launch decision on Home.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::tui::home) enum LaunchDecision {
    Primary(PrimaryLaunch),
    Repair(RepairSummary),
}

impl Default for LaunchDecision {
    fn default() -> Self {
        Self::Repair(RepairSummary::default())
    }
}

/// Single highlighted problem with an optional one-key fix on Launch.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::tui::home) struct HomeProblem {
    pub(in crate::tui::home) text: String,
    pub(in crate::tui::home) login_account: Option<AccountId>,
    pub(in crate::tui::home) role: ThemeRole,
    #[allow(dead_code)]
    pub(in crate::tui::home) action: Action,
}

/// What the home is built from.
#[derive(Debug, Clone, Copy)]
pub(in crate::tui) struct HomeData<'a> {
    pub(in crate::tui) accounts: &'a [AccountConfig],
    pub(in crate::tui) statuses: &'a [AccountStatus],
    pub(in crate::tui) routes: &'a [AgentRoute],
    /// While a probe runs, the accounts it has already measured.
    pub(in crate::tui) probed: Option<&'a HashSet<AccountId>>,
    /// A newer release known from the last update check.
    pub(in crate::tui) update: Option<&'a str>,
    pub(in crate::tui) now: DateTime<Utc>,
}

/// The content of the home at one instant.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(in crate::tui) struct HomeModel {
    pub(in crate::tui::home) now: DateTime<Utc>,
    /// Counts summary retained for diagnostics/tests.
    #[allow(dead_code)]
    pub(in crate::tui::home) summary: String,
    /// Top launch decision (eligible route or repair explanation).
    pub(in crate::tui::home) decision: LaunchDecision,
    /// Ordered actionable rows on Launch.
    pub(in crate::tui::home) launch_rows: Vec<Entry>,
    /// Single still/idle mascot beside the Launch decision.
    pub(in crate::tui::home) mascot: Option<LaunchMascot>,
    /// Single highest-priority issue for Row 22.
    pub(in crate::tui::home) issue: Option<HomeProblem>,
    /// Full configured-account comparison shown beside the Launch decision.
    pub(in crate::tui::home) account_panel: Vec<AccountPanelRow>,
    destinations: Vec<Entry>,
    accounts: Vec<Entry>,
    actions: Vec<Entry>,
    commands: Vec<Entry>,
}

/// Cached facts needed to compare and activate one configured account from Launch.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::tui::home) struct AccountPanelRow {
    pub(in crate::tui::home) id: AccountId,
    pub(in crate::tui::home) provider: toly_core::ProviderKind,
    pub(in crate::tui::home) health: AccountHealth,
    pub(in crate::tui::home) status: Option<AccountStatus>,
    pub(in crate::tui::home) checked: String,
    pub(in crate::tui::home) age_short: String,
    pub(in crate::tui::home) repair: Option<String>,
}

impl AccountPanelRow {
    pub(in crate::tui::home) const fn runnable(&self) -> bool {
        matches!(
            self.health,
            AccountHealth::Ready | AccountHealth::Partial | AccountHealth::Unknown
        )
    }
}

fn account_repair(health: AccountHealth) -> Option<String> {
    match health {
        AccountHealth::Disabled => {
            Some("Unavailable: account is disabled. Enable in Accounts.".to_owned())
        }
        AccountHealth::AuthRequired => Some("Log in to enable this account.".to_owned()),
        AccountHealth::ProbeError => {
            Some("Unavailable: quota check failed. Probe to retry.".to_owned())
        }
        AccountHealth::Cooling(_) => Some("Unavailable: account is cooling down.".to_owned()),
        AccountHealth::Exhausted => Some("Unavailable: quota is exhausted until reset.".to_owned()),
        AccountHealth::Ready | AccountHealth::Partial | AccountHealth::Unknown => None,
    }
}

/// An account with what is known about it now.
struct Reading<'a> {
    account: &'a AccountConfig,
    status: Option<&'a AccountStatus>,
    health: AccountHealth,
}

impl HomeModel {
    #[allow(clippy::too_many_lines)]
    pub(in crate::tui) fn new(data: HomeData<'_>) -> Self {
        let readings = data.readings();
        let (decision, launch_rows, mascot_account) = data.launch_plan(&readings);
        let mascot = data.mascot_for(mascot_account.as_ref(), &readings);
        let account_panel = readings
            .iter()
            .map(|reading| AccountPanelRow {
                id: reading.account.id.clone(),
                provider: reading.account.provider,
                health: reading.health,
                status: reading.status.cloned(),
                checked: reading.status.map_or_else(
                    || "Never checked".to_owned(),
                    |status| {
                        status.last_probed_at.map_or_else(
                            || "Never checked".to_owned(),
                            |at| format!("{} ago", crate::tui::quota::span(data.now - at)),
                        )
                    },
                ),
                age_short: reading.status.map_or_else(
                    || "Never".to_owned(),
                    |status| {
                        status.last_probed_at.map_or_else(
                            || "Never".to_owned(),
                            |at| {
                                let delta = (data.now - at).max(TimeDelta::zero());
                                if delta < TimeDelta::minutes(1) {
                                    "Now".to_owned()
                                } else {
                                    crate::tui::quota::span(delta)
                                }
                            },
                        )
                    },
                ),
                repair: account_repair(reading.health),
            })
            .collect();
        let primary_account = match &decision {
            LaunchDecision::Primary(primary) => Some(&primary.account),
            LaunchDecision::Repair(_) => None,
        };
        let issue = data.first_issue(&readings, primary_account);

        let logins: Vec<Entry> = readings
            .iter()
            .filter(|reading| reading.health == AccountHealth::AuthRequired)
            .map(|reading| login_entry(reading.account.id.clone()))
            .collect();

        let summary = if readings.is_empty() {
            "no accounts".to_owned()
        } else {
            let ready = readings
                .iter()
                .filter(|r| r.health == AccountHealth::Ready)
                .count();
            let partial = readings
                .iter()
                .filter(|r| r.health == AccountHealth::Partial)
                .count();
            let unknown = readings
                .iter()
                .filter(|r| r.health == AccountHealth::Unknown)
                .count();
            let mut summary = if ready == readings.len() {
                format!("{ready} ready")
            } else {
                format!("{ready} of {} ready", readings.len())
            };
            if partial > 0 {
                summary = format!("{summary} · {partial} partial");
            }
            if unknown > 0 {
                summary = format!("{summary} · {unknown} not measured");
            }
            if !logins.is_empty() {
                let verb = if logins.len() == 1 { "needs" } else { "need" };
                summary = format!("{summary}, {} {verb} login", logins.len());
            }
            summary
        };

        let accounts: Vec<Entry> = readings
            .iter()
            .map(|reading| Entry {
                section: "ACCOUNTS",
                label: reading.account.id.to_string(),
                detail: format!(
                    "{}, {}",
                    suggestions::provider_display_name(reading.account.provider),
                    health_label(reading.health)
                ),
                aliases: &[],
                action: Action::Accounts(Some(reading.account.id.clone())),
            })
            .collect();

        let mut actions: Vec<Entry> = data
            .routes
            .iter()
            .map(|route| data.run_entry(route))
            .collect();
        actions.extend(logins.iter().cloned());
        for reading in readings
            .iter()
            .filter(|reading| reading.health != AccountHealth::AuthRequired)
        {
            actions.push(
                Entry::new(
                    format!("Log in to {}", reading.account.id),
                    "re-authenticate (leaves toly)",
                    Action::Login(reading.account.id.clone()),
                )
                .with_aliases(&["auth", "reauth", "signin", "sign-in"]),
            );
        }
        actions.push(data.probe_entry(&readings));
        actions.push(
            Entry::new("Add account", "new isolated profile", Action::Add)
                .with_aliases(&["new", "register", "create", "connect"]),
        );
        actions.push(
            Entry::new(
                "Import installed CLIs",
                "copy existing CLI logins",
                Action::Import,
            )
            .with_aliases(&["copy", "migrate", "discover", "credentials"]),
        );
        actions.push(
            Entry::new(
                "Run with options",
                "agent, target, model, policy",
                Action::OptionsTarget(match &decision {
                    LaunchDecision::Primary(p) => Some(p.target.clone()),
                    LaunchDecision::Repair(_) => data.routes.first().map(|r| r.target.clone()),
                }),
            )
            .with_aliases(&["options", "dry run", "model", "policy"]),
        );
        actions.push(
            Entry::new(
                "Setup",
                "background probe timer and shell setup",
                Action::Maintenance(MaintenanceStart::Setup),
            )
            .with_aliases(&["shell", "completion", "daemon", "background", "systemd"]),
        );
        actions.push(
            Entry::new(
                "Updates & uninstall",
                "update toly and provider CLIs, or uninstall",
                Action::Maintenance(MaintenanceStart::Menu),
            )
            .with_aliases(&[
                "update",
                "upgrade",
                "release",
                "version",
                "uninstall",
                "remove",
                "purge",
            ]),
        );
        actions.push(
            Entry::new("Help", "keys of this screen", Action::Help).with_aliases(&[
                "keys",
                "shortcuts",
                "keybindings",
            ]),
        );
        actions.push(
            Entry::new("Quit", "leave toly", Action::Quit)
                .with_aliases(&["exit", "bye", "close", "leave"]),
        );

        Self {
            now: data.now,
            summary,
            decision,
            launch_rows,
            mascot,
            issue,
            account_panel,
            destinations: Self::destinations(),
            accounts,
            actions,
            commands: Self::palette(&logins, !readings.is_empty()),
        }
    }

    /// Stable account ID displayed as the active Launch recommendation, surfaced to the router.
    pub(in crate::tui) const fn displayed_account(&self) -> Option<&AccountId> {
        match &self.decision {
            LaunchDecision::Primary(primary) => Some(&primary.account.id),
            LaunchDecision::Repair(_) => None,
        }
    }

    /// Stable target (`Provider` or `Chain`) displayed as the active Launch recommendation.
    #[allow(dead_code)]
    pub(in crate::tui) const fn displayed_target(&self) -> Option<&AgentTarget> {
        match &self.decision {
            LaunchDecision::Primary(primary) => Some(&primary.target),
            LaunchDecision::Repair(_) => None,
        }
    }

    /// Account ID named by the single login problem, if one needs authentication.
    pub(in crate::tui) fn login_problem_account(&self) -> Option<&AccountId> {
        self.issue
            .as_ref()
            .and_then(|issue| issue.login_account.as_ref())
    }

    /// Starting target when opening Run Options (`o`) from Launch.
    pub(in crate::tui::home) fn options_start(&self) -> OptionsStart {
        match &self.decision {
            LaunchDecision::Primary(primary) => OptionsStart::Agent(primary.target.clone()),
            LaunchDecision::Repair(_) => OptionsStart::Recommended,
        }
    }

    /// Whether any accounts are configured.
    pub(in crate::tui::home) const fn has_accounts(&self) -> bool {
        !self.accounts.is_empty()
    }

    /// Reusable typed destination entries for universal search (`N`).
    #[allow(dead_code)]
    pub(in crate::tui) fn destination_entries(&self) -> &[Entry] {
        &self.destinations
    }

    /// Reusable typed account entries for universal search (`N`).
    #[allow(dead_code)]
    pub(in crate::tui) fn account_entries(&self) -> &[Entry] {
        &self.accounts
    }

    /// Reusable typed action entries (routes, logins, probe, add, import, etc.) for `N`.
    #[allow(dead_code)]
    pub(in crate::tui) fn action_entries(&self) -> &[Entry] {
        &self.actions
    }

    /// Reusable typed slash-command entries for `N`.
    #[allow(dead_code)]
    pub(in crate::tui) fn command_entries(&self) -> &[Entry] {
        &self.commands
    }
}
