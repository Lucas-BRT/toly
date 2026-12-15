//! Which account routing chose and why the others were passed over, as data.

use crate::render::{OutputMode, write_wrapped_prose};
use crate::run::handover::Carried;
use crate::run::routing::RunRequest;
use chrono::Utc;
use std::fmt;
use std::fmt::Write as _;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use toly_core::{
    AccountConfig, AccountId, AccountStatus, ChainName, FallbackTarget, ModelBucket, ProviderKind,
    SelectionPolicy, StatusLookup, Unavailability,
};

/// Why the selected account was chosen.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum SelectionReason {
    Forced,
    Chain,
    Resume,
    ProjectPreference,
    Policy,
    /// No account had included quota left; the user is asked before this one runs.
    PaidUsage,
}

impl fmt::Display for SelectionReason {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(match self {
            Self::Forced => "explicit account",
            Self::Chain => "first available fallback target, ranked by policy",
            Self::Resume => "previous account for this conversation",
            Self::ProjectPreference => "preferred account from .toly.toml",
            Self::Policy => "highest-ranked available account",
            Self::PaidUsage => "paid usage, no account having included quota left",
        })
    }
}

/// The account, bucket and reason of one routing choice.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Selection {
    pub(crate) account: AccountConfig,
    pub(crate) bucket: ModelBucket,
    pub(crate) reason: SelectionReason,
}

/// Why an account was not chosen for a target it matches.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum SkipCause {
    Unavailable(Unavailability),
    /// Eligible, but selection precedence or the policy favored the chosen account.
    Outranked,
}

impl fmt::Display for SkipCause {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unavailable(unavailability) => unavailability.fmt(formatter),
            Self::Outranked => formatter
                .write_str("eligible; selection precedence or policy favored the chosen account"),
        }
    }
}

/// An account that was not chosen.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct SkippedAccount {
    account: AccountId,
    /// The routing target it matched and why it lost it; `None` when it matches no target.
    target: Option<(FallbackTarget, SkipCause)>,
}

impl SkippedAccount {
    pub(crate) const fn outside_targets(account: AccountId) -> Self {
        Self {
            account,
            target: None,
        }
    }

    pub(crate) const fn for_target(
        account: AccountId,
        target: FallbackTarget,
        cause: SkipCause,
    ) -> Self {
        Self {
            account,
            target: Some((target, cause)),
        }
    }
}

impl fmt::Display for SkippedAccount {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.target {
            Some((target, cause)) => write!(formatter, "{} ({target}): {cause}", self.account),
            None => write!(formatter, "{}: outside routing targets", self.account),
        }
    }
}

/// A routing choice together with everything that explains it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct RoutingDecision {
    pub(crate) selection: Selection,
    pub(crate) policy: SelectionPolicy,
    /// The fallback chain used, when it is what made the choice.
    pub(crate) chain: Option<ChainName>,
    /// The project's preferred account for the selected provider, chosen or not.
    pub(crate) project_preference: Option<AccountId>,
    /// Every other configured account, in configuration order, once per matching target.
    pub(crate) skipped: Vec<SkippedAccount>,
}

/// What a run would launch.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct RunPlan {
    pub(crate) decision: RoutingDecision,
    pub(crate) executable: PathBuf,
    /// Variables that put the agent in the account's profile.
    pub(crate) environment: Vec<(String, String)>,
    /// What the agent would be given.
    pub(crate) arguments: Vec<String>,
    /// Whether the user would be asked before the account runs on paid usage.
    pub(crate) asks_for_paid_usage: bool,
    /// How [`Self::arguments`] were rewritten, when the account's CLI is not the one
    /// they were written for.
    pub(crate) start: Option<Carried>,
}

impl RunPlan {
    /// Writes what `--dry-run` and `where` print for `req` using `mode`.
    pub(crate) fn write_for_mode(
        &self,
        out: &mut impl Write,
        req: &RunRequest,
        statuses: &[AccountStatus],
        mode: OutputMode,
    ) -> io::Result<()> {
        match mode {
            OutputMode::Redirected => self.write_to(out, req),
            OutputMode::Terminal { width, .. } => self.write_terminal(out, req, statuses, width),
        }
    }

    fn write_terminal(
        &self,
        out: &mut impl Write,
        req: &RunRequest,
        statuses: &[AccountStatus],
        width: u16,
    ) -> io::Result<()> {
        let cols = usize::from(width.max(40));
        let Selection {
            account,
            bucket,
            reason,
        } = &self.decision.selection;
        let default_label = format!("{} ({})", account.provider, account.id);
        let label_note =
            if !account.label.as_str().is_empty() && account.label.as_str() != default_label {
                format!(" ({})", account.label)
            } else {
                String::new()
            };
        writeln!(out, "{} on {}{}", account.provider, account.id, label_note)?;

        let mut why = format!("{reason} (policy: {}", self.decision.policy);
        if let Some(chain) = &self.decision.chain {
            let _ = write!(why, ", chain: {chain}");
        }
        if let Some(preferred) = &self.decision.project_preference {
            let _ = write!(why, ", preferred: {preferred}");
        }
        why.push(')');
        write_wrapped_prose(out, "Why: ", &why, cols)?;

        let quota =
            cached_quota_summary(statuses.status_for(&account.id), bucket, req.require_quota);
        write_wrapped_prose(out, "Quota: ", &quota, cols)?;

        if !self.decision.skipped.is_empty() {
            writeln!(out, "Skipped:")?;
            for skipped in &self.decision.skipped {
                write_wrapped_prose(out, "  ", &skipped.to_string(), cols)?;
            }
        }

        writeln!(out, "Launch:")?;
        writeln!(out, "  target: {}:{bucket}", account.provider)?;
        writeln!(out, "  executable: {}", self.executable.display())?;
        for (key, value) in &self.environment {
            let safe = redact_sensitive_env(key, value);
            writeln!(out, "  env: {key}={safe}")?;
        }
        if !self.arguments.is_empty() {
            writeln!(out, "  args: {:?}", self.arguments)?;
        }
        if self.asks_for_paid_usage {
            write_wrapped_prose(
                out,
                "  warning: ",
                "the plan limit is used up; toly asks before launching paid usage",
                cols,
            )?;
        }
        if let Some(carried) = &self.start {
            write_wrapped_prose(
                out,
                "  args rewritten from ",
                &format!("{}: {}", carried.from, carried.command()),
                cols,
            )?;
            for loss in carried.losses() {
                write_wrapped_prose(out, "  asks first, not carried over: ", &loss, cols)?;
            }
        }
        Ok(())
    }

    /// Writes what `--dry-run` and `where` print for `req`.
    pub(crate) fn write_to(&self, out: &mut impl Write, req: &RunRequest) -> io::Result<()> {
        // Nothing was fetched: say so when the request would have fetched quota.
        let quota_note = req
            .require_quota
            .then_some("last recorded measurement (dry-run)");
        self.decision.write_to(out, quota_note)?;
        let Selection {
            account, bucket, ..
        } = &self.decision.selection;
        writeln!(out, "target: {}:{bucket}", account.provider)?;
        if self.asks_for_paid_usage {
            writeln!(
                out,
                "paid usage: the plan limit is used up; toly asks before launching"
            )?;
        }
        writeln!(out, "executable: {}", self.executable.display())?;
        for (key, value) in &self.environment {
            writeln!(out, "env: {key}={value}")?;
        }
        if !self.arguments.is_empty() {
            writeln!(out, "args: {:?}", self.arguments)?;
        }
        if let Some(carried) = &self.start {
            writeln!(
                out,
                "args rewritten from {}: {}",
                carried.from,
                carried.command()
            )?;
            for loss in carried.losses() {
                writeln!(out, "  asks first, not carried over: {loss}")?;
            }
        }
        Ok(())
    }
}

/// Writes the `--dry-run` and `where` preview for a provider launched outside any toly account.
pub(crate) fn write_native_preview(
    out: &mut (impl Write + ?Sized),
    provider: ProviderKind,
    name: &str,
    executable: &Path,
    req: &RunRequest,
    mode: OutputMode,
) -> io::Result<()> {
    match mode {
        OutputMode::Redirected => {
            writeln!(out, "selection: native {name} configuration")?;
            writeln!(out, "executable: {}", executable.display())
        }
        OutputMode::Terminal { width, .. } => {
            let cols = usize::from(width.max(40));
            writeln!(out, "{provider} native configuration (no toly account)")?;
            write_wrapped_prose(
                out,
                "Why: ",
                &format!(
                    "native {name} configuration (no {provider} account registered; using existing host setup)"
                ),
                cols,
            )?;
            writeln!(out, "Quota: not tracked for native configuration")?;
            writeln!(out, "Launch:")?;
            writeln!(out, "  target: {provider}:native")?;
            writeln!(out, "  executable: {}", executable.display())?;
            writeln!(out, "  env: host environment")?;
            if !req.args.is_empty() {
                writeln!(out, "  args: {:?}", req.args)?;
            }
            Ok(())
        }
    }
}

fn cached_quota_summary(
    status: Option<&AccountStatus>,
    bucket: &ModelBucket,
    require_quota: bool,
) -> String {
    let now = Utc::now();
    let recorded = status.map_or_else(|| "unknown".to_owned(), |st| st.quota_label(bucket, now));
    let stale = status.is_some_and(|st| st.last_probe_error.is_some() && recorded.contains('%'));
    let value = if stale {
        format!("{recorded} (stale)")
    } else {
        recorded
    };
    if require_quota {
        format!("{value} (last recorded measurement; dry-run never probes)")
    } else {
        value
    }
}

fn redact_sensitive_env<'a>(key: &str, value: &'a str) -> &'a str {
    let upper = key.to_ascii_uppercase();
    if [
        "KEY",
        "SECRET",
        "TOKEN",
        "PASSWORD",
        "CREDENTIAL",
        "COOKIE",
        "AUTH",
    ]
    .iter()
    .any(|needle| upper.contains(needle))
    {
        "<redacted>"
    } else {
        value
    }
}

impl RoutingDecision {
    /// Writes the explanation printed by `--dry-run` and `where`.
    pub(crate) fn write_to(
        &self,
        out: &mut impl Write,
        quota_note: Option<&str>,
    ) -> io::Result<()> {
        let Selection {
            account, reason, ..
        } = &self.selection;
        writeln!(out, "account: {}", account.id)?;
        if let Some(note) = quota_note {
            writeln!(out, "quota: {note}")?;
        }
        writeln!(out, "policy: {}", self.policy)?;
        writeln!(out, "selection: {reason}")?;
        if let Some(chain) = &self.chain {
            writeln!(out, "chain: {chain}")?;
        }
        if let Some(preferred) = &self.project_preference {
            writeln!(
                out,
                "project preference for {}: {preferred}",
                account.provider
            )?;
        }
        for skipped in &self.skipped {
            writeln!(out, "skipped {skipped}")?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use toly_core::{QuotaWindow, RemainingPercent};

    #[test]
    fn where_and_dry_run_mode_terminal_redacts_secrets_and_wraps_prose() {
        let account = AccountConfig::new(
            "work".parse().expect("id"),
            ProviderKind::Codex,
            "Work Team".parse().expect("label"),
        );
        let bucket = ModelBucket::default_bucket();
        let mut status = AccountStatus::empty(account.id.clone());
        status.last_probed_at = Some(Utc::now());
        status.windows.push(QuotaWindow {
            window_name: "session".to_owned(),
            bucket: bucket.clone(),
            remaining: Some(RemainingPercent::try_from(64).expect("pct")),
            resets_at: None,
            remaining_hundredths: None,
        });
        let req = RunRequest {
            account: None,
            provider: Some(ProviderKind::Codex),
            chain: None,
            model: None,
            policy: None,
            autocompact: None,
            dry_run: true,
            require_quota: true,
            resume: None,
            args: vec!["--help".to_owned()],
        };
        let plan = RunPlan {
            decision: RoutingDecision {
                selection: Selection {
                    account,
                    bucket,
                    reason: SelectionReason::Policy,
                },
                policy: SelectionPolicy::default(),
                chain: Some(
                    "long-fallback-chain-name-for-wrapping"
                        .parse()
                        .expect("chain"),
                ),
                project_preference: Some("work".parse().expect("pref")),
                skipped: vec![SkippedAccount::for_target(
                    "backup".parse().expect("id"),
                    FallbackTarget::new(ProviderKind::Codex, ModelBucket::default_bucket()),
                    SkipCause::Outranked,
                )],
            },
            executable: PathBuf::from("/usr/local/bin/codex"),
            environment: vec![
                ("CODEX_HOME".to_owned(), "/tmp/toly/codex/work".to_owned()),
                ("OPENAI_API_KEY".to_owned(), "sk-secret-value".to_owned()),
                ("AUTH_TOKEN".to_owned(), "tok-secret".to_owned()),
            ],
            arguments: vec!["--help".to_owned()],
            asks_for_paid_usage: true,
            start: None,
        };

        let mut tty = Vec::new();
        plan.write_for_mode(
            &mut tty,
            &req,
            &[status],
            OutputMode::Terminal {
                width: 200,
                no_color: true,
            },
        )
        .expect("write tty");
        let tty_text = String::from_utf8(tty).expect("utf8");
        assert!(
            tty_text.starts_with("codex on work (Work Team)\n"),
            "{tty_text}"
        );
        assert!(tty_text.contains("Why: "), "{tty_text}");
        assert!(tty_text.contains("Quota: "), "{tty_text}");
        assert!(tty_text.contains("Skipped:\n"), "{tty_text}");
        assert!(tty_text.contains("Launch:\n"), "{tty_text}");
        assert!(
            tty_text.contains("CODEX_HOME=/tmp/toly/codex/work"),
            "{tty_text}"
        );
        assert!(tty_text.contains("OPENAI_API_KEY=<redacted>"), "{tty_text}");
        assert!(tty_text.contains("AUTH_TOKEN=<redacted>"), "{tty_text}");
        assert!(!tty_text.contains("sk-secret-value"), "{tty_text}");
        assert!(!tty_text.contains("tok-secret"), "{tty_text}");
        for line in tty_text.lines().filter(|l| l.starts_with("Why: ")) {
            assert!(line.chars().count() <= 77, "{line}");
        }
    }

    #[test]
    fn native_preview_mode_terminal_has_no_fictitious_account() {
        let req = RunRequest {
            account: None,
            provider: Some(ProviderKind::Opencode),
            chain: None,
            model: None,
            policy: None,
            autocompact: None,
            dry_run: true,
            require_quota: false,
            resume: None,
            args: Vec::new(),
        };
        let mut tty = Vec::new();
        write_native_preview(
            &mut tty,
            ProviderKind::Opencode,
            "OpenCode",
            Path::new("/usr/bin/opencode"),
            &req,
            OutputMode::Terminal {
                width: 80,
                no_color: true,
            },
        )
        .expect("native preview");
        let text = String::from_utf8(tty).expect("utf8");
        assert!(
            text.contains("opencode native configuration (no toly account)"),
            "{text}"
        );
        assert!(text.contains("target: opencode:native"), "{text}");
        assert!(text.contains("env: host environment"), "{text}");
    }
}
