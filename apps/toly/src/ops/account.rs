//! Adding, changing and removing accounts.

use crate::app::App;
use crate::run::session::ActiveSessions;
use anyhow::{Context, Result, bail};
use chrono::Utc;
use std::fs;
use std::io::{ErrorKind, Write};
use std::path::{Path, PathBuf};
use toly_core::{
    AccountConfig, AccountId, AccountLabel, Priority, ProviderKind, RelativeLink,
    ShareBetweenAccounts,
};
use toly_mascot::Coat;
use toly_providers::AdapterRegistry;
use toly_store::{AppConfig, RuntimeState};

/// What is chosen about an account to add.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct NewAccount {
    pub(crate) provider: ProviderKind,
    /// `None` takes the next free name of the provider.
    pub(crate) id: Option<AccountId>,
    /// Empty takes the provider and the name.
    pub(crate) label: AccountLabel,
    pub(crate) priority: Priority,
    pub(crate) binary: Option<String>,
    pub(crate) share: Vec<RelativeLink>,
    pub(crate) isolate_tools: bool,
    pub(crate) isolate_keyring: bool,
    pub(crate) share_between_accounts: ShareBetweenAccounts,
    /// A login saved under this name may be deleted.
    pub(crate) replace_login: bool,
}

/// Validates `new`, prepares its profile and saves it to the configuration.
pub(crate) fn register(
    app: &mut App,
    new: NewAccount,
    out: &mut dyn Write,
) -> Result<AccountConfig> {
    let provider = new.provider;
    let mut added = None;
    app.with_current_config(|locked| {
        let id = new
            .id
            .unwrap_or_else(|| locked.config.next_free_id(provider));
        if locked.config.find_account(&id).is_some() {
            bail!("account '{id}' already exists; run `toly rm {id}` first to re-register");
        }
        let label = if new.label.is_empty() {
            format!("{provider} ({id})").parse()?
        } else {
            new.label
        };
        let mut account = AccountConfig::new(id.clone(), provider, label);
        account.priority = new.priority;
        account.binary_override = new.binary;
        account.shared_home_links = new.share;
        account.isolate_tools = new.isolate_tools;
        account.isolate_keyring = new.isolate_keyring;
        account.share_between_accounts = new.share_between_accounts;

        let adapter = AdapterRegistry.adapter_for(provider);
        if !account.shared_home_links.is_empty() && adapter.spec().native_env_var.is_some() {
            bail!("--share has no effect for {provider}: its profile does not replace your home");
        }
        let env_profile = adapter.build_environment(&account, &locked.paths.profiles_dir);
        if !new.replace_login
            && adapter
                .holds_login(&env_profile)
                .with_context(|| format!("failed to inspect the profile of {id}"))?
        {
            bail!(
                "a login is saved in {}, left from an earlier account '{id}'; adding would \
                 delete it. Choose another name, or pass --replace-login to delete it",
                env_profile.profile_dir.display()
            );
        }
        adapter
            .clear_auth(&env_profile)
            .with_context(|| format!("failed to clear stale credentials for {id}"))?;
        let notices = env_profile
            .prepare(&locked.paths.home_dir)
            .with_context(|| format!("failed to prepare profile for {id}"))?;
        notices.into_iter().for_each(crate::notice::tell);

        locked
            .config
            .connect_account(account.clone(), Utc::now(), Coat::shade_count);
        locked.save_config()?;
        writeln!(
            out,
            "Added account '{id}' ({provider}) at {}",
            env_profile.profile_dir.display()
        )?;
        if let Some(caveat) = adapter.spec().allowlist.login_caveat {
            writeln!(out, "note: {caveat}")?;
        }
        added = Some(account);
        Ok(())
    })?;
    added.context("no account was added")
}

/// Changes requested for an existing account; `None` leaves a field as it is.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub(crate) struct AccountPatch {
    pub(crate) name: Option<AccountId>,
    pub(crate) label: Option<AccountLabel>,
    pub(crate) priority: Option<Priority>,
    pub(crate) share_between_accounts: Option<ShareBetweenAccounts>,
}

/// Applies `patch` to `id` and saves the configuration (and state/profile when renamed).
pub(crate) fn edit(
    app: &mut App,
    id: &AccountId,
    patch: AccountPatch,
    out: &mut dyn Write,
) -> Result<()> {
    app.with_current_config(|locked| {
        let target_id = patch.name.as_ref().filter(|new_id| *new_id != id).cloned();
        let Some(new_id) = target_id else {
            let account = locked
                .config
                .find_account_mut(id)
                .with_context(|| format!("account '{id}' not found"))?;
            if patch.label.is_none()
                && patch.priority.is_none()
                && patch.share_between_accounts.is_none()
            {
                writeln!(out, "Account '{id}' already has that name")?;
                return Ok(());
            }
            apply_account_metadata(
                account,
                patch.label,
                patch.priority,
                patch.share_between_accounts,
            );
            locked.save_config()?;
            writeln!(out, "Updated account '{id}'")?;
            return Ok(());
        };

        let account = locked.account(id)?.clone();
        let mut next_config = locked.config.clone();
        next_config.rename_account(id, &new_id)?;
        let updated = next_config
            .find_account_mut(&new_id)
            .with_context(|| format!("account '{new_id}' not found after renaming"))?;
        apply_account_metadata(
            updated,
            patch.label,
            patch.priority,
            patch.share_between_accounts,
        );
        rename_locked(locked, account, id, &new_id, next_config, out)
    })
}

fn rename_locked(
    locked: &mut App,
    account: AccountConfig,
    id: &AccountId,
    new_id: &AccountId,
    next_config: AppConfig,
    out: &mut dyn Write,
) -> Result<()> {
    let adapter = AdapterRegistry.adapter_for(account.provider);
    let old_profile = adapter.build_environment(&account, &locked.paths.profiles_dir);
    let mut renamed_account = account;
    renamed_account.id = new_id.clone();
    let new_profile = adapter.build_environment(&renamed_account, &locked.paths.profiles_dir);
    let state_file = &locked.paths.state_file;
    let config_file = &locked.paths.config_file;
    let state = RuntimeState::with_current_locked(state_file, |mut state| {
        if state.status_for(id).is_some()
            && let Some(active) = ActiveSessions::prune(state.status_for_mut(id))
        {
            bail!("{active}; close them before renaming it");
        }
        match new_profile.profile_dir.symlink_metadata() {
            Ok(_) => bail!(
                "profile directory {} already exists; remove or move it before renaming '{id}' to '{new_id}'",
                new_profile.profile_dir.display()
            ),
            Err(err) if err.kind() == ErrorKind::NotFound => {}
            Err(err) => {
                return Err(err).with_context(|| {
                    format!(
                        "failed to inspect target profile directory {}",
                        new_profile.profile_dir.display()
                    )
                });
            }
        }
        let moved_profile = match old_profile.profile_dir.symlink_metadata() {
            Ok(_) => {
                if let Some(parent) = new_profile.profile_dir.parent() {
                    fs::create_dir_all(parent).with_context(|| {
                        format!("failed to create profile parent {}", parent.display())
                    })?;
                }
                fs::rename(&old_profile.profile_dir, &new_profile.profile_dir).with_context(
                    || {
                        format!(
                            "failed to move profile directory {} to {}",
                            old_profile.profile_dir.display(),
                            new_profile.profile_dir.display()
                        )
                    },
                )?;
                true
            }
            Err(err) if err.kind() == ErrorKind::NotFound => false,
            Err(err) => {
                return Err(err).with_context(|| {
                    format!(
                        "failed to inspect profile directory {}",
                        old_profile.profile_dir.display()
                    )
                });
            }
        };

        let mut next_state = state.clone();
        next_state.rename_account(id, new_id);
        // Publish the account ID only after the new state is on disk.
        let save = next_state
            .save_atomic(state_file)
            .with_context(|| format!("failed to save {}", state_file.display()))
            .and_then(|()| {
                if let Err(error) = next_config
                    .save_atomic(config_file)
                    .with_context(|| format!("failed to save {}", config_file.display()))
                {
                    if let Err(rollback) = state.save_atomic(state_file) {
                        return Err(error.context(format!(
                            "could not restore {}: {rollback}",
                            state_file.display()
                        )));
                    }
                    return Err(error);
                }
                Ok(())
            });
        if let Err(mut error) = save {
            if moved_profile
                && let Err(rollback) =
                    fs::rename(&new_profile.profile_dir, &old_profile.profile_dir)
            {
                error = error.context(format!(
                    "could not move profile {} back to {}: {rollback}",
                    new_profile.profile_dir.display(),
                    old_profile.profile_dir.display()
                ));
            }
            return Err(error);
        }
        Ok(next_state)
    })?;
    locked.config = next_config;
    locked.state = state;
    writeln!(out, "Renamed account '{id}' to '{new_id}'")?;
    Ok(())
}

/// Renames `id` to `new_id`, moving its profile directory and updating config and state.
pub(crate) fn rename(
    app: &mut App,
    id: &AccountId,
    new_id: &AccountId,
    out: &mut dyn Write,
) -> Result<()> {
    edit(
        app,
        id,
        AccountPatch {
            name: Some(new_id.clone()),
            ..AccountPatch::default()
        },
        out,
    )
}

fn apply_account_metadata(
    account: &mut AccountConfig,
    label: Option<AccountLabel>,
    priority: Option<Priority>,
    share_between_accounts: Option<ShareBetweenAccounts>,
) {
    if let Some(label) = label {
        account.label = label;
    }
    if let Some(priority) = priority {
        account.priority = priority;
    }
    if let Some(share_between_accounts) = share_between_accounts {
        account.share_between_accounts = share_between_accounts;
    }
}

/// Includes an account in automatic routing, or leaves it out.
pub(crate) fn set_enabled(
    app: &mut App,
    id: &AccountId,
    enabled: bool,
    out: &mut dyn Write,
) -> Result<()> {
    app.with_current_config(|locked| {
        locked
            .config
            .find_account_mut(id)
            .with_context(|| format!("account '{id}' not found"))?
            .enabled = enabled;
        locked.save_config()?;
        let verb = if enabled { "Enabled" } else { "Disabled" };
        writeln!(out, "{verb} account '{id}'")?;
        Ok(())
    })
}

/// Resolves the on-disk profile directory for `account` under `profiles_dir`.
pub(crate) fn profile_dir_for(account: &AccountConfig, profiles_dir: &Path) -> PathBuf {
    AdapterRegistry
        .adapter_for(account.provider)
        .build_environment(account, profiles_dir)
        .profile_dir
}

/// Checks whether a leftover profile directory for `(provider, id)` currently holds a saved login.
pub(crate) fn profile_holds_login(
    provider: ProviderKind,
    id: AccountId,
    profiles_dir: &Path,
) -> bool {
    let adapter = AdapterRegistry.adapter_for(provider);
    let account = AccountConfig::new(id, provider, AccountLabel::default());
    let profile = adapter.build_environment(&account, profiles_dir);
    adapter.holds_login(&profile).unwrap_or(false)
}

/// Removes `id`, deleting its profile directory too with `purge`.
///
/// Holds both `config.lock` and `state.lock` from the live-session check through config/state
/// removal so `SessionGuard::acquire` cannot start a session meanwhile. When `purge` is set, the
/// profile directory is deleted before unregistering the account from `config.toml` and
/// `state.json`, so a failed directory deletion leaves the account registered and `rm --purge`
/// safely retryable.
pub(crate) fn remove(
    app: &mut App,
    id: &AccountId,
    purge: bool,
    out: &mut dyn Write,
) -> Result<()> {
    // `config.lock` is held through the purge so `add` cannot reuse the profile meanwhile.
    app.with_current_config(|locked| {
        let account = locked.account(id)?.clone();
        let adapter = AdapterRegistry.adapter_for(account.provider);
        let profile = adapter.build_environment(&account, &locked.paths.profiles_dir);
        let state_file = locked.paths.state_file.clone();

        let (state, outcome) = RuntimeState::update_locked(&state_file, |state| {
            if state.status_for(id).is_some()
                && let Some(active) = ActiveSessions::prune(state.status_for_mut(id))
            {
                bail!("{active}; close them before removing it");
            }
            if purge
                && let Err(err) = fs::remove_dir_all(&profile.profile_dir)
                && err.kind() != ErrorKind::NotFound
            {
                return Err(err).with_context(|| {
                    format!(
                        "failed to delete profile directory {}",
                        profile.profile_dir.display()
                    )
                });
            }
            let mut next_config = locked.config.clone();
            next_config.remove_account(id, Coat::shade_count);
            next_config
                .save_atomic(&locked.paths.config_file)
                .with_context(|| {
                    format!("failed to save {}", locked.paths.config_file.display())
                })?;
            locked.config = next_config;
            state.remove_account(id);
            Ok(())
        })
        .with_context(|| format!("failed to save {}", state_file.display()))?;
        outcome?;
        locked.state = state;

        if purge {
            writeln!(
                out,
                "Removed account '{id}' from config and deleted {}",
                profile.profile_dir.display()
            )?;
        } else {
            writeln!(
                out,
                "Removed account '{id}' from config (profile kept at {}; pass --purge to delete)",
                profile.profile_dir.display()
            )?;
        }
        Ok(())
    })
}
