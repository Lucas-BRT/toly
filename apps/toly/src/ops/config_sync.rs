//! `toly config sync`: bring profiles' settings in line with the real home (#194).

use crate::app::App;
use crate::run::session::ActiveSessions;
use anyhow::{Context, Result, bail};
use std::io::Write;
use std::path::Path;
use toly_core::AccountId;
use toly_providers::AdapterRegistry;
use toly_providers::config_sync::{SyncAction, sync_profile};
use toly_providers::mcp_drift::SYNC_BACKUP_SUFFIX;
use toly_store::RuntimeState;

/// Prints, and with `apply` writes, what a sync changes in each profile (or only `account`'s).
/// What a profile changed itself is kept. With `apply`, accounts with live sessions are skipped,
/// since a running CLI may write the same file.
pub(crate) fn sync(
    app: &App,
    apply: bool,
    account: Option<&AccountId>,
    out: &mut dyn Write,
) -> Result<()> {
    let accounts: Vec<_> = app
        .config
        .accounts
        .iter()
        .filter(|candidate| account.is_none_or(|id| candidate.id == *id))
        .collect();
    if let Some(id) = account
        && accounts.is_empty()
    {
        bail!("no account '{id}'");
    }
    let live = if apply {
        RuntimeState::update_locked(&app.paths.state_file, ActiveSessions::in_state)
            .context("failed to read active sessions")?
            .1
    } else {
        Vec::new()
    };
    let home = &app.paths.home_dir;
    let (mut pending, mut written, mut skipped) = (0_usize, 0_usize, 0_usize);
    for account in accounts {
        if let Some(active) = live
            .iter()
            .find(|active| active.account_id() == &account.id)
        {
            writeln!(out, "skipped: {active}; close them and sync again")?;
            skipped += 1;
            continue;
        }
        let env = AdapterRegistry
            .adapter_for(account.provider)
            .build_environment(account, &app.paths.profiles_dir);
        let mut changes = sync_profile(&env, home, apply)
            .with_context(|| format!("failed to sync the settings of '{}'", account.id))?;
        // toly adds its own status line server to codex profiles while the bridge is on.
        let statusline = format!("mcp_servers.{}", toly_usage::CODEX_STATUSLINE_MCP_SERVER);
        changes.retain(|change| change.action != SyncAction::Keep || change.path != statusline);
        let mut file = None;
        for change in &changes {
            if file != Some(&change.profile_file) {
                file = Some(&change.profile_file);
                writeln!(
                    out,
                    "{}  {}",
                    account.id,
                    in_home(&change.profile_file, home)
                )?;
                if changes
                    .iter()
                    .any(|other| other.profile_file == change.profile_file && other.action.writes())
                {
                    written += 1;
                }
            }
            let from = || format!("from {}", in_home(&change.host_file, home));
            let (verb, note) = match change.action {
                SyncAction::Update => ("update", from()),
                SyncAction::Add => ("add", from()),
                SyncAction::Remove => (
                    "remove",
                    format!("gone from {}", in_home(&change.host_file, home)),
                ),
                SyncAction::Keep => ("keep", "the profile's own".to_owned()),
                SyncAction::Conflict => (
                    "keep",
                    "the profile's own; your home changed it too".to_owned(),
                ),
            };
            if change.action.writes() {
                pending += 1;
            }
            writeln!(out, "  {verb:<7} {:<28} {note}", change.path)?;
        }
    }
    if pending == 0 && skipped > 0 {
        writeln!(out, "The other profiles already match your home.")?;
    } else if pending == 0 {
        writeln!(out, "Profiles already match your home.")?;
    } else if apply {
        writeln!(
            out,
            "Updated {written} file(s); each previous version is next to it as *{SYNC_BACKUP_SUFFIX}."
        )?;
    } else {
        writeln!(
            out,
            "Nothing written. Run `toly config sync --apply` to make these changes."
        )?;
    }
    Ok(())
}

/// `path` written from `~` when it is in `home`.
fn in_home(path: &Path, home: &Path) -> String {
    path.strip_prefix(home).map_or_else(
        |_| path.display().to_string(),
        |rel| format!("~/{}", rel.display()),
    )
}
