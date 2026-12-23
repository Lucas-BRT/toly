//! The routing settings as the dashboard shows and changes them.

use crate::app::App;
use crate::commands::use_;
use crate::run::builtin_chains;
use crate::run::builtin_chains::BuiltinChain;
use crate::tui;
use crate::tui::RoutingChange;
use anyhow::{Result, bail};
use chrono::Utc;
use std::collections::BTreeSet;
use toly_core::{
    AccountConfig, AccountHealth, AccountRouter, AccountStatus, ChainName, FallbackTarget,
    ModelBucket, StatusLookup, Unavailability,
};
use toly_store::{ProjectConfig, RuntimeState};

/// `view` filled in with what the project, the configuration and the readings say.
pub(in crate::commands::dash) fn routing_view(
    app: &App,
    project: Option<&ProjectConfig>,
    state: &RuntimeState,
    mut view: tui::RoutingView,
) -> tui::RoutingView {
    let now = Utc::now();
    let bucket = ModelBucket::default_bucket();
    view.project_policy = project.and_then(|project| project.default_policy);
    view.project_chain = project.and_then(|project| project.fallback_chain.clone());
    let accounts = &app.config.accounts;
    let mut providers: Vec<_> = accounts.iter().map(|account| account.provider).collect();
    providers.sort_unstable();
    providers.dedup();
    let router = AccountRouter::new(view.project_policy.unwrap_or(app.config.default_policy));
    view.preferences = providers
        .iter()
        .copied()
        .map(|provider| tui::Preference {
            provider,
            current: project
                .and_then(|project| project.preferred_account_for(provider))
                .cloned(),
            choices: accounts
                .iter()
                .filter(|account| account.provider == provider)
                .map(|account| account.id.clone())
                .collect(),
        })
        .collect();
    view.queues = providers
        .into_iter()
        .map(|provider| {
            let preferred = project.and_then(|p| p.preferred_account_for(provider));
            let mut ranked =
                router.rank_provider(accounts, &state.statuses, provider, &bucket, now);
            if let Some(pref_id) = preferred
                && let Some(pos) = ranked
                    .iter()
                    .position(|(acc, unavail)| &acc.id == pref_id && unavail.is_none())
            {
                let item = ranked.remove(pos);
                ranked.insert(0, item);
            }
            let entries = ranked
                .into_iter()
                .map(|(account, unavail)| {
                    let status = state.statuses.status_for(&account.id);
                    let label = queue_entry_label(account, status, unavail.as_ref(), &bucket, now);
                    tui::QueueEntry {
                        id: account.id.clone(),
                        status: label,
                        available: unavail.is_none(),
                        preferred: preferred == Some(&account.id),
                    }
                })
                .collect();
            tui::ProviderQueue { provider, entries }
        })
        .collect();
    view.chains = builtin_chains::chain_names(&app.config)
        .into_iter()
        .map(|name| {
            let built_in = BuiltinChain::named(&app.config, name.as_str());
            let targets = built_in.map_or_else(
                || {
                    app.config
                        .fallback_chains
                        .get(&name)
                        .cloned()
                        .unwrap_or_default()
                },
                |chain| chain.targets(accounts, &state.statuses, router, now),
            );
            tui::ChainSummary {
                targets: targets.iter().map(target_label).collect(),
                built_in: built_in.is_some(),
                name,
            }
        })
        .collect();
    view.known_targets = known_targets(accounts, state)
        .iter()
        .map(target_label)
        .collect();
    view
}

/// The targets a chain can usefully name: the default limit of each provider with an
/// account, and every other limit or model a reading of those accounts showed. The
/// default one of a provider comes first.
pub(in crate::commands::dash) fn known_targets(
    accounts: &[AccountConfig],
    state: &RuntimeState,
) -> Vec<FallbackTarget> {
    let default = ModelBucket::default_bucket();
    let mut known = BTreeSet::new();
    for account in accounts {
        let readings = state.statuses.status_for(&account.id);
        let buckets = readings.into_iter().flat_map(|status| {
            status
                .windows
                .iter()
                .map(|window| &window.bucket)
                .chain(status.model_buckets.keys())
        });
        for bucket in std::iter::once(&default).chain(buckets) {
            known.insert((account.provider, *bucket != default, bucket.clone()));
        }
    }
    known
        .into_iter()
        .map(|(provider, _, bucket)| FallbackTarget::new(provider, bucket))
        .collect()
}

/// Writes a chain of the user to the configuration as it is now.
pub(in crate::commands::dash) fn save_chain(
    app: &mut App,
    name: ChainName,
    targets: &[String],
    new: bool,
) -> Result<()> {
    let targets = targets
        .iter()
        .map(|target| target.parse())
        .collect::<Result<Vec<FallbackTarget>, _>>()?;
    if targets.is_empty() {
        bail!("a chain needs a target");
    }
    app.with_current_config(|locked| {
        if new {
            ChainName::for_new_chain(name.as_str())?;
            if builtin_chains::chain_names(&locked.config).contains(&name) {
                bail!("a chain called '{name}' already exists");
            }
        } else if !locked.config.fallback_chains.contains_key(&name) {
            bail!("the chain '{name}' is no longer configured");
        }
        locked.config.fallback_chains.insert(name, targets);
        locked.save_config()
    })
}

pub(in crate::commands::dash) fn delete_chain(app: &mut App, name: &ChainName) -> Result<()> {
    app.with_current_config(|locked| {
        if locked.config.fallback_chains.remove(name).is_none() {
            bail!("the chain '{name}' is no longer configured");
        }
        locked.save_config()
    })
}

/// A target as short as it can be written: the default bucket goes without saying.
fn target_label(target: &FallbackTarget) -> String {
    if target.bucket == ModelBucket::default_bucket() {
        target.provider.to_string()
    } else {
        target.to_string()
    }
}

/// Makes one change of the routing screen to a project file.
pub(in crate::commands::dash) fn apply_to_project(
    app: &App,
    project: &mut ProjectConfig,
    change: RoutingChange,
) -> Result<()> {
    match change {
        RoutingChange::ProjectPolicy(policy) => project.default_policy = policy,
        RoutingChange::ProjectChain(chain) => {
            if let Some(name) = &chain {
                use_::ensure_known_chain(&app.config, name)?;
            }
            project.fallback_chain = chain;
        }
        RoutingChange::Preferred(provider, Some(id)) => {
            app.account(&id)?.ensure_provider(Some(provider))?;
            project
                .preferred_accounts
                .insert(provider.as_str().to_owned(), id);
        }
        RoutingChange::Preferred(provider, None) => {
            project.preferred_accounts.remove(provider.as_str());
        }
        RoutingChange::GlobalPolicy(_)
        | RoutingChange::SaveChain { .. }
        | RoutingChange::DeleteChain(_) => bail!("not a project setting"),
    }
    Ok(())
}

fn queue_entry_label(
    account: &AccountConfig,
    status: Option<&AccountStatus>,
    unavail: Option<&Unavailability>,
    bucket: &ModelBucket,
    now: chrono::DateTime<Utc>,
) -> String {
    match unavail {
        None => {
            let pct = status.and_then(|st| {
                st.lowest_remaining_percent(bucket, now).or_else(|| {
                    st.windows
                        .iter()
                        .filter(|w| w.resets_at.is_none_or(|reset| reset > now))
                        .filter_map(|w| w.remaining)
                        .min()
                })
            });
            if let Some(pct) = pct {
                pct.to_string()
            } else if AccountStatus::classify(account, status, bucket, now)
                == AccountHealth::Unknown
            {
                "unknown".to_owned()
            } else {
                "ready".to_owned()
            }
        }
        Some(Unavailability::LoginRequired(_)) => "login needed ✗".to_owned(),
        Some(Unavailability::Disabled) => "off ✗".to_owned(),
        Some(Unavailability::BlockedUntil(until)) => {
            let left = (*until - now).max(chrono::TimeDelta::zero());
            format!("cooldown {} ✗", toly_core::format_countdown(left))
        }
        Some(Unavailability::Exhausted) => "0% ✗".to_owned(),
        Some(Unavailability::QuotaUnconfirmed) => "unmeasured ✗".to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::queue_entry_label;
    use chrono::{TimeDelta, Utc};
    use toly_core::{
        AccountConfig, AccountStatus, ModelBucket, ProviderKind, QuotaWindow, RemainingPercent,
    };

    #[test]
    fn queue_entry_label_reports_unknown_for_unmeasured_account() {
        let account = AccountConfig::new(
            "opencode-host".parse().expect("id"),
            ProviderKind::Opencode,
            "OpenCode Host".parse().expect("label"),
        );
        let label = queue_entry_label(
            &account,
            None,
            None,
            &ModelBucket::default_bucket(),
            Utc::now(),
        );
        assert_eq!(label, "unknown");
    }

    #[test]
    fn queue_entry_label_uses_named_bucket_windows_for_multi_group_accounts() {
        let now = Utc::now();
        let account = AccountConfig::new(
            "agy-host".parse().expect("id"),
            ProviderKind::Agy,
            "Agy Host".parse().expect("label"),
        );
        let mut status = AccountStatus::empty(account.id.clone());
        status.windows.push(QuotaWindow {
            window_name: "5h".to_owned(),
            bucket: "gemini".parse().expect("bucket"),
            remaining: RemainingPercent::rounded_up(82.0),
            resets_at: Some(now + TimeDelta::hours(2)),
            remaining_hundredths: None,
        });
        status.windows.push(QuotaWindow {
            window_name: "week".to_owned(),
            bucket: "claude".parse().expect("bucket"),
            remaining: RemainingPercent::rounded_up(47.0),
            resets_at: Some(now + TimeDelta::days(3)),
            remaining_hundredths: None,
        });
        let label = queue_entry_label(
            &account,
            Some(&status),
            None,
            &ModelBucket::default_bucket(),
            now,
        );
        assert_eq!(label, "47%");
    }
}
