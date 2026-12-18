//! What the home says about the accounts: armadillos, alert, suggestions and search.

mod entry;
use entry::login_entry;
pub(in crate::tui::home) use entry::{Action, Entry};
mod herd;
mod search;
mod suggestions;

use crate::run::agents::AgentRoute;
use chrono::{DateTime, TimeDelta, Utc};
use std::collections::HashSet;
use toly_core::{AccountConfig, AccountHealth, AccountId, AccountStatus, ProviderKind};
use toly_mascot::{Coat, Posture};

/// Most suggestions listed under the prompt.
pub(in crate::tui::home) const MAX_SUGGESTIONS: usize = 5;

/// For how long after being connected an account rolls in.
const JUST_CONNECTED: TimeDelta = TimeDelta::minutes(10);

/// Prefix that opens the command palette.
pub(in crate::tui::home) const PALETTE_PREFIX: char = '/';

/// Severity of a home banner or mascot balloon, ordered from calmest to most urgent.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord)]
pub(in crate::tui::home) enum AlertLevel {
    /// Passive status such as "Ready to roll.".
    #[default]
    Info,
    /// Non-urgent guidance such as first-use prompt or newer release.
    Notice,
    /// Actionable warning such as login needed, cooldown or low quota.
    Warn,
    /// Blocking error such as failed probe, exhausted quota or no ready account.
    Danger,
}

/// The armadillo of one account.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::tui::home) struct Member {
    pub(in crate::tui::home) id: AccountId,
    /// The name under the armadillo: the id without a suffix every account shares.
    pub(in crate::tui::home) name: String,
    pub(in crate::tui::home) provider: ProviderKind,
    pub(in crate::tui::home) coat: Coat,
    pub(in crate::tui::home) posture: Posture,
    /// The state in words, so that it does not depend on the drawing or on colour.
    pub(in crate::tui::home) state: &'static str,
    /// Lowest active remaining quota percentage (`0..=100`) when measured.
    pub(in crate::tui::home) quota_percent: Option<u8>,
    /// Short plain-language state shown beneath the mascot (`45%`, `login!`, `ready`, `not used`).
    pub(in crate::tui::home) compact_state: String,
    /// Severity of `balloon`, so urgent alerts beat passive chatter.
    pub(in crate::tui::home) balloon_level: AlertLevel,
    /// What this armadillo says in the speech balloon while selected.
    pub(in crate::tui::home) balloon: Option<String>,
    /// Everything shown about the account while it is selected.
    pub(in crate::tui::home) detail: String,
    /// Quota or cooldown tail of `detail`, rendered separately for styling.
    pub(in crate::tui::home) detail_extra: Option<String>,
    /// The lines listed while it is selected.
    pub(in crate::tui::home) actions: Vec<Entry>,
}

impl Member {
    /// The state, when the account needs attention.
    pub(in crate::tui::home) fn alert(&self) -> Option<&'static str> {
        let fine = [Posture::Open.label(), Posture::Rolling.label()];
        Some(self.state).filter(|state| !fine.contains(state))
    }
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

/// Single highlighted problem with an inline fix button on Home.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::tui::home) struct HomeProblem {
    pub(in crate::tui::home) text: String,
    pub(in crate::tui::home) button: &'static str,
    pub(in crate::tui::home) action: Action,
}

/// The content of the home at one instant.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(in crate::tui) struct HomeModel {
    /// Counts shown in the title.
    pub(in crate::tui::home) summary: String,
    /// Severity of `alert`.
    pub(in crate::tui::home) alert_level: AlertLevel,
    /// What the mascot says, one thing at a time.
    pub(in crate::tui::home) alert: Option<String>,
    /// First actionable problem across accounts with a direct fix button.
    pub(in crate::tui::home) problem: Option<HomeProblem>,
    /// Enabled accounts from the first connected, which is the main armadillo.
    pub(in crate::tui::home) herd: Vec<Member>,
    /// The armadillo of the account the first suggestion is about, else the main one.
    pub(in crate::tui::home) recommended: usize,
    pub(in crate::tui::home) suggestions: Vec<Entry>,
    accounts: Vec<Entry>,
    actions: Vec<Entry>,
    commands: Vec<Entry>,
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
        let herd = data.herd(&readings);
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
            // "4 ready" beside 5 accounts reads like one went missing.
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
                summary = format!("{summary} · {} {verb} login", logins.len());
            }
            summary
        };
        let accounts = readings
            .iter()
            .map(|reading| Entry {
                section: "ACCOUNTS",
                label: reading.account.id.to_string(),
                detail: format!(
                    "{}, {}",
                    reading.account.provider,
                    plain_health_label(reading.health)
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
                .with_aliases(&["auth", "reauth", "signin"]),
            );
        }
        actions.push(data.probe_entry(&readings));
        actions.push(
            Entry::new("Add account", "new isolated profile", Action::Add)
                .with_aliases(&["new", "register", "create"]),
        );
        actions.push(
            Entry::new(
                "Import installed CLIs",
                "copy existing CLI logins",
                Action::Import,
            )
            .with_aliases(&["copy", "migrate", "discover"]),
        );
        actions.push(
            Entry::new(
                "Open accounts",
                "quotas, login, profile",
                Action::Accounts(None),
            )
            .with_aliases(&["profiles", "list"]),
        );
        actions.push(
            Entry::new(
                "Telemetry",
                "cache hits, tokens, latency",
                Action::Telemetry(None),
            )
            .with_aliases(&["metrics", "stats", "cost"]),
        );
        let suggestions = data.suggestions(&readings, &logins);
        let recommended = data
            .routes
            .iter()
            .find_map(|route| route.selection.as_ref().ok())
            .and_then(|sel| herd.iter().position(|member| member.id == sel.account.id))
            .or_else(|| {
                herd.iter().position(|member| {
                    matches!(
                        readings
                            .iter()
                            .find(|r| r.account.id == member.id)
                            .map(|r| r.health),
                        Some(AccountHealth::Ready | AccountHealth::Partial)
                    )
                })
            })
            .unwrap_or(0);
        let (alert_level, alert) = data
            .alert_with_level(&readings)
            .map_or((AlertLevel::Info, None), |(level, text)| {
                (level, Some(text))
            });
        let problem = first_problem(&readings);
        Self {
            summary,
            alert_level,
            alert,
            problem,
            herd,
            recommended,
            suggestions,
            accounts,
            actions,
            commands: Self::palette(&logins, !readings.is_empty()),
        }
    }

    /// Resolves what the top banner shows for `selected` account, preserving alert priority:
    /// an explicitly selected account's own warning/error takes focus; on the default home
    /// view global alert priority (`AuthRequired > ProbeError > AllUnavailable > LowQuota > Update`)
    /// always beats passive chatter such as "Ready to roll.".
    pub(in crate::tui::home) fn banner(
        &self,
        selected: usize,
        explicit_account: bool,
    ) -> Option<(AlertLevel, &str)> {
        let member_banner = self.herd.get(selected).and_then(|member| {
            member
                .balloon
                .as_deref()
                .map(|text| (member.balloon_level, text))
        });
        let global_banner = self.alert.as_deref().map(|text| (self.alert_level, text));

        if explicit_account {
            match (member_banner, global_banner) {
                (Some((level, text)), _) if level >= AlertLevel::Warn => Some((level, text)),
                (_, Some((level, text))) if level >= AlertLevel::Warn => Some((level, text)),
                (Some(member), _) => Some(member),
                (None, Some(global)) => Some(global),
                (None, None) => None,
            }
        } else {
            global_banner.or(member_banner)
        }
    }
}

/// First actionable account problem shown as a single fixable line on Home.
pub(in crate::tui::home::model) fn first_problem(readings: &[Reading<'_>]) -> Option<HomeProblem> {
    let auth: Vec<_> = readings
        .iter()
        .filter(|r| r.health == AccountHealth::AuthRequired)
        .collect();
    if let Some(first) = auth.first() {
        let text = match auth.len() {
            1 => format!("{} needs login", first.account.id),
            n => format!("{} and {} more need login", first.account.id, n - 1),
        };
        return Some(HomeProblem {
            text,
            button: "Log in",
            action: Action::Login(first.account.id.clone()),
        });
    }
    if let Some(r) = readings
        .iter()
        .find(|r| r.health == AccountHealth::ProbeError)
    {
        return Some(HomeProblem {
            text: format!("{} probe failed", r.account.id),
            button: "Probe",
            action: Action::Probe,
        });
    }
    if let Some(r) = readings
        .iter()
        .find(|r| r.health == AccountHealth::Exhausted)
    {
        return Some(HomeProblem {
            text: format!("{} out of quota", r.account.id),
            button: "Details",
            action: Action::Accounts(Some(r.account.id.clone())),
        });
    }
    None
}

/// Plain-language health label for Home search rows.
const fn plain_health_label(health: AccountHealth) -> &'static str {
    match health {
        AccountHealth::Disabled => "disabled",
        AccountHealth::AuthRequired => "login needed",
        AccountHealth::ProbeError => "probe error",
        AccountHealth::Cooling(_) => "cooling down",
        AccountHealth::Exhausted => "out of quota",
        AccountHealth::Partial => "partial",
        AccountHealth::Unknown => "not measured",
        AccountHealth::Ready => "ready",
    }
}
