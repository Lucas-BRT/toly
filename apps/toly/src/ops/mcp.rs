//! `toly mcp`: one MCP server, written for every CLI and profile (#201).

use crate::app::App;
use crate::ops::mcp_secret::{self, Secret};
use crate::run::session::ActiveSessions;
use anyhow::{Context, Result, bail};
use std::collections::BTreeSet;
use std::io::Write;
use std::path::Path;
use toly_core::{AccountConfig, AccountId, ProviderKind};
use toly_providers::AdapterRegistry;
use toly_providers::mcp_manage::{
    McpServer, ProfileWrite, host_file, host_servers, profile_servers, set_host_server,
    set_profile_server,
};
use toly_store::RuntimeState;

/// Providers in the order their files are listed.
pub(crate) const PROVIDERS: [ProviderKind; 5] = [
    ProviderKind::Claude,
    ProviderKind::Codex,
    ProviderKind::Agy,
    ProviderKind::Copilot,
    ProviderKind::Opencode,
];

/// Where a change goes: the providers whose home file is written, and the accounts whose
/// profile copy is.
struct Targets<'a> {
    home: Vec<ProviderKind>,
    accounts: Vec<&'a AccountConfig>,
}

/// With `accounts`, only their profiles; otherwise the home file of each of `providers` (or
/// of every provider with an account) and the profiles of all their accounts.
fn targets<'a>(
    app: &'a App,
    providers: &[ProviderKind],
    accounts: &[AccountId],
) -> Result<Targets<'a>> {
    let configured = &app.config.accounts;
    if !accounts.is_empty() {
        let mut chosen = Vec::new();
        for id in accounts {
            let Some(account) = configured.iter().find(|account| account.id == *id) else {
                bail!("no account '{id}'");
            };
            if providers.is_empty() || providers.contains(&account.provider) {
                chosen.push(account);
            }
        }
        return Ok(Targets {
            home: Vec::new(),
            accounts: chosen,
        });
    }
    let home: Vec<ProviderKind> = PROVIDERS
        .into_iter()
        .filter(|provider| {
            if providers.is_empty() {
                configured
                    .iter()
                    .any(|account| account.provider == *provider)
            } else {
                providers.contains(provider)
            }
        })
        .collect();
    if home.is_empty() {
        bail!("no accounts to install it for; pass --provider to write a CLI's file anyway");
    }
    Ok(Targets {
        accounts: configured
            .iter()
            .filter(|account| home.contains(&account.provider))
            .collect(),
        home,
    })
}

/// Rejects names that would not read the same in every CLI's file.
fn check_name(name: &str) -> Result<()> {
    if name.is_empty()
        || !name
            .chars()
            .all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '-' | '_' | '.'))
    {
        bail!("MCP server names use letters, digits, '-', '_' and '.' only: '{name}'");
    }
    Ok(())
}

/// Writes `server` as `name` (or removes `name` when `server` is `None`) where `targets` say,
/// printing each file that changed. Returns how many did.
fn apply(
    app: &App,
    targets: &Targets<'_>,
    name: &str,
    server: Option<&McpServer>,
    out: &mut dyn Write,
) -> Result<usize> {
    let home = &app.paths.home_dir;
    let verb = if server.is_some() { "added" } else { "removed" };
    let mut changed = 0;
    for provider in &targets.home {
        if set_host_server(home, *provider, name, server)
            .with_context(|| format!("failed to update {provider}'s MCP servers"))?
        {
            writeln!(
                out,
                "{verb:<8} {name} in {}",
                in_home(&host_file(home, *provider), home)
            )?;
            changed += 1;
        }
    }
    let mut touched = Vec::new();
    let mut later = 0;
    // Only profiles chosen by name: the home's files are not written, so they must be.
    let profiles_only = targets.home.is_empty();
    for account in &targets.accounts {
        let env = AdapterRegistry
            .adapter_for(account.provider)
            .build_environment(account, &app.paths.profiles_dir);
        let context = || format!("failed to update the MCP servers of '{}'", account.id);
        let mut outcome =
            set_profile_server(&env, account.provider, name, server).with_context(context)?;
        if profiles_only && server.is_some() && outcome == ProfileWrite::NoCopy {
            // Prepared as `toly run` would, so the profile has its own copy to write.
            for notice in env.prepare(home).with_context(context)? {
                writeln!(out, "note: {notice}")?;
            }
            outcome =
                set_profile_server(&env, account.provider, name, server).with_context(context)?;
        }
        match outcome {
            ProfileWrite::Changed(file) => {
                writeln!(
                    out,
                    "{verb:<8} {name} in {} ({})",
                    account.id,
                    in_home(&file, home)
                )?;
                changed += 1;
                touched.push(account.id.clone());
            }
            ProfileWrite::Shared(_) if profiles_only => writeln!(
                out,
                "skipped  {}: its profile links {}; use --provider {} to change it for every {} account",
                account.id,
                in_home(&host_file(home, account.provider), home),
                account.provider,
                account.provider
            )?,
            ProfileWrite::NoCopy => later += 1,
            ProfileWrite::Unchanged | ProfileWrite::Shared(_) => {}
        }
    }
    if later > 0 && !profiles_only {
        writeln!(
            out,
            "{later} profile(s) not prepared yet take the change when they next run."
        )?;
    }
    let (_, live) = RuntimeState::update_locked(&app.paths.state_file, ActiveSessions::in_state)
        .context("failed to read active sessions")?;
    for active in live
        .iter()
        .filter(|active| touched.contains(active.account_id()))
    {
        writeln!(out, "note: {active}; restart them to load the change")?;
    }
    Ok(changed)
}

/// `toly mcp add`.
pub(crate) fn add(
    app: &App,
    name: &str,
    server: &McpServer,
    secrets: &[Secret],
    providers: &[ProviderKind],
    accounts: &[AccountId],
    out: &mut dyn Write,
) -> Result<()> {
    check_name(name)?;
    let targets = targets(app, providers, accounts)?;
    let server = if secrets.is_empty() {
        server.clone()
    } else {
        let wrapped = mcp_secret::install(app, name, secrets, server)?;
        let keys: Vec<_> = secrets.iter().map(Secret::key).collect();
        writeln!(
            out,
            "secrets  {} read from their files when '{name}' starts",
            keys.join(", ")
        )?;
        wrapped
    };
    if apply(app, &targets, name, Some(&server), out)? == 0 {
        writeln!(out, "'{name}' was already installed as given everywhere.")?;
    }
    Ok(())
}

/// `toly mcp rm`.
pub(crate) fn remove(
    app: &App,
    name: &str,
    providers: &[ProviderKind],
    accounts: &[AccountId],
    out: &mut dyn Write,
) -> Result<()> {
    check_name(name)?;
    let targets = targets(app, providers, accounts)?;
    let removed = apply(app, &targets, name, None, out)?;
    // The wrapper goes once no CLI or profile runs the server any more.
    let wrapper = !defined_anywhere(app, name) && mcp_secret::forget(app, name)?;
    if removed == 0 && !wrapper {
        bail!("no MCP server '{name}' found");
    }
    Ok(())
}

/// Whether a home's file or a profile's own copy still defines server `name`.
fn defined_anywhere(app: &App, name: &str) -> bool {
    let home = &app.paths.home_dir;
    PROVIDERS
        .iter()
        .any(|provider| host_servers(home, *provider).contains_key(name))
        || app.config.accounts.iter().any(|account| {
            let env = AdapterRegistry
                .adapter_for(account.provider)
                .build_environment(account, &app.paths.profiles_dir);
            profile_servers(&env, account.provider).is_some_and(|own| own.contains_key(name))
        })
}

/// What one account has of one server, as `toly mcp ls` shows it.
fn cell(
    home_has: Option<&serde_json::Value>,
    own: Option<&std::collections::BTreeMap<String, serde_json::Value>>,
    name: &str,
) -> &'static str {
    match (home_has, own.map(|servers| servers.get(name))) {
        // No own copy: the profile uses the home's file, or gets it when it next runs.
        (Some(_), None) => "ok",
        (None, None | Some(None)) => "-",
        (Some(theirs), Some(Some(mine))) if theirs == mine => "ok",
        (Some(_), Some(Some(_))) => "differs",
        (Some(_), Some(None)) => "missing",
        (None, Some(Some(_))) => "profile",
    }
}

/// `toly mcp ls`: a table of server × account.
pub(crate) fn list(app: &App, out: &mut dyn Write) -> Result<()> {
    let home = &app.paths.home_dir;
    let accounts = &app.config.accounts;
    let mut rows = Vec::new();
    let mut names = BTreeSet::new();
    for account in accounts {
        let env = AdapterRegistry
            .adapter_for(account.provider)
            .build_environment(account, &app.paths.profiles_dir);
        let theirs = host_servers(home, account.provider);
        let mine = profile_servers(&env, account.provider);
        names.extend(theirs.keys().cloned());
        if let Some(mine) = &mine {
            names.extend(mine.keys().cloned());
        }
        rows.push((theirs, mine));
    }
    // toly adds its own status line server to codex profiles while the bridge is on.
    names.remove(toly_usage::CODEX_STATUSLINE_MCP_SERVER);
    if names.is_empty() {
        writeln!(
            out,
            "No MCP servers. Add one with `toly mcp add <name> -- <command>`."
        )?;
        return Ok(());
    }
    let first = names
        .iter()
        .map(String::len)
        .max()
        .unwrap_or(0)
        .max("SERVER".len());
    let widths: Vec<usize> = accounts
        .iter()
        .map(|account| account.id.as_str().len().max("differs".len()))
        .collect();
    write!(out, "{:<first$}", "SERVER")?;
    for (account, width) in accounts.iter().zip(&widths) {
        write!(out, "  {:<width$}", account.id.as_str())?;
    }
    writeln!(out)?;
    for name in &names {
        write!(out, "{name:<first$}")?;
        for ((theirs, mine), width) in rows.iter().zip(&widths) {
            write!(
                out,
                "  {:<width$}",
                cell(theirs.get(name), mine.as_ref(), name)
            )?;
        }
        writeln!(out)?;
    }
    writeln!(
        out,
        "\nok: as in your home · differs/missing: `toly mcp sync --apply` fixes it · profile: only in the profile · -: not installed"
    )?;
    Ok(())
}

/// `path` written from `~` when it is in `home`.
fn in_home(path: &Path, home: &Path) -> String {
    path.strip_prefix(home).map_or_else(
        |_| path.display().to_string(),
        |rel| format!("~/{}", rel.display()),
    )
}
