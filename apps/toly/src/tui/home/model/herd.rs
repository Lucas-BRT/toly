//! The accounts as armadillos: how each one stands and what can be done with it.

use crate::run::agents::AgentRoute;
use crate::tui::QUOTA_LOW_PERCENT;
use crate::tui::home::model::{
    Action, AlertLevel, Entry, HomeData, JUST_CONNECTED, Member, Reading, first_problem,
};
use crate::tui::quota::all_buckets_left;
use toly_core::{
    AccountConfig, AccountHealth, AccountId, AccountStatus, ModelBucket, StatusLookup,
};
use toly_mascot::{Coat, Posture};

impl<'a> HomeData<'a> {
    pub(in crate::tui::home::model) fn readings(&self) -> Vec<Reading<'a>> {
        let bucket = ModelBucket::default_bucket();
        let mut accounts: Vec<&AccountConfig> = self.accounts.iter().collect();
        // Accounts from before connection times were recorded come first, in file order.
        accounts.sort_by_key(|account| account.connected_at);
        accounts
            .into_iter()
            .map(|account| {
                let status = self.statuses.status_for(&account.id);
                Reading {
                    account,
                    status,
                    health: AccountStatus::classify(account, status, &bucket, self.now),
                }
            })
            .collect()
    }

    pub(in crate::tui::home::model) fn herd(&self, readings: &[Reading<'_>]) -> Vec<Member> {
        let enabled: Vec<_> = readings
            .iter()
            .filter(|reading| reading.account.enabled)
            .collect();
        let providers: Vec<_> = enabled.iter().map(|r| r.account.provider).collect();
        let shared_suffix = shared_name_suffix(enabled.iter().map(|r| r.account.id.as_str()));
        enabled
            .into_iter()
            .zip(Coat::for_connected(&providers))
            .enumerate()
            .map(|(position, (reading, by_position))| {
                let account = reading.account;
                // A recorded shade keeps its armadillo when other accounts come and go.
                let coat = match account.shade {
                    Some(shade) if position > 0 => {
                        Coat::companion(account.provider, usize::from(shade.index()))
                    }
                    _ => by_position,
                };
                let (posture, state) = self.posture(reading);
                let quota_percent = self.quota_percent(reading);
                let compact_state = self.compact_state(reading, quota_percent);
                let recommended_route = self.routes.first().filter(|route| {
                    route
                        .selection
                        .as_ref()
                        .is_ok_and(|selection| selection.account.id == account.id)
                });
                let (balloon_level, balloon) = self.balloon(reading, recommended_route.is_some());
                let (detail, detail_extra) = self.detail(reading, state);
                let id = account.id.as_str();
                Member {
                    name: id
                        .strip_suffix(shared_suffix.as_str())
                        .unwrap_or(id)
                        .to_owned(),
                    id: account.id.clone(),
                    provider: account.provider,
                    coat,
                    posture,
                    state,
                    quota_percent,
                    compact_state,
                    balloon_level,
                    balloon,
                    detail,
                    detail_extra,
                    actions: self.account_actions(reading, readings, recommended_route),
                }
            })
            .collect()
    }

    fn detail(&self, reading: &Reading<'_>, state: &str) -> (String, Option<String>) {
        let account = reading.account;
        let extra = match reading.health {
            // The next step is in the list, and old quota would mislead.
            AccountHealth::AuthRequired | AccountHealth::ProbeError => None,
            AccountHealth::Cooling(left) => {
                left.map(|left| format!("back in {}", toly_core::format_countdown(left)))
            }
            _ => Some(
                self.account_windows_left(reading)
                    .unwrap_or_else(|| "quota unmeasured".to_owned()),
            ),
        };
        let mut parts = vec![
            account.id.to_string(),
            account.provider.to_string(),
            state.to_owned(),
        ];
        if let Some(extra) = &extra {
            parts.push(extra.clone());
        }
        (parts.join(" · "), extra)
    }

    fn route_bucket(&self, reading: &Reading<'a>) -> Option<&'a ModelBucket> {
        self.routes
            .iter()
            .filter_map(|route| route.selection.as_ref().ok())
            .find(|selection| selection.account.id == reading.account.id)
            .map(|selection| &selection.bucket)
    }

    fn first_active_window_bucket(&self, status: &'a AccountStatus) -> Option<&'a ModelBucket> {
        status
            .windows
            .iter()
            .find(|w| w.remaining.is_some() && w.resets_at.is_none_or(|r| r > self.now))
            .map(|w| &w.bucket)
    }

    fn account_bucket(&self, reading: &Reading<'a>) -> Option<&'a ModelBucket> {
        self.route_bucket(reading).or_else(|| {
            reading
                .status
                .and_then(|s| self.first_active_window_bucket(s))
        })
    }

    /// The model family with the least quota left: the routed family is only a guess for
    /// accounts that track several (agy: `gemini` and `claude`), so every family counts.
    fn lowest_family(
        &self,
        reading: &Reading<'a>,
        status: &AccountStatus,
    ) -> Option<(ModelBucket, toly_core::RemainingPercent)> {
        let routed = self
            .account_bucket(reading)
            .cloned()
            .unwrap_or_else(ModelBucket::default_bucket);
        std::iter::once(routed)
            .chain(status.windows.iter().map(|window| window.bucket.clone()))
            .filter_map(|bucket| {
                let left = status.lowest_remaining_percent(&bucket, self.now)?;
                Some((bucket, left))
            })
            // `min_by_key` keeps the first of equals, so the routed family wins ties.
            .min_by_key(|(_, left)| *left)
    }

    fn account_windows_left(&self, reading: &Reading<'a>) -> Option<String> {
        let status = reading.status?;
        all_buckets_left(status, self.now)
    }

    fn balloon(&self, reading: &Reading<'_>, is_recommended: bool) -> (AlertLevel, Option<String>) {
        match reading.health {
            AccountHealth::AuthRequired => (
                AlertLevel::Warn,
                Some("Sign-in needed. Enter runs provider login.".to_owned()),
            ),
            AccountHealth::ProbeError => {
                (AlertLevel::Danger, Some("Last probe failed.".to_owned()))
            }
            AccountHealth::Cooling(left) => (
                AlertLevel::Warn,
                Some(left.map_or_else(
                    || "Cooling down right now.".to_owned(),
                    |duration| {
                        format!(
                            "Resting — back in {}.",
                            toly_core::format_countdown(duration)
                        )
                    },
                )),
            ),
            AccountHealth::Exhausted => {
                (AlertLevel::Danger, Some("Out of quota for now.".to_owned()))
            }
            AccountHealth::Disabled => (AlertLevel::Info, None),
            AccountHealth::Unknown | AccountHealth::Partial | AccountHealth::Ready => {
                let low = reading.status.and_then(|status| {
                    let (bucket, left) = self.lowest_family(reading, status)?;
                    (left.value() < QUOTA_LOW_PERCENT).then(|| {
                        if bucket == ModelBucket::default_bucket() {
                            format!("Running low: {left} left.")
                        } else {
                            format!("Running low ({bucket}): {left} left.")
                        }
                    })
                });
                if low.is_some() {
                    return (AlertLevel::Warn, low);
                }
                let just_connected = reading
                    .account
                    .connected_at
                    .is_some_and(|at| self.now.signed_duration_since(at) < JUST_CONNECTED);
                if just_connected {
                    return (AlertLevel::Info, Some("Just rolled in — ready!".to_owned()));
                }
                if is_recommended {
                    return match self.update {
                        Some(version) => (
                            AlertLevel::Notice,
                            Some(format!("toly {version} is out. Run /update or toly update")),
                        ),
                        None => (AlertLevel::Info, Some("Ready to roll.".to_owned())),
                    };
                }
                (AlertLevel::Info, None)
            }
        }
    }

    fn account_actions(
        &self,
        reading: &Reading<'_>,
        readings: &[Reading<'_>],
        recommended_route: Option<&AgentRoute>,
    ) -> Vec<Entry> {
        let id = reading.account.id.clone();
        let runnable = matches!(
            reading.health,
            AccountHealth::Ready | AccountHealth::Partial | AccountHealth::Unknown
        );
        let mut actions = Vec::new();
        if let Some(route) = recommended_route {
            actions.push(self.run_entry(route).in_section("RECOMMENDED"));
            actions.push(
                Entry::new(
                    "Continue last session",
                    "this account in current folder",
                    Action::ResumeLast(id.clone()),
                )
                .in_section("RECOMMENDED"),
            );
            actions.push(
                Entry::new(
                    "Run with options…",
                    "model, policy, dry run",
                    Action::Options(id.clone()),
                )
                .in_section("RECOMMENDED"),
            );
        } else if runnable {
            actions.push(
                Entry::new(
                    format!("Run {} on {id}", reading.account.provider),
                    "this account only",
                    Action::RunOn(id.clone()),
                )
                .in_section("RECOMMENDED"),
            );
            actions.push(
                Entry::new(
                    "Continue last session",
                    "this account in current folder",
                    Action::ResumeLast(id.clone()),
                )
                .in_section("RECOMMENDED"),
            );
            actions.push(
                Entry::new(
                    "Run with options…",
                    "model, policy, dry run",
                    Action::Options(id.clone()),
                )
                .in_section("RECOMMENDED"),
            );
        }

        // Single problem entry (rendered on the dedicated problem line with its inline button).
        if let Some(problem) = first_problem(readings) {
            actions.push(Entry::new("Fix problem", "", problem.action).in_section("PROBLEM"));
        }

        if !runnable && recommended_route.is_none() {
            actions.push(
                Entry::new(
                    "Run with options…",
                    "model, policy, dry run",
                    Action::Options(id.clone()),
                )
                .in_section("ACCOUNTS"),
            );
        }

        actions.extend([
            Entry::new(
                "Account details",
                "quotas, login, profile",
                Action::Accounts(Some(id)),
            )
            .in_section("ACCOUNTS"),
            Entry::new("Add account", "new isolated profile", Action::Add).in_section("ACCOUNTS"),
            Entry::new(
                "Import installed CLIs",
                "copy existing CLI logins",
                Action::Import,
            )
            .in_section("ACCOUNTS"),
            self.probe_entry(readings).in_section("ACCOUNTS"),
        ]);
        actions
    }

    /// The account `entry` runs or logs in.
    pub(in crate::tui::home::model) fn account_of(&self, entry: &Entry) -> Option<AccountId> {
        match &entry.action {
            Action::Login(id) => Some(id.clone()),
            Action::Run(target) => {
                let route = self.routes.iter().find(|route| &route.target == target)?;
                let selection = route.selection.as_ref().ok()?;
                Some(selection.account.id.clone())
            }
            _ => None,
        }
    }

    fn quota_percent(&self, reading: &Reading<'a>) -> Option<u8> {
        match reading.health {
            AccountHealth::AuthRequired | AccountHealth::ProbeError | AccountHealth::Disabled => {
                None
            }
            AccountHealth::Exhausted => Some(0),
            AccountHealth::Cooling(_)
            | AccountHealth::Unknown
            | AccountHealth::Partial
            | AccountHealth::Ready => {
                let status = reading.status?;
                let bucket = self
                    .account_bucket(reading)
                    .cloned()
                    .unwrap_or_else(ModelBucket::default_bucket);
                status
                    .lowest_remaining_percent(&bucket, self.now)
                    .map(toly_core::RemainingPercent::value)
            }
        }
    }

    fn compact_state(&self, reading: &Reading<'_>, quota_percent: Option<u8>) -> String {
        if self
            .probed
            .is_some_and(|done| !done.contains(&reading.account.id))
        {
            return "checking".to_owned();
        }
        match reading.health {
            AccountHealth::AuthRequired => "login!".to_owned(),
            AccountHealth::Cooling(_) => "cooldown".to_owned(),
            AccountHealth::Exhausted => "0%".to_owned(),
            AccountHealth::ProbeError => "error".to_owned(),
            AccountHealth::Unknown => "not used".to_owned(),
            AccountHealth::Disabled | AccountHealth::Partial | AccountHealth::Ready => {
                quota_percent.map_or_else(|| "ready".to_owned(), |pct| format!("{pct}%"))
            }
        }
    }

    fn posture(&self, reading: &Reading<'_>) -> (Posture, &'static str) {
        if self
            .probed
            .is_some_and(|done| !done.contains(&reading.account.id))
        {
            return (Posture::Trot, Posture::Trot.label());
        }
        match reading.health {
            AccountHealth::AuthRequired => (Posture::Peeking, Posture::Peeking.label()),
            AccountHealth::Cooling(_) => (Posture::Ball, Posture::Ball.label()),
            AccountHealth::Exhausted => (Posture::Ball, "no quota"),
            AccountHealth::ProbeError => (Posture::Open, "probe error"),
            AccountHealth::Unknown => (Posture::Open, "unmeasured"),
            AccountHealth::Disabled | AccountHealth::Partial | AccountHealth::Ready => {
                let just_connected = reading
                    .account
                    .connected_at
                    .is_some_and(|at| self.now.signed_duration_since(at) < JUST_CONNECTED);
                if just_connected {
                    (Posture::Rolling, Posture::Rolling.label())
                } else {
                    (Posture::Open, Posture::Open.label())
                }
            }
        }
    }
}

/// The `-suffix` every account name ends with (`-host` in `claude-host`, `codex-host`), which
/// tells them apart from nothing and is the first thing a narrow caption cuts off. Empty
/// unless there are two names or more and all of them share it.
fn shared_name_suffix<'a>(names: impl Iterator<Item = &'a str>) -> String {
    let names: Vec<&str> = names.collect();
    let Some(first) = names.first() else {
        return String::new();
    };
    let Some(cut) = first.rfind('-').filter(|&cut| cut > 0) else {
        return String::new();
    };
    let suffix = &first[cut..];
    let shared = names.len() > 1
        && names
            .iter()
            .all(|name| name.len() > suffix.len() && name.ends_with(suffix));
    if shared {
        suffix.to_owned()
    } else {
        String::new()
    }
}

#[cfg(test)]
mod name_tests {
    use super::shared_name_suffix;

    #[test]
    fn only_a_suffix_every_name_shares_is_dropped() {
        let names = ["claude-host", "codex-host", "copilot-host"];
        assert_eq!(shared_name_suffix(names.into_iter()), "-host");
        assert_eq!(shared_name_suffix(["claude-a", "claude-b"].into_iter()), "");
        assert_eq!(shared_name_suffix(["claude-host"].into_iter()), "");
        assert_eq!(shared_name_suffix(["host", "a-host"].into_iter()), "");
    }
}
