//! Which accounts a run may use, and which comes next.

use crate::app::App;
use crate::run::builtin_chains::BuiltinChain;
use crate::run::decision::{Selection, SkipCause, SkippedAccount};
use crate::run::routing::request::RunRequest;
use anyhow::Context;
use anyhow::Result;
use chrono::{DateTime, Utc};
use std::path::Path;
use std::sync::atomic::AtomicBool;
use toly_core::{
    AccountConfig, AccountId, AccountRouter, ChainName, FallbackTarget, SelectionPolicy,
};
use toly_providers::resumes_conversation;
use toly_store::{AppConfig, ProjectConfig, RuntimeState};

impl App {
    /// The policy `req` routes with: its own, else the project's, else the global one.
    pub(crate) fn effective_policy(
        &self,
        req: &RunRequest,
        project_cfg: Option<&ProjectConfig>,
    ) -> SelectionPolicy {
        req.policy
            .or_else(|| project_cfg.and_then(|cfg| cfg.default_policy))
            .unwrap_or(self.config.default_policy)
    }

    /// Chooses the account for a launch.
    ///
    /// With `--require-quota` the choice only sees quota fetched by this call.
    pub(in crate::run::routing) fn select_account(
        &mut self,
        req: &RunRequest,
        project_cfg: Option<&ProjectConfig>,
        cwd: &Path,
        router: AccountRouter,
    ) -> Result<Selection> {
        if req.require_quota {
            let query = self.prepare_measured_query(req, project_cfg, cwd)?;
            let readings = query.measure(&mut self.state)?;
            let cancel = AtomicBool::new(false);
            return self.select_from_measured(&query, &readings, router, &cancel);
        }
        let candidates = self.config.accounts.clone();
        self.resolve_run_target(req, project_cfg, cwd, router, &candidates, &self.state)
    }

    /// Returns the account owning the conversation being resumed in `cwd`, if this request
    /// would be routed back to it.
    pub(in crate::run::routing) fn resume_owner(
        req: &RunRequest,
        project_cfg: Option<&ProjectConfig>,
        cwd: &Path,
        targets: &[FallbackTarget],
        state: &RuntimeState,
    ) -> Option<AccountId> {
        if req.account.is_some() || Self::chain_name(req, project_cfg).is_some() {
            return None;
        }
        let provider = targets.first()?.provider;
        if req.resume.is_none() && !resumes_conversation(provider, &req.args) {
            return None;
        }
        state.last_cwd_account(cwd, provider).cloned()
    }

    pub(in crate::run::routing) fn chain_name<'a>(
        req: &'a RunRequest,
        project_cfg: Option<&'a ProjectConfig>,
    ) -> Option<&'a ChainName> {
        req.chain.as_ref().or_else(|| {
            req.provider
                .is_none()
                .then(|| project_cfg.and_then(|cfg| cfg.fallback_chain.as_ref()))
                .flatten()
        })
    }

    /// The targets of `req`, in the order they are tried when routing from `state`.
    pub(in crate::run::routing) fn run_targets(
        &self,
        req: &RunRequest,
        project_cfg: Option<&ProjectConfig>,
        state: &RuntimeState,
    ) -> Result<Vec<FallbackTarget>> {
        resolve_run_targets(&self.config, req, project_cfg, state)
    }

    pub(in crate::run::routing) fn unavailable_summary(
        state: &RuntimeState,
        accounts: &[AccountConfig],
        targets: &[FallbackTarget],
        now: DateTime<Utc>,
        require_quota: bool,
    ) -> String {
        let router = AccountRouter::new(SelectionPolicy::default()).require_quota(require_quota);
        let mut reasons = Vec::new();
        let mut next_release = None;
        for target in targets {
            for account in accounts
                .iter()
                .filter(|account| account.provider == target.provider)
            {
                let status = state.status_for(&account.id);
                if let Some(cause) = router.unavailability(account, status, &target.bucket, now) {
                    let skipped = SkippedAccount::for_target(
                        account.id.clone(),
                        target.clone(),
                        SkipCause::Unavailable(cause),
                    );
                    reasons.push(skipped.to_string());
                }
                if !require_quota
                    && account.enabled
                    && state
                        .status_for(&account.id)
                        .and_then(|status| status.paid_usage_offer(&target.bucket, now))
                        .is_some()
                {
                    reasons.push(format!(
                        "'{}' could go on with paid usage, which toly only uses after asking \
                         in a terminal",
                        account.id
                    ));
                }
                if account.enabled
                    && let Some(reset) = state
                        .status_for(&account.id)
                        .filter(|status| !status.needs_login())
                        .and_then(|status| status.next_available_at(&target.bucket, now))
                {
                    next_release =
                        Some(next_release.map_or(reset, |known: DateTime<Utc>| known.min(reset)));
                }
            }
        }
        if reasons.is_empty() {
            return "no accounts configured for the requested targets".to_owned();
        }
        if let Some(reset) = next_release {
            reasons.push(format!("next known availability: {}", reset.to_rfc3339()));
        }
        reasons.join("; ")
    }
}

/// Resolves ordered routing targets for `req` against `config` and `state`.
pub(in crate::run::routing) fn resolve_run_targets(
    config: &AppConfig,
    req: &RunRequest,
    project_cfg: Option<&ProjectConfig>,
    state: &RuntimeState,
) -> Result<Vec<FallbackTarget>> {
    let bucket = req.model.clone().unwrap_or_default();
    if let Some(id) = &req.account {
        let account = config
            .find_account(id)
            .with_context(|| format!("account '{id}' not found"))?;
        account.ensure_provider(req.provider)?;
        return Ok(vec![FallbackTarget::new(account.provider, bucket)]);
    }
    if let Some(name) = App::chain_name(req, project_cfg) {
        if let Some(chain) = BuiltinChain::named(config, name.as_str()) {
            let policy = req
                .policy
                .or_else(|| project_cfg.and_then(|cfg| cfg.default_policy))
                .unwrap_or(config.default_policy);
            let router = AccountRouter::new(policy).require_quota(req.require_quota);
            let mut targets = chain.targets(&config.accounts, &state.statuses, router, Utc::now());
            if let Some(requested_bucket) = &req.model {
                for target in &mut targets {
                    target.bucket = requested_bucket.clone();
                }
            }
            return Ok(targets);
        }
        return config
            .fallback_chains
            .get(name)
            .cloned()
            .with_context(|| format!("fallback chain '{name}' not found in config.toml"));
    }
    let provider = req
        .provider
        .context("specify a provider, `--account <id>`, or `--chain <name>`")?;
    Ok(vec![FallbackTarget::new(provider, bucket)])
}
