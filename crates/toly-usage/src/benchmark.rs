//! Opt-in timing of the existing quota transports with configured accounts.

use crate::{
    ProbeOutput, QuotaServer, UsageError, opencode, parse_quota_snapshot, read_account, rpc,
};
use anyhow::{Context, Result, bail, ensure};
use chrono::Utc;
use std::env;
use std::io::{self, Write};
use std::num::NonZeroU32;
use std::process::Command;
use std::thread;
use std::time::{Duration, Instant};
use toly_core::{AccountConfig, AccountId, ProviderKind};
use toly_providers::process::{Caller, account_executable, prepare_profile};
use toly_store::{AppConfig, XdgPaths};

const CODEX_ACCOUNT: &str = "TOLY_BENCH_CODEX_ACCOUNT";
const OPENCODE_ACCOUNT: &str = "TOLY_BENCH_OPENCODE_ACCOUNT";
const SAMPLE_COUNT: &str = "TOLY_BENCH_SAMPLES";
const SAMPLE_INTERVAL: &str = "TOLY_BENCH_INTERVAL_SECONDS";
const DEFAULT_SAMPLES: u32 = 5;
const MIN_SAMPLES: u32 = 2;
const MAX_SAMPLES: u32 = 30;
const MAX_INTERVAL_SECONDS: u64 = 120;
const OPENCODE_AUTH: &[&str] = &["auth", "list", "--format", "json"];
const OPENCODE_MODELS: &[&str] = &["models"];

struct BenchmarkCaller;

impl Caller for BenchmarkCaller {
    fn cancelled(&self) -> bool {
        false
    }

    fn notice(&self, _message: &str) {}
}

#[test]
#[ignore = "explicitly select the real provider accounts whose quotas may be read"]
fn quota_refresh_benchmark() -> Result<()> {
    let paths = XdgPaths::from_env()?;
    let config = AppConfig::load(&paths.config_file)?;
    let codex = selected_account(&config, CODEX_ACCOUNT, ProviderKind::Codex)?;
    let opencode = selected_account(&config, OPENCODE_ACCOUNT, ProviderKind::Opencode)?;
    ensure!(
        codex.is_some() || opencode.is_some(),
        "set {CODEX_ACCOUNT} or {OPENCODE_ACCOUNT}"
    );
    let samples = match env::var(SAMPLE_COUNT) {
        Ok(value) => value
            .parse()
            .with_context(|| format!("invalid {SAMPLE_COUNT}"))?,
        Err(env::VarError::NotPresent) => DEFAULT_SAMPLES,
        Err(error) => return Err(error).context(SAMPLE_COUNT),
    };
    ensure!(
        (MIN_SAMPLES..=MAX_SAMPLES).contains(&samples),
        "{SAMPLE_COUNT} must be between {MIN_SAMPLES} and {MAX_SAMPLES}"
    );
    let interval = match env::var(SAMPLE_INTERVAL) {
        Ok(value) => value
            .parse()
            .with_context(|| format!("invalid {SAMPLE_INTERVAL}"))?,
        Err(env::VarError::NotPresent) => 0,
        Err(error) => return Err(error).context(SAMPLE_INTERVAL),
    };
    ensure!(
        interval <= MAX_INTERVAL_SECONDS,
        "{SAMPLE_INTERVAL} must be at most {MAX_INTERVAL_SECONDS}"
    );
    let mut out = io::stdout().lock();
    if let Some(account) = codex {
        codex_benchmark(
            account,
            &paths,
            samples,
            Duration::from_secs(interval),
            &mut out,
        )?;
    }
    if let Some(account) = opencode {
        opencode_benchmark(account, &config.accounts, &paths, samples, &mut out)?;
    }
    Ok(())
}

fn selected_account<'a>(
    config: &'a AppConfig,
    variable: &str,
    provider: ProviderKind,
) -> Result<Option<&'a AccountConfig>> {
    let value = match env::var(variable) {
        Ok(value) => value,
        Err(env::VarError::NotPresent) => return Ok(None),
        Err(error) => return Err(error).context(variable.to_owned()),
    };
    let id = value
        .parse::<AccountId>()
        .with_context(|| format!("invalid {variable}"))?;
    let account = config
        .find_account(&id)
        .with_context(|| format!("no account matches {variable}"))?;
    ensure!(
        account.provider == provider,
        "{variable} must name a {provider} account"
    );
    Ok(Some(account))
}

fn codex_benchmark(
    account: &AccountConfig,
    paths: &XdgPaths,
    samples: u32,
    interval: Duration,
    out: &mut impl Write,
) -> Result<()> {
    let caller = BenchmarkCaller;
    let profile = prepare_profile(account, &paths.profiles_dir, &paths.home_dir, &caller)?;
    let executable = account_executable(account, &paths.home_dir);
    let command = || {
        let mut child = Command::new(&executable);
        profile.apply_to_command(&mut child);
        child
    };
    let server = QuotaServer::CodexAppServer;
    let mut warm_times = Vec::new();
    let mut fresh_times = Vec::new();
    let mut previous_fresh: Option<ProbeOutput> = None;
    let mut matched = 0;
    let mut changed = 0;
    let readings = NonZeroU32::new(samples + 1).context("missing Codex sample count")?;
    let mut warmup = true;
    rpc::read_quota_series(command(), server, &caller, readings, |warm, elapsed| {
        if warmup {
            warmup = false;
            return Ok(());
        }
        let warm = parse_quota_snapshot(ProviderKind::Codex, warm)?;
        let start = Instant::now();
        let fresh = rpc::read_quota(command(), server, &caller)?;
        fresh_times.push(start.elapsed());
        warm_times.push(elapsed);
        let fresh = parse_quota_snapshot(ProviderKind::Codex, &fresh)?;
        if fresh.windows.is_empty() || warm.windows.is_empty() {
            return Err(UsageError::unusable("Codex returned no quota windows"));
        }
        matched += u32::from(warm == fresh);
        changed += u32::from(previous_fresh.as_ref().is_some_and(|last| *last != fresh));
        previous_fresh = Some(fresh);
        if warm_times.len() < samples as usize {
            thread::sleep(interval);
        }
        Ok(())
    })?;
    report(out, "Codex fresh process (end to end)", &mut fresh_times)?;
    report(out, "Codex reused process (quota request)", &mut warm_times)?;
    writeln!(
        out,
        "Codex quota snapshots matched {matched}/{samples} pairs. Fresh snapshots changed {changed} times."
    )?;
    if changed == 0 {
        writeln!(out, "Quota freshness during a change was inconclusive.")?;
    }
    Ok(())
}

fn opencode_benchmark(
    account: &AccountConfig,
    accounts: &[AccountConfig],
    paths: &XdgPaths,
    samples: u32,
    out: &mut impl Write,
) -> Result<()> {
    let caller = BenchmarkCaller;
    let profile = prepare_profile(account, &paths.profiles_dir, &paths.home_dir, &caller)?;
    let executable = account_executable(account, &paths.home_dir);
    let command = |args| opencode::opencode_output(&executable, &profile, args, &caller);
    let mut auth_times = Vec::new();
    let mut model_times = Vec::new();
    let mut parallel_times = Vec::new();
    let mut serial_times = Vec::new();
    let mut probe_times = Vec::new();
    let mut matched = 0;
    let mut integrations_measured = 0;
    for index in 0..samples {
        let mut serial = || -> Result<_> {
            let start = Instant::now();
            let auth = command(OPENCODE_AUTH)?;
            auth_times.push(start.elapsed());
            let start_models = Instant::now();
            let models = command(OPENCODE_MODELS)?;
            model_times.push(start_models.elapsed());
            serial_times.push(start.elapsed());
            Ok((auth, models))
        };
        let mut parallel = || -> Result<_> {
            let start = Instant::now();
            let pair = thread::scope(|scope| -> Result<_> {
                let auth = scope.spawn(|| command(OPENCODE_AUTH));
                let models = command(OPENCODE_MODELS);
                let auth = auth
                    .join()
                    .map_err(|_| anyhow::anyhow!("OpenCode auth worker panicked"))?;
                Ok((auth?, models?))
            })?;
            parallel_times.push(start.elapsed());
            Ok(pair)
        };
        let (sequential, concurrent) = if index % 2 == 0 {
            (serial()?, parallel()?)
        } else {
            let concurrent = parallel()?;
            (serial()?, concurrent)
        };
        let auth = |raw: &[u8]| {
            serde_json::from_slice::<serde_json::Value>(raw)
                .map_err(|_| anyhow::anyhow!("could not compare OpenCode auth lists"))
        };
        let models = |raw: Vec<u8>| {
            let mut lines: Vec<_> = raw
                .split(|byte| *byte == b'\n')
                .map(<[u8]>::to_vec)
                .collect();
            lines.sort_unstable();
            lines
        };
        matched += u32::from(
            auth(&sequential.0)? == auth(&concurrent.0)?
                && models(sequential.1) == models(concurrent.1),
        );

        let start = Instant::now();
        let reading = read_account(account, accounts, paths, Utc::now(), &caller)?;
        probe_times.push(start.elapsed());
        if reading.windows.is_empty() && reading.model_buckets.is_empty() {
            bail!("OpenCode returned neither connections nor a model catalog");
        }
        integrations_measured += u32::from(
            reading.key_budget.is_some()
                || reading
                    .windows
                    .iter()
                    .any(|window| window.remaining.is_some()),
        );
    }
    report(out, "OpenCode auth list", &mut auth_times)?;
    report(out, "OpenCode models", &mut model_times)?;
    report(out, "OpenCode auth + models (serial)", &mut serial_times)?;
    report(
        out,
        "OpenCode auth + models (parallel)",
        &mut parallel_times,
    )?;
    report(out, "OpenCode full quota read", &mut probe_times)?;
    writeln!(
        out,
        "OpenCode outputs matched {matched}/{samples} pairs. Full reads measured integration quota in {integrations_measured}/{samples} samples."
    )?;
    Ok(())
}

fn report(out: &mut impl Write, name: &str, times: &mut [Duration]) -> io::Result<()> {
    times.sort_unstable();
    let lower = times[(times.len() - 1) / 2];
    let median = lower + times[times.len() / 2].saturating_sub(lower) / 2;
    writeln!(
        out,
        "{name}: median {median:.1?}, range {:.1?}–{:.1?}",
        times[0],
        times[times.len() - 1]
    )
}
