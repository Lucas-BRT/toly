use crate::app::{App, Execute};
use crate::integrations::shell::account_candidates;
use crate::ops::mcp_secret::Secret;
use anyhow::{Result, anyhow, bail};
use clap::{Args, Parser, Subcommand};
use clap_complete::ArgValueCandidates;
use std::collections::BTreeMap;
use std::io::Write;
use toly_core::{AccountId, ProviderKind};
use toly_providers::mcp_manage::McpServer;

/// Install MCP servers in every CLI and account, in each CLI's own format.
#[derive(Debug, Args)]
pub struct Mcp {
    #[command(subcommand)]
    action: McpAction,
}

#[derive(Debug, Subcommand)]
enum McpAction {
    /// Add or replace a server in your home's file of each CLI and in every profile.
    ///
    /// Local server: `toly mcp add mem -- npx -y mem-server`.
    /// Remote server: `toly mcp add docs --url https://example.com/mcp`.
    /// Secret from a file: `toly mcp add mem --secret API_TOKEN=~/.config/mem/token -- mem-server`.
    Add(Add),
    /// Remove a server from your home's files and from every profile.
    Rm(Target),
    /// Show which account has which server, and whether it matches your home.
    Ls,
    /// Bring every profile in line with your home (same as `toly config sync`).
    Sync {
        /// Write the changes; without it, only print them.
        #[arg(long)]
        apply: bool,
        /// Only this account.
        #[arg(long, add = ArgValueCandidates::new(account_candidates))]
        account: Option<AccountId>,
    },
}

#[derive(Debug, Args)]
struct Target {
    /// Server name, the same in every CLI.
    name: String,
    /// Only this CLI (repeatable). Default: every CLI that has an account.
    #[arg(long = "provider")]
    providers: Vec<ProviderKind>,
    /// Only this account's profile (repeatable); your home's files are then left alone.
    #[arg(long = "account", add = ArgValueCandidates::new(account_candidates))]
    accounts: Vec<AccountId>,
}

#[derive(Debug, Args)]
struct Add {
    #[command(flatten)]
    target: Target,
    /// Environment variable for a local server, `KEY=VALUE` (repeatable). Stored in plain text.
    #[arg(short = 'e', long = "env", value_name = "KEY=VALUE")]
    env: Vec<String>,
    /// Environment variable read from a file when the server starts, `KEY=FILE`
    /// (repeatable). Only the file's path is stored; it must be readable by you alone.
    #[arg(long = "secret", value_name = "KEY=FILE")]
    secrets: Vec<String>,
    /// URL of a remote server, instead of a command.
    #[arg(long, conflicts_with = "command")]
    url: Option<String>,
    /// Header for a remote server, `'Name: value'` (repeatable). Stored in plain text.
    #[arg(long = "header", value_name = "NAME: VALUE")]
    headers: Vec<String>,
    /// Command and arguments of a local server, after `--`.
    #[arg(last = true, value_name = "COMMAND")]
    command: Vec<String>,
}

impl Add {
    fn server(&self) -> Result<McpServer> {
        let pairs = |items: &[String], separator: char, what: &str| {
            items
                .iter()
                .map(|item| {
                    let (key, value) = item.split_once(separator).ok_or_else(|| {
                        anyhow!("{what} '{item}' must look like NAME{separator}value")
                    })?;
                    let key = key.trim();
                    if key.is_empty() {
                        bail!("{what} '{item}' has no name");
                    }
                    Ok((key.to_owned(), value.trim().to_owned()))
                })
                .collect::<Result<BTreeMap<_, _>>>()
        };
        match (&self.url, self.command.split_first()) {
            (Some(url), _) => {
                if !self.env.is_empty() {
                    bail!("-e/--env is for local servers; a remote one takes --header");
                }
                Ok(McpServer::Http {
                    url: url.clone(),
                    headers: pairs(&self.headers, ':', "--header")?,
                })
            }
            (None, _) if !self.headers.is_empty() => {
                bail!("--header is for remote servers given with --url")
            }
            (None, Some((command, args))) => Ok(McpServer::Stdio {
                command: command.clone(),
                args: args.to_vec(),
                env: pairs(&self.env, '=', "-e/--env")?,
            }),
            (None, None) => {
                bail!("give the server's command after `--`, or --url for a remote one")
            }
        }
    }
}

impl Execute for Mcp {
    fn execute(self, app: &mut App, out: &mut dyn Write) -> Result<()> {
        match self.action {
            McpAction::Add(add) => {
                let server = add.server()?;
                let secrets = add
                    .secrets
                    .iter()
                    .map(|raw| Secret::parse(raw))
                    .collect::<Result<Vec<_>>>()?;
                let target = &add.target;
                crate::ops::mcp::add(
                    app,
                    &target.name,
                    &server,
                    &secrets,
                    &target.providers,
                    &target.accounts,
                    out,
                )
            }
            McpAction::Rm(target) => {
                crate::ops::mcp::remove(app, &target.name, &target.providers, &target.accounts, out)
            }
            McpAction::Ls => crate::ops::mcp::list(app, out),
            McpAction::Sync { apply, account } => {
                crate::ops::config_sync::sync(app, apply, account.as_ref(), out)
            }
        }
    }
}

/// `toly mcp` words typed elsewhere than the shell, such as the dashboard's Tools settings.
#[derive(Debug, Parser)]
#[command(name = "toly mcp", no_binary_name = true)]
struct Words {
    #[command(flatten)]
    mcp: Mcp,
}

/// Runs `toly mcp <words>`, as if typed in the shell.
pub(crate) fn run_words(app: &mut App, words: &[String], out: &mut dyn Write) -> Result<()> {
    let parsed = Words::try_parse_from(words).map_err(|error| anyhow!(first_line(&error)))?;
    parsed.mcp.execute(app, out)
}

/// The first line of a parse error, without clap's `error: ` prefix.
pub(crate) fn first_line(error: &clap::Error) -> String {
    let text = error.render().to_string();
    let line = text.lines().next().unwrap_or_default();
    line.strip_prefix("error: ").unwrap_or(line).to_owned()
}
