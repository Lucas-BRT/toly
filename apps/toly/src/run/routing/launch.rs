//! Launching the agent on the account routing chose.

use crate::app::App;
use crate::integrations::statusline;
use crate::ops::login::sign_in;
use crate::render::OutputMode;
use crate::run::decision::{Selection, write_native_preview};
use crate::run::handover::Carried;
use crate::run::observer::RunObserver;
use crate::run::routing::handover::confirm_handover;
use crate::run::routing::request::RunRequest;
use crate::run::session::{
    ActiveSessions, Console, INTERRUPTS, SessionGuard, any_sessions_stale, prune_all_sessions,
};
use crate::run::spawn::{AgentExit, RunOutcome, spawn_capturing_output, spawn_capturing_stderr};
use anyhow::{Context, Result, bail};
use chrono::Utc;
use std::io::{self, IsTerminal, Write};
use std::path::{Path, PathBuf};
use std::{env, process};
use toly_core::{
    AccountConfig, AccountId, AccountRouter, AccountStatus, CooldownEntry, ModelBucket,
    ProviderKind,
};
use toly_providers::config_sync::SyncAction;
use toly_providers::process::{account_executable, prepare_profile};
use toly_providers::{AdapterRegistry, FailedRun, LaunchRules, model_asked_for};
use toly_store::{ProjectConfig, RuntimeState};
use tracing::{debug, info, warn};

/// Full result of one single-account launch attempt, for callers such as `toly task` that
/// decide retries, handoffs or stage failure without exiting the process.
#[allow(dead_code)] // Consumed by upcoming `toly task` stage runner (#55).
pub(crate) struct AttemptOutcome {
    pub(crate) account: AccountId,
    pub(crate) exit: AgentExit,
    pub(crate) run: RunOutcome,
    pub(crate) cooldown: Option<CooldownEntry>,
}

fn toly_executable() -> Result<PathBuf> {
    let path = env::current_exe().context("cannot find the toly executable")?;
    statusline_executable(path)
}

fn statusline_executable(path: PathBuf) -> Result<PathBuf> {
    if path.is_file() {
        return Ok(path);
    }
    #[cfg(target_os = "linux")]
    {
        /// Suffix reported by procfs after the running executable is replaced.
        const DELETED_SUFFIX: &str = " (deleted)";
        if let Some(name) = path
            .file_name()
            .and_then(std::ffi::OsStr::to_str)
            .and_then(|name| name.strip_suffix(DELETED_SUFFIX))
            && !name.is_empty()
        {
            let replacement = path.with_file_name(name);
            if replacement.is_file() {
                return Ok(replacement);
            }
        }
    }
    bail!("status line executable is unavailable: {}", path.display())
}

#[cfg(all(test, target_os = "linux"))]
#[test]
fn statusline_resolves_a_replaced_executable() {
    let dir = tempfile::tempdir().expect("tempdir");
    let reported = dir.path().join("toly (deleted)");
    let replacement = dir.path().join("toly");
    assert!(statusline_executable(reported.clone()).is_err());
    std::fs::write(&replacement, []).expect("replacement");
    assert_eq!(
        statusline_executable(reported.clone()).unwrap(),
        replacement
    );
    std::fs::write(&reported, []).expect("literal filename");
    assert_eq!(statusline_executable(reported.clone()).unwrap(), reported);
}

impl App {
    /// Routes `req` and runs the agent once. A rate limit it stops at is saved as a
    /// cooldown, so the next run is routed elsewhere.
    ///
    /// Returns the status of the agent without ending this process, so that a host that
    /// outlives the agent can report it.
    pub(crate) fn run_agent(
        &mut self,
        req: &RunRequest,
        observer: &mut dyn RunObserver,
        out: &mut dyn Write,
    ) -> Result<AgentExit> {
        self.run_agent_with_readings(req, observer, out, None)
    }

    /// Runs with readings owned by this request, without probing a second time.
    pub(crate) fn run_agent_measured(
        &mut self,
        req: &RunRequest,
        observer: &mut dyn RunObserver,
        out: &mut dyn Write,
        query: super::measured::MeasuredQuery,
        readings: super::measured::MeasuredReadings,
    ) -> Result<AgentExit> {
        anyhow::ensure!(req.require_quota, "measured launch requires quota");
        self.run_agent_with_readings(req, observer, out, Some((query, readings)))
    }

    fn run_agent_with_readings(
        &mut self,
        req: &RunRequest,
        observer: &mut dyn RunObserver,
        mut out: &mut dyn Write,
        measured: Option<(
            super::measured::MeasuredQuery,
            super::measured::MeasuredReadings,
        )>,
    ) -> Result<AgentExit> {
        let cwd = env::current_dir().context("failed to resolve current directory")?;
        let project_cfg = ProjectConfig::discover(&cwd)
            .context("failed to load .toly.toml")?
            .map(|(_, cfg)| cfg);
        let project = project_cfg.as_ref();

        if measured.is_none()
            && let Some(exit) = self.run_with_host_configuration(req, observer, &mut *out)?
        {
            return Ok(exit);
        }
        if req.dry_run {
            let mode = OutputMode::detect_stdout();
            self.plan_run(req, project, &cwd, &self.state)?
                .write_for_mode(&mut out, req, &self.state.statuses, mode)?;
            return Ok(AgentExit::SUCCESS);
        }
        self.prune_stale_sessions()?;

        let router = AccountRouter::new(self.effective_policy(req, project))
            .require_quota(req.require_quota);
        let selection = if let Some((query, readings)) = measured {
            anyhow::ensure!(
                query.request() == req && query.cwd() == cwd && query.project_cfg() == project,
                "measured launch no longer matches the current request or project"
            );
            query.consume()?;
            self.select_from_measured(
                &query,
                &readings,
                router,
                &std::sync::atomic::AtomicBool::new(false),
            )?
        } else {
            self.choose_account(req, project, &cwd, router)?
        };
        observer.validate_selection(&selection)?;
        let handover = self.handover(req, project, &selection)?;
        self.ask_before_launch(observer, &selection, handover.as_ref(), req.require_quota)?;
        observer.launching(&selection);
        let result = self.launch_attempt(&cwd, req, project, selection, handover, false)?;
        if let Some(cooldown) = &result.cooldown {
            observer.rate_limited(&result.account, cooldown);
        }
        Ok(result.exit)
    }

    /// Runs the CLI on the configuration the user already has, outside any profile,
    /// for a provider that allows it while toly has no account of it and the run asks
    /// for nothing that needs one. Returns `None` if the run has to be routed.
    fn run_with_host_configuration(
        &self,
        req: &RunRequest,
        observer: &mut dyn RunObserver,
        out: &mut dyn Write,
    ) -> Result<Option<AgentExit>> {
        let Some(provider) = req.provider else {
            return Ok(None);
        };
        let Some(name) = AdapterRegistry
            .adapter_for(provider)
            .launch_rules()
            .and_then(LaunchRules::host_configuration_name)
        else {
            return Ok(None);
        };
        let needs_routing = req.account.is_some()
            || req.chain.is_some()
            || req.require_quota
            || self
                .config
                .accounts
                .iter()
                .any(|account| account.provider == provider);
        if needs_routing {
            return Ok(None);
        }
        observer.validate_host_configuration()?;
        let executable = toly_providers::HostDiscovery
            .resolve_executable(
                provider.default_binary(),
                &self.paths.home_dir,
                env::var_os("PATH").as_deref(),
            )
            .with_context(|| format!("{name} executable not found"))?;
        if req.dry_run {
            write_native_preview(
                out,
                provider,
                name,
                &executable,
                req,
                OutputMode::detect_stdout(),
            )?;
            return Ok(Some(AgentExit::SUCCESS));
        }
        let status = process::Command::new(executable)
            .args(&req.args)
            .status()
            .with_context(|| format!("failed to launch {name}"))?;
        Ok(Some(status.into()))
    }

    /// Chooses the account to launch. When quota runs out everywhere, an account that
    /// goes on at a cost is still a choice.
    fn choose_account(
        &mut self,
        req: &RunRequest,
        project: Option<&ProjectConfig>,
        cwd: &Path,
        router: AccountRouter,
    ) -> Result<Selection> {
        let selected = self.select_account(req, project, cwd, router);
        // `Ctrl-C` can arrive while every probe still succeeds: never launch after it.
        if req.require_quota && INTERRUPTS.pending() {
            let _ = writeln!(io::stderr(), "toly: interrupted; no agent was launched");
            bail!("interrupted before launch");
        }
        match selected {
            Ok(selection) => Ok(selection),
            Err(error) => self.paid_selection(req, project, &self.state)?.ok_or(error),
        }
    }

    /// Asks what has to be accepted before `selection` is launched: the arguments it
    /// would not get and paid usage. Nothing of the account is touched yet; a no is an
    /// error.
    fn ask_before_launch(
        &self,
        observer: &mut dyn RunObserver,
        selection: &Selection,
        handover: Option<&Carried>,
        require_quota: bool,
    ) -> Result<()> {
        if !confirm_handover(observer, handover, selection)? {
            bail!(
                "'{}' was not launched: not every argument can be carried over to {}, and \
                 that was not accepted (toly asks only in a terminal)",
                selection.account.id,
                selection.account.provider
            );
        }
        if let Some(question) = self.paid_question(selection) {
            anyhow::ensure!(
                !require_quota,
                "'{}' was not launched: measured quota is no longer available",
                question.account
            );
            if observer.confirm_paid_usage(&question)? {
                return Ok(());
            }
            bail!(
                "'{}' was not launched: its plan limit is used up and paid usage was not \
                 accepted (toly asks only in a terminal)",
                question.account
            );
        }
        Ok(())
    }

    /// Executes a single account launch, recording any detected rate limit without ending
    /// the process.
    #[allow(dead_code)] // Consumed by upcoming `toly task` stage runner (#55).
    pub(crate) fn launch_attempt(
        &mut self,
        cwd: &Path,
        request: &RunRequest,
        project: Option<&ProjectConfig>,
        selection: Selection,
        handover: Option<Carried>,
        capture_stdout: bool,
    ) -> Result<AttemptOutcome> {
        let Selection {
            account,
            bucket,
            reason: _,
        } = selection;

        // Recorded before the profile is touched, so `rm` cannot delete it from under us.
        let _session = SessionGuard::acquire(&self.paths, &account)?;

        let adapter = AdapterRegistry.adapter_for(account.provider);
        let env_profile = self.prepare_profile_for_run(&account)?;

        let provider = account.provider;
        let id_for_cwd = account.id.clone();
        self.update_state(|state| {
            state.record_cwd_account(cwd, provider, id_for_cwd);
        })?;

        let executable = account_executable(&account, &self.paths.home_dir);
        info!(account = %account.id, executable = %executable.display(), "launching agent CLI");
        let arguments = Self::launch_arguments(request, handover, provider, &bucket)?;
        if let Some(rules) = adapter.launch_rules() {
            rules.before_launch(&env_profile, &arguments);
        }
        let resumed_session = crate::run::autocompact::evaluate_before_resume(
            &self.config,
            project,
            &account,
            request.autocompact,
            &env_profile,
            request.resume.as_ref(),
            Some(&self.paths.telemetry_file),
        );
        let ran_model = model_asked_for(provider, &arguments);
        let mut extra_compact = crate::run::autocompact::adaptive_autocompact_args(
            &self.config,
            project,
            &account,
            request.autocompact,
            ran_model.as_ref().map(ModelBucket::as_str),
            adapter.as_ref(),
            &arguments,
            Some(&self.paths.telemetry_file),
            &crate::run::autocompact::NativeCompactionLaunch {
                profile: &env_profile,
                cwd,
                executable: &executable,
                resume: request.resume.as_ref(),
                resumed_session: resumed_session.as_ref(),
            },
        );
        let arguments = if extra_compact.is_empty() {
            arguments
        } else {
            extra_compact.extend(arguments);
            extra_compact
        };
        let arguments = self.with_status_line(&account, cwd, arguments);
        let started_at = Utc::now();
        let run = if capture_stdout {
            spawn_capturing_output(&account, &executable, &env_profile, &self.paths, &arguments)?
        } else {
            spawn_capturing_stderr(&account, &executable, &env_profile, &self.paths, &arguments)?
        };

        crate::run::autocompact::record_native_compactions_after_exit(
            &self.config,
            project,
            &account,
            request.autocompact,
            &env_profile,
            started_at,
            &self.paths.telemetry_file,
        );
        let exit = AgentExit::from(run.status);
        // A clean exit never signals a limit; stderr noise must not cool the account down.
        let cooldown = if run.status.success() {
            None
        } else {
            adapter
                .detect_rate_limit(&account, &bucket, &run.captured_stderr, Utc::now())
                .map(|detected| {
                    // Arguments that name no model leave the choice to the CLI, which may record it.
                    let ran_model = ran_model.or_else(|| {
                        adapter.launch_rules()?.failed_model(&FailedRun {
                            executable: &executable,
                            profile: &env_profile,
                            directory: cwd,
                            started_at,
                            caller: &Console,
                        })
                    });
                    CooldownEntry {
                        ran_model,
                        ..detected
                    }
                })
        };
        if let Some(entry) = cooldown.as_ref() {
            self.record_rate_limit(&account.id, entry.clone())?;
        }

        Ok(AttemptOutcome {
            account: account.id,
            exit,
            run,
            cooldown,
        })
    }

    /// The arguments of one launch. Those carried over from another provider are
    /// announced and take the place of the ones given.
    fn launch_arguments(
        request: &RunRequest,
        handover: Option<Carried>,
        provider: ProviderKind,
        bucket: &ModelBucket,
    ) -> Result<Vec<String>> {
        let Some(carried) = handover else {
            return request.arguments_for(provider, bucket);
        };
        let _ = writeln!(
            io::stderr(),
            "toly: arguments rewritten for {provider}: {}",
            carried.command()
        );
        RunRequest {
            args: carried.translation.args,
            ..request.clone()
        }
        .arguments_for(provider, bucket)
    }

    /// Sets up the status line bridge for one launch, returning the arguments to use.
    /// A launch never fails for it.
    fn with_status_line(
        &self,
        account: &AccountConfig,
        cwd: &Path,
        arguments: Vec<String>,
    ) -> Vec<String> {
        let enabled = self
            .config
            .effective_statusline()
            .enabled_for(account.provider);
        let added = match account.provider {
            ProviderKind::Claude if enabled => toly_executable().and_then(|toly| {
                let added = statusline::add_bridge(&toly, &self.paths, account, cwd, &arguments)?;
                if added.is_none() {
                    debug!(account = %account.id, "own --settings given; status line left alone");
                }
                Ok(added)
            }),
            ProviderKind::Agy => self.set_agy_status_line(account, enabled).map(|()| None),
            ProviderKind::Codex => self.set_codex_status_line(account, enabled).map(|()| None),
            ProviderKind::Copilot => self
                .set_copilot_status_line(account, enabled)
                .map(|()| None),
            ProviderKind::Opencode => self
                .set_opencode_status_line(account, enabled)
                .map(|()| None),
            ProviderKind::Claude => return arguments,
        };
        match added {
            Ok(Some(added)) => added,
            Ok(None) => arguments,
            Err(error) => {
                warn!(account = %account.id, %error, "status line bridge unavailable");
                arguments
            }
        }
    }

    /// `agy` only takes a status line from its settings, so the profile gets the
    /// bridge while the user wants it and its own entry back afterwards.
    fn set_agy_status_line(&self, account: &AccountConfig, enabled: bool) -> Result<()> {
        let line = statusline::agy_profile_line(&self.paths, account);
        if !enabled {
            line.restore()?;
        } else if !line.install(&statusline::bridge_command(
            &toly_executable()?,
            &account.id,
        )?)? {
            debug!(account = %account.id, "agy settings left alone");
        }
        Ok(())
    }

    /// Codex reads its status line MCP provider from `config.toml`, so the profile gets
    /// `toly_statusline` while the bridge is enabled and its previous choice back afterwards.
    fn set_codex_status_line(&self, account: &AccountConfig, enabled: bool) -> Result<()> {
        let line = statusline::codex_profile_line(&self.paths, account);
        if enabled {
            let toly = toly_executable()?;
            let toly = toly.to_str().context("the toly path is not valid UTF-8")?;
            if !line.install(toly, &[statusline::CODEX_COMMAND_NAME, account.id.as_str()])? {
                debug!(account = %account.id, "codex settings left alone");
            }
        } else {
            line.restore()?;
        }
        Ok(())
    }

    /// Copilot reads its custom status line from `$COPILOT_HOME/settings.json`, so the
    /// profile gets the bridge while enabled and its previous entry back afterwards.
    fn set_copilot_status_line(&self, account: &AccountConfig, enabled: bool) -> Result<()> {
        let line = statusline::copilot_profile_line(&self.paths, account);
        if !enabled {
            line.restore()?;
        } else if !line.install(&statusline::bridge_command(
            &toly_executable()?,
            &account.id,
        )?)? {
            debug!(account = %account.id, "copilot settings left alone");
        }
        Ok(())
    }

    /// `OpenCode` loads TUI plugins from `.config/opencode/cli.json`, so the profile gets
    /// `toly`'s hybrid plugin while enabled and restores `cli.json` when disabled.
    fn set_opencode_status_line(&self, account: &AccountConfig, enabled: bool) -> Result<()> {
        let line = statusline::opencode_profile_line(&self.paths, account);
        if enabled {
            let toly = toly_executable()?;
            if !line.install(
                &toly,
                &account.id,
                &self.paths.config_file,
                &self.paths.state_file,
            )? {
                debug!(account = %account.id, "opencode cli.json left alone");
            }
        } else {
            line.restore()?;
        }
        Ok(())
    }

    fn prepare_profile_for_run(
        &mut self,
        account: &AccountConfig,
    ) -> Result<toly_providers::ProfileEnvironment> {
        let interactive = io::stdin().is_terminal();
        let needs_auth = self
            .state
            .status_for(&account.id)
            .is_some_and(AccountStatus::needs_login);
        if needs_auth && interactive {
            self.redirect_to_login(account, "account requires authentication")?;
        }
        let env = prepare_profile(
            account,
            &self.paths.profiles_dir,
            &self.paths.home_dir,
            &Console,
        )?;
        if self.config.config_sync {
            self.sync_settings(account, &env);
        }
        Ok(env)
    }

    /// Brings the profile's settings in line with the real home, keeping what the profile
    /// changed itself. Left for later while another session of the account runs, since its CLI
    /// may write the same file. Never blocks the launch.
    fn sync_settings(&self, account: &AccountConfig, env: &toly_providers::ProfileEnvironment) {
        let others = RuntimeState::update_locked(&self.paths.state_file, |state| {
            state
                .statuses
                .iter_mut()
                .find(|status| status.account_id == account.id)
                .and_then(ActiveSessions::prune)
        })
        .map(|(_, active)| active.is_some_and(|active| active.others_than_this_process()));
        if !matches!(others, Ok(false)) {
            debug!(account = %account.id, "settings sync left for later: another session may be running");
            return;
        }
        match toly_providers::config_sync::sync_profile(env, &self.paths.home_dir, true) {
            Ok(changes) => {
                for change in changes.iter().filter(|change| change.action.writes()) {
                    let verb = match change.action {
                        SyncAction::Add => "added",
                        SyncAction::Remove => "removed",
                        _ => "updated",
                    };
                    let _ = writeln!(
                        io::stderr(),
                        "toly: {verb} '{}' in '{}' from '{}'",
                        change.path,
                        account.id,
                        change.host_file.display()
                    );
                }
            }
            Err(error) => {
                let _ = writeln!(
                    io::stderr(),
                    "toly: settings of '{}' not synced: {error}",
                    account.id
                );
            }
        }
    }

    fn redirect_to_login(&mut self, account: &AccountConfig, reason: &str) -> Result<()> {
        let mut stderr = io::stderr();
        writeln!(
            stderr,
            "toly: '{}' ({reason}); redirecting to 'toly login {}'...",
            account.id, account.id
        )?;
        stderr.flush()?;
        sign_in(self, account, &mut stderr)?;
        Ok(())
    }

    fn record_rate_limit(&mut self, account: &AccountId, cooldown: CooldownEntry) -> Result<()> {
        let resets_at = cooldown.resets_at;
        let bucket = cooldown.bucket.clone();
        let id = account.clone();
        self.update_state(|state| {
            state.status_for_mut(&id).set_cooldown(cooldown);
        })?;

        warn!(%account, %bucket, resets_at = %resets_at.to_rfc3339(), "rate limit detected; cooldown recorded");
        let _ = writeln!(
            io::stderr(),
            "toly: rate limit detected on '{account}' (bucket '{bucket}'); cooldown set until {}",
            resets_at.to_rfc3339()
        );
        Ok(())
    }

    fn prune_stale_sessions(&mut self) -> Result<()> {
        if !any_sessions_stale(&self.state) {
            return Ok(());
        }
        self.update_state(prune_all_sessions)?;
        Ok(())
    }
}
