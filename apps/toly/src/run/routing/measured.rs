//! Isolated per-request quota measurement before terminal handoff.

use crate::app::App;
use crate::probing::probe_accounts;
use crate::run::decision::Selection;
use crate::run::routing::request::RunRequest;
use crate::run::routing::selection::resolve_run_targets;
use crate::run::session::INTERRUPTS;
use anyhow::{Context, Result, bail};
use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use toly_core::{
    AccountConfig, AccountId, AccountRouter, AccountStatus, ChainName, FallbackTarget, ProviderKind,
};
use toly_store::{AppConfig, ProjectConfig, RuntimeState, XdgPaths};

/// Monotonic generator for per-request measurement scopes.
static NEXT_SCOPE_ID: AtomicU64 = AtomicU64::new(1);

/// Opaque identity binding a set of candidate probes to the request that triggered them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) struct MeasurementScopeId(u64);

impl MeasurementScopeId {
    fn next() -> Self {
        Self(NEXT_SCOPE_ID.fetch_add(1, Ordering::Relaxed))
    }
}

/// Owned inputs for measuring quota for one launch request before terminal handoff.
#[derive(Debug, Clone)]
pub(crate) struct MeasuredQuery {
    scope: MeasurementScopeId,
    request: RunRequest,
    project_cfg: Option<ProjectConfig>,
    cwd: PathBuf,
    paths: XdgPaths,
    fallback_chains: BTreeMap<ChainName, Vec<FallbackTarget>>,
    candidates: Vec<AccountConfig>,
    consumed: Arc<AtomicBool>,
}

impl MeasuredQuery {
    pub(in crate::run::routing) fn consume(&self) -> Result<()> {
        anyhow::ensure!(
            !self.consumed.swap(true, Ordering::AcqRel),
            "quota measurement was already used"
        );
        Ok(())
    }
    /// Scope identifier matching only readings produced for this query.
    #[must_use]
    pub(crate) const fn scope(&self) -> MeasurementScopeId {
        self.scope
    }

    /// Launch request captured when preparing this measurement query.
    #[must_use]
    pub(crate) const fn request(&self) -> &RunRequest {
        &self.request
    }

    /// Project configuration captured when preparing this measurement query.
    #[must_use]
    pub(crate) const fn project_cfg(&self) -> Option<&ProjectConfig> {
        self.project_cfg.as_ref()
    }

    /// Working directory captured for resume lookup and project routing.
    #[must_use]
    pub(crate) fn cwd(&self) -> &Path {
        &self.cwd
    }

    /// Accounts eligible for probing under this query.
    #[must_use]
    pub(crate) fn candidates(&self) -> &[AccountConfig] {
        &self.candidates
    }

    /// Measures candidates for this query while observing `cancel` and process interrupts.
    ///
    /// Reloads current configuration from disk before probing so accounts removed or renamed
    /// meanwhile are never probed and never have profile directories recreated.
    ///
    /// # Errors
    ///
    /// Returns any configuration, probe, interruption, or persistence failure.
    pub(crate) fn measure_with_cancel(
        &self,
        state: &mut RuntimeState,
        cancel: &AtomicBool,
    ) -> Result<MeasuredReadings> {
        self.measure_with_progress(state, cancel, &mut |_| {})
    }

    /// Measures the query and reports each completed account.
    pub(crate) fn measure_with_progress(
        &self,
        state: &mut RuntimeState,
        cancel: &AtomicBool,
        on_progress: &mut dyn FnMut(AccountId),
    ) -> Result<MeasuredReadings> {
        if cancel.load(Ordering::Acquire) || INTERRUPTS.pending() {
            bail!("interrupted before measuring quota");
        }

        let mut effective_config = AppConfig::load(&self.paths.config_file)
            .with_context(|| format!("failed to load {}", self.paths.config_file.display()))?;
        for (name, chain_targets) in &self.fallback_chains {
            effective_config
                .fallback_chains
                .entry(name.clone())
                .or_insert_with(|| chain_targets.clone());
        }
        let targets = resolve_run_targets(
            &effective_config,
            &self.request,
            self.project_cfg.as_ref(),
            state,
        )?;
        let valid_candidates = filter_candidates(
            &effective_config,
            &self.request,
            self.project_cfg.as_ref(),
            &self.cwd,
            &targets,
            state,
        )?;
        let query_ids: HashSet<(&AccountId, ProviderKind)> = self
            .candidates
            .iter()
            .map(|account| (&account.id, account.provider))
            .collect();
        let probe_targets: Vec<AccountConfig> = valid_candidates
            .into_iter()
            .filter(|account| query_ids.contains(&(&account.id, account.provider)))
            .collect();

        let mut measured = Vec::new();
        let mut probed_accounts = Vec::new();
        if !probe_targets.is_empty() {
            probe_accounts(
                &probe_targets,
                &effective_config.accounts,
                &self.paths,
                state,
                false,
                None,
                &mut |progress| {
                    probed_accounts.push(progress.account_id.clone());
                    measured.extend(progress.measured.cloned());
                    on_progress(progress.account_id.clone());
                },
            )
            .context("failed to refresh quota")?;
        }

        // Another session may have hit a limit while slower probes were still running.
        for status in &mut measured {
            if let Some(latest) = state.status_for(&status.account_id) {
                status.adopt_passive_cooldowns(latest);
            }
        }

        let interrupted = cancel.load(Ordering::Acquire) || INTERRUPTS.pending();
        Ok(MeasuredReadings {
            scope: self.scope,
            request: self.request.clone(),
            project_cfg: self.project_cfg.clone(),
            cwd: self.cwd.clone(),
            statuses: measured,
            probed_accounts,
            interrupted,
        })
    }

    /// Measures candidates while observing global `Ctrl-C` interrupts.
    ///
    /// # Errors
    ///
    /// Returns any error produced by [`Self::measure_with_cancel`].
    pub(crate) fn measure(&self, state: &mut RuntimeState) -> Result<MeasuredReadings> {
        let cancel = AtomicBool::new(false);
        self.measure_with_cancel(state, &cancel)
    }
}

/// Owned quota readings returned for a single [`MeasuredQuery`].
#[derive(Debug, Clone)]
pub(crate) struct MeasuredReadings {
    scope: MeasurementScopeId,
    request: RunRequest,
    project_cfg: Option<ProjectConfig>,
    cwd: PathBuf,
    statuses: Vec<AccountStatus>,
    probed_accounts: Vec<AccountId>,
    interrupted: bool,
}

impl MeasuredReadings {
    /// Request scope these readings belong to.
    #[must_use]
    pub(crate) const fn scope(&self) -> MeasurementScopeId {
        self.scope
    }

    /// Account identifiers probed during this run.
    #[must_use]
    pub(crate) fn probed_accounts(&self) -> &[AccountId] {
        &self.probed_accounts
    }

    /// Fresh statuses obtained during this probe run.
    #[must_use]
    pub(crate) fn statuses(&self) -> &[AccountStatus] {
        &self.statuses
    }

    /// Whether interruption was observed before or after probing finished.
    #[must_use]
    pub(crate) const fn is_interrupted(&self) -> bool {
        self.interrupted
    }

    /// Builds an isolated state view containing only `filtered_statuses` (never cached quota).
    #[must_use]
    pub(crate) fn isolated_state_with(
        base_state: &RuntimeState,
        filtered_statuses: Vec<AccountStatus>,
    ) -> RuntimeState {
        RuntimeState {
            statuses: filtered_statuses,
            ..base_state.clone()
        }
    }
}

pub(in crate::run::routing) fn filter_candidates(
    config: &AppConfig,
    req: &RunRequest,
    project_cfg: Option<&ProjectConfig>,
    cwd: &Path,
    targets: &[FallbackTarget],
    state: &RuntimeState,
) -> Result<Vec<AccountConfig>> {
    if let Some(id) = &req.account {
        let account = config
            .find_account(id)
            .with_context(|| format!("account '{id}' not found"))?;
        account.ensure_provider(req.provider)?;
        return Ok(vec![account.clone()]);
    }

    // A resumed conversation returns to its account even when that one is disabled.
    let resume_owner = App::resume_owner(req, project_cfg, cwd, targets, state);
    Ok(config
        .accounts
        .iter()
        .filter(|account| {
            resume_owner.as_ref() == Some(&account.id)
                || account.enabled
                    && targets
                        .iter()
                        .any(|target| target.provider == account.provider)
        })
        .cloned()
        .collect())
}

impl App {
    /// Builds an owned measurement query from current configuration on disk.
    ///
    /// # Errors
    ///
    /// Fails if configuration cannot be read or if routing targets/accounts cannot be resolved.
    pub(crate) fn prepare_measured_query(
        &mut self,
        req: &RunRequest,
        project_cfg: Option<&ProjectConfig>,
        cwd: &Path,
    ) -> Result<MeasuredQuery> {
        let disk_config = AppConfig::load(&self.paths.config_file)
            .with_context(|| format!("failed to load {}", self.paths.config_file.display()))?;
        self.config.accounts.clone_from(&disk_config.accounts);
        let targets = resolve_run_targets(&self.config, req, project_cfg, &self.state)?;
        let candidates =
            filter_candidates(&self.config, req, project_cfg, cwd, &targets, &self.state)?;
        Ok(MeasuredQuery {
            scope: MeasurementScopeId::next(),
            request: req.clone(),
            project_cfg: project_cfg.cloned(),
            cwd: cwd.to_path_buf(),
            paths: self.paths.clone(),
            fallback_chains: self.config.fallback_chains.clone(),
            candidates,
            consumed: Arc::new(AtomicBool::new(false)),
        })
    }

    /// Validates `readings` against `query`, `cancel`, and current config, returning the
    /// isolated transient `(candidates, RuntimeState)` containing only eligible readings for
    /// this request.
    ///
    /// # Errors
    ///
    /// Fails if interrupted, if `readings` do not match `query`, or if configuration fails to load.
    pub(in crate::run::routing) fn validate_measured_state(
        &mut self,
        query: &MeasuredQuery,
        readings: &MeasuredReadings,
        cancel: &AtomicBool,
    ) -> Result<(Vec<AccountConfig>, RuntimeState)> {
        if readings.is_interrupted() || cancel.load(Ordering::Acquire) || INTERRUPTS.pending() {
            bail!("interrupted before launch");
        }
        anyhow::ensure!(
            readings.scope() == query.scope(),
            "quota measurements do not belong to this request"
        );
        anyhow::ensure!(
            readings.request == query.request
                && readings.cwd == query.cwd
                && readings.project_cfg == query.project_cfg,
            "quota measurements do not match the current launch request"
        );

        let disk_config = AppConfig::load(&self.paths.config_file)
            .with_context(|| format!("failed to load {}", self.paths.config_file.display()))?;
        self.config.accounts = disk_config.accounts;

        let active: HashSet<(&AccountId, ProviderKind)> = query
            .candidates()
            .iter()
            .filter(|cand| {
                self.config
                    .accounts
                    .iter()
                    .any(|acc| acc.id == cand.id && acc.provider == cand.provider)
            })
            .map(|cand| (&cand.id, cand.provider))
            .collect();
        let current_candidates: Vec<AccountConfig> = self
            .config
            .accounts
            .iter()
            .filter(|acc| active.contains(&(&acc.id, acc.provider)))
            .cloned()
            .collect();
        let active_ids: HashSet<&AccountId> =
            current_candidates.iter().map(|acc| &acc.id).collect();
        let filtered_statuses: Vec<AccountStatus> = readings
            .statuses()
            .iter()
            .filter(|st| active_ids.contains(&st.account_id))
            .cloned()
            .collect();
        let state = MeasuredReadings::isolated_state_with(&self.state, filtered_statuses);
        Ok((current_candidates, state))
    }

    /// Applies `router` strictly to `readings` produced for `query`.
    ///
    /// # Errors
    ///
    /// Fails if interrupted (even after probes succeeded), if `readings` belong to another
    /// request or stale configuration, or if no measured candidate qualifies.
    pub(crate) fn select_from_measured(
        &mut self,
        query: &MeasuredQuery,
        readings: &MeasuredReadings,
        router: AccountRouter,
        cancel: &AtomicBool,
    ) -> Result<Selection> {
        let (candidates, isolated_state) = self.validate_measured_state(query, readings, cancel)?;
        self.resolve_run_target(
            query.request(),
            query.project_cfg(),
            query.cwd(),
            router,
            &candidates,
            &isolated_state,
        )
    }
}
