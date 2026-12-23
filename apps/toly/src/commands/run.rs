use crate::app::{App, Execute};
use crate::integrations::shell::{
    chain_candidates, model_candidates, run_account_candidates, run_target_candidates,
};
use crate::ops::sessions::{DEFAULT_SESSION_LIMIT, SessionFilter};
use crate::run::observer::Unattended;
use crate::run::routing::RunRequest;
use anyhow::{Context, Result, bail};
use clap::Args;
use clap_complete::ArgValueCandidates;
use std::io::{IsTerminal, Write};
use toly_core::{
    AccountId, AutocompactMode, ChainName, ModelBucket, ProviderKind, ResumeMode, SelectionPolicy,
    SessionId,
};

/// Maximum characters echoed from an invalid target name in recovery errors.
const MAX_TARGET_DISPLAY_CHARS: usize = 64;

fn safe_target_name(raw: &str) -> String {
    let mut out = String::new();
    let mut count = 0usize;
    let mut truncated = false;
    for ch in raw.chars() {
        if count >= MAX_TARGET_DISPLAY_CHARS {
            truncated = true;
            break;
        }
        if ch.is_control() {
            for escaped in ch.escape_default() {
                out.push(escaped);
                count += 1;
            }
        } else {
            out.push(ch);
            count += 1;
        }
    }
    if truncated {
        out.push('…');
    }
    out
}

/// How to pick the Account: explicit id, fallback chain, or Agent routing.
#[derive(Debug, Args)]
pub struct Target {
    /// Agent (`agy`, `claude`, `codex`, `copilot`, `opencode`) or Account id.
    /// Optional when `--account` or `--chain` (or `.toly.toml` `fallback_chain`) is set.
    #[arg(
        value_name = "PROVIDER|ACCOUNT",
        add = ArgValueCandidates::new(run_target_candidates)
    )]
    provider_or_account: Option<String>,
    /// Account id for the selected Agent (shorthand for `--account <id>`).
    #[arg(
        value_name = "ACCOUNT",
        conflicts_with = "account",
        add = ArgValueCandidates::new(run_account_candidates)
    )]
    account_arg: Option<AccountId>,
    /// Force a specific Account id instead of routing automatically.
    #[arg(long, add = ArgValueCandidates::new(run_account_candidates))]
    account: Option<AccountId>,
    /// Use a named cross-provider fallback chain from `config.toml`.
    #[arg(long, add = ArgValueCandidates::new(chain_candidates))]
    chain: Option<ChainName>,
    /// Model bucket to check cooldowns against (defaults to `default`).
    #[arg(long, add = ArgValueCandidates::new(model_candidates))]
    model: Option<ModelBucket>,
    /// Override the configured Account selection Policy.
    #[arg(long)]
    policy: Option<SelectionPolicy>,
}

impl Target {
    fn resolve(self, app: &App) -> Result<(Option<ProviderKind>, Option<AccountId>)> {
        let Some(raw) = self.provider_or_account else {
            return Ok((None, self.account.or(self.account_arg)));
        };
        if let Ok(provider) = raw.parse::<ProviderKind>() {
            return Ok((Some(provider), self.account.or(self.account_arg)));
        }
        let safe = safe_target_name(&raw);
        if let Some(extra) = self.account_arg {
            bail!(
                "'{safe}' is not an Agent; unexpected extra argument '{extra}' (pass Agent arguments after `--`)"
            );
        }
        if self.account.is_some() {
            bail!("'{safe}' is not an Agent; pass an Agent name or omit it with `--account`");
        }
        let Ok(account_id) = raw.parse::<AccountId>() else {
            bail!("unknown target '{safe}'; run `toly ls` to list accounts or `toly run --help`");
        };
        if app.config.find_account(&account_id).is_none() {
            bail!("unknown target '{safe}'; run `toly ls` to list accounts or `toly run --help`");
        }
        Ok((None, Some(account_id)))
    }
}

/// Choose an available Account and start your coding Agent. Rate limits save a cooldown.
#[derive(Debug, Args)]
#[allow(clippy::struct_excessive_bools, clippy::option_option)]
pub struct Run {
    #[command(flatten)]
    target: Target,
    /// Print the chosen Account and isolated environment without launching the Agent.
    #[arg(long = "dry-run")]
    dry: bool,
    /// Probe quota before launch and pick only an Account with measured quota remaining.
    #[arg(long, conflicts_with_all = ["account", "account_arg"])]
    require_quota: bool,
    /// Accepted and ignored: toly no longer moves a run to another account. Shell wrappers
    /// installed by older versions still pass it.
    #[arg(long, hide = true)]
    no_failover: bool,
    /// Continue the most recent conversation in this folder.
    #[arg(short = 'c', long = "continue", conflicts_with = "resume")]
    continue_last: bool,
    /// Resume a specific session id, or open the interactive session picker when omitted.
    #[arg(short = 'r', long = "resume", num_args = 0..=1, value_name = "SESSION_ID")]
    resume: Option<Option<SessionId>>,
    /// Override autocompact mode for this run (`native`, `observe`, `adaptive`).
    #[arg(long)]
    autocompact: Option<AutocompactMode>,
    /// Extra arguments passed verbatim to the underlying agent CLI (after `--`).
    #[arg(last = true, allow_hyphen_values = true)]
    args: Vec<String>,
}

impl Run {
    /// What the command line asks for.
    ///
    /// # Errors
    ///
    /// Returns an error if the target is unknown or the options do not go together.
    pub(crate) fn request(self, app: &App) -> Result<RunRequest> {
        let chain = self.target.chain.clone();
        let model = self.target.model.clone();
        let policy = self.target.policy;
        let (provider, account) = self.target.resolve(app)?;
        if account.is_some() && self.require_quota {
            bail!("`--require-quota` cannot be used with an explicit account");
        }
        let resume = if self.continue_last {
            Some(ResumeMode::Last)
        } else {
            match self.resume {
                Some(Some(id)) => Some(ResumeMode::Id(id)),
                Some(None) => Some(ResumeMode::Picker),
                None => None,
            }
        };
        if resume.is_some() && chain.is_some() {
            bail!("`--continue` and `--resume` cannot be used with `--chain`");
        }
        Ok(RunRequest {
            account,
            provider,
            chain,
            model,
            policy,
            autocompact: self.autocompact,
            dry_run: self.dry,
            require_quota: self.require_quota,
            resume,
            args: self.args,
        })
    }
}

impl Execute for Run {
    fn execute(self, app: &mut App, mut out: &mut dyn Write) -> Result<()> {
        let request = self.request(app)?;
        if !request.dry_run {
            crate::ops::autocompact::maybe_run_scheduled_calibration(app);
        }
        if request.resume == Some(ResumeMode::Picker) {
            if request.dry_run || !std::io::stdout().is_terminal() {
                bail!(
                    "`--resume` without a session ID requires an interactive terminal; run `toly resume --list` and then pass `--resume <SESSION_ID>`"
                );
            }
            let cwd = std::env::current_dir().context("failed to resolve current directory")?;
            return super::dash::open_sessions(
                app,
                SessionFilter {
                    provider: request.provider,
                    account: request.account,
                    directory: Some(cwd),
                    limit_per_account: DEFAULT_SESSION_LIMIT,
                },
                request.args,
            );
        }
        app.run_agent(&request, &mut Unattended, &mut out)?
            .exit_process_if_failed();
        Ok(())
    }
}

/// Preview which Account would be picked, with its executable and isolated environment.
#[derive(Debug, Args)]
pub struct Where {
    #[command(flatten)]
    target: Target,
}

impl Execute for Where {
    fn execute(self, app: &mut App, mut out: &mut dyn Write) -> Result<()> {
        let chain = self.target.chain.clone();
        let model = self.target.model.clone();
        let policy = self.target.policy;
        let (provider, account) = self.target.resolve(app)?;
        app.run_agent(
            &RunRequest {
                account,
                provider,
                chain,
                model,
                policy,
                autocompact: None,
                dry_run: true,
                require_quota: false,
                resume: None,
                args: Vec::new(),
            },
            &mut Unattended,
            &mut out,
        )?
        .exit_process_if_failed();
        Ok(())
    }
}
