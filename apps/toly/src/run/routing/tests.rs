use super::*;
use crate::app::App;
use crate::run::decision::Selection;
use crate::run::handover::HandoverQuestion;
use crate::run::observer::RunObserver;
use crate::run::paid_usage::PaidQuestion;
use crate::run::session::INTERRUPTS;
use crate::run::session::install_ctrlc_handler;
use crate::run::spawn::AgentExit;
use anyhow::Result;
use chrono::TimeDelta;
use chrono::Utc;
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::thread;
use std::time::{Duration, Instant};
use tempfile::TempDir;
use toly_core::{AccountConfig, AccountId, CooldownEntry, ModelBucket, ProviderKind};
use toly_core::{
    Metric, MetricPeriod, MetricReading, MetricRole, MetricScope, Money, Priority, QuotaWindow,
    RemainingPercent,
};
use toly_store::XdgPaths;
use toly_store::{AppConfig, RuntimeState};

/// Executable file mode of the fake agent.
const SCRIPT_MODE: u32 = 0o755;
/// Longest wait for a signal sent to the test process to be recorded.
const SIGNAL_DEADLINE: Duration = Duration::from_secs(5);
/// Exit status of a fake agent that fails.
const AGENT_FAILURE_CODE: i32 = 7;

/// An application over temporary directories whose accounts run a script as the agent.
struct Host {
    dir: TempDir,
    app: App,
}

impl Host {
    fn new(agent: &str) -> Self {
        Self::with_accounts(&["work"], agent)
    }

    /// Accounts of one provider, preferred in the order given.
    fn with_accounts(ids: &[&str], agent: &str) -> Self {
        let dir = TempDir::new().expect("temp dir");
        let paths = XdgPaths::under(dir.path());
        fs::create_dir_all(&paths.home_dir).expect("create fake home");
        let script = dir.path().join("agent.sh");
        fs::write(&script, format!("#!/bin/sh\n{agent}\n")).expect("write agent");
        fs::set_permissions(&script, fs::Permissions::from_mode(SCRIPT_MODE))
            .expect("make executable");
        let mut config = AppConfig::default();
        for (priority, id) in (1..).zip(ids) {
            let mut account = AccountConfig::new(
                account_id(id),
                ProviderKind::Codex,
                (*id).to_owned().parse().expect("label"),
            );
            account.binary_override = Some(script.display().to_string());
            account.priority = Priority::new(priority);
            config.upsert_account(account);
        }
        config.save_atomic(&paths.config_file).expect("save config");
        Self {
            dir,
            app: App {
                paths,
                config,
                state: RuntimeState::default(),
            },
        }
    }

    /// A run of the first account, named explicitly.
    fn run(&mut self) -> AgentExit {
        let mut request = automatic();
        request.account = Some(account_id("work"));
        self.follow(&request, &mut Recorder::default())
    }

    fn follow(&mut self, request: &RunRequest, observer: &mut Recorder) -> AgentExit {
        self.app
            .run_agent(request, observer, &mut Vec::new())
            .expect("run agent")
    }

    fn recorded_sessions(&self) -> u32 {
        RuntimeState::load(&self.app.paths.state_file)
            .expect("load state")
            .status_for(&account_id("work"))
            .map_or(0, |status| status.sessions.count())
    }
}

fn account_id(id: &str) -> AccountId {
    id.parse().expect("id")
}

/// What `toly run codex` asks for.
fn automatic() -> RunRequest {
    RunRequest {
        account: None,
        provider: Some(ProviderKind::Codex),
        chain: None,
        model: None,
        policy: None,
        autocompact: None,
        dry_run: false,
        require_quota: false,
        resume: None,
        args: Vec::new(),
    }
}

/// Writes down what a run reports, and answers its questions.
#[derive(Default)]
struct Recorder {
    events: Vec<String>,
    accept_paid_usage: bool,
    accept_handover: bool,
}

impl RunObserver for Recorder {
    fn launching(&mut self, selection: &Selection) {
        self.events.push(format!("launch {}", selection.account.id));
    }

    fn rate_limited(&mut self, account: &AccountId, _cooldown: &CooldownEntry) {
        self.events.push(format!("limit {account}"));
    }

    fn confirm_handover(&mut self, question: &HandoverQuestion) -> Result<bool> {
        self.events.push(format!("hand over {}", question.account));
        Ok(self.accept_handover)
    }

    fn confirm_paid_usage(&mut self, question: &PaidQuestion) -> Result<bool> {
        self.events.push(format!("pay {}", question.account));
        Ok(self.accept_paid_usage)
    }
}

/// Dashboard-like observer that refuses a route other than the one shown.
struct DisplayedOwner {
    owner: AccountId,
    launches: usize,
}

impl RunObserver for DisplayedOwner {
    fn validate_selection(&mut self, selection: &Selection) -> Result<()> {
        anyhow::ensure!(
            selection.account.id == self.owner,
            "displayed owner changed"
        );
        Ok(())
    }

    fn launching(&mut self, _: &Selection) {
        self.launches += 1;
    }
}

#[test]
fn changed_displayed_owner_requires_new_activation() {
    let mut host = Host::with_accounts(&["work", "spare"], "exit 0");
    let mut observer = DisplayedOwner {
        owner: account_id("spare"),
        launches: 0,
    };
    let result = host
        .app
        .run_agent(&automatic(), &mut observer, &mut Vec::new());
    assert!(result.is_err());
    assert_eq!(observer.launches, 0);
    observer.owner = account_id("work");
    let exit = host
        .app
        .run_agent(&automatic(), &mut observer, &mut Vec::new())
        .expect("reviewed launch");
    assert_eq!(exit, AgentExit::SUCCESS);
    assert_eq!(observer.launches, 1);
}

#[test]
fn same_request_enters_child_once() {
    let mut host = Host::new("exit 0");
    let mut observer = DisplayedOwner {
        owner: account_id("work"),
        launches: 0,
    };
    let exit = host
        .app
        .run_agent(&automatic(), &mut observer, &mut Vec::new())
        .expect("launch");
    assert_eq!(exit, AgentExit::SUCCESS);
    assert_eq!(observer.launches, 1);
}

#[test]
fn a_recorded_limit_keeps_the_model_the_agent_was_asked_for() {
    for (args, model) in [
        (vec!["-m", "gpt-test", "fix it"], Some("gpt-test")),
        (vec!["fix it"], None),
    ] {
        let mut host = Host::new(&limited_on("*"));
        let mut request = automatic();
        request.args = args.iter().map(|arg| (*arg).to_owned()).collect();

        let exit = host.follow(&request, &mut Recorder::default());

        assert_ne!(exit, AgentExit::SUCCESS);
        let state = RuntimeState::load(&host.app.paths.state_file).expect("load state");
        let status = state.status_for(&account_id("work")).expect("status");
        let ran: Vec<_> = status
            .cooldowns
            .iter()
            .map(|entry| entry.ran_model.as_ref().map(ModelBucket::as_str))
            .collect();
        assert_eq!(ran, [model], "{args:?}");
    }
}

/// A fake `opencode` whose run hits a limit and whose one session, changed far in the
/// future of the run, says which model failed.
fn opencode_failing_on(model_id: &str) -> String {
    let later = i64::MAX;
    format!(
        "case \"$1 $2\" in\n\
         'session list') printf '[{{\"id\":\"ses_a\",\"directory\":\"%s\",\"updated\":{later}}}]' \"$PWD\";;\n\
         'session export') echo '{{\"messages\":[{{\"finish\":\"error\",\"time\":{{\"created\":{later}}},\"model\":{{\"providerID\":\"openrouter\",\"id\":\"{model_id}\"}}}}]}}';;\n\
         *) echo 'Error: Rate limit exceeded. Please try again later.' >&2; exit {AGENT_FAILURE_CODE};;\n\
         esac"
    )
}

#[test]
fn a_limit_of_a_run_naming_no_model_takes_it_from_the_session_that_failed() {
    let mut host = Host::new(&opencode_failing_on("~vendor/latest"));
    host.app.config.accounts[0].provider = ProviderKind::Opencode;
    host.app
        .config
        .save_atomic(&host.app.paths.config_file)
        .expect("save config");
    let mut request = automatic();
    request.provider = Some(ProviderKind::Opencode);
    request.args = vec!["run".to_owned(), "fix it".to_owned()];

    let exit = host.follow(&request, &mut Recorder::default());

    assert_ne!(exit, AgentExit::SUCCESS);
    let state = RuntimeState::load(&host.app.paths.state_file).expect("load state");
    let status = state.status_for(&account_id("work")).expect("status");
    let ran: Vec<_> = status
        .cooldowns
        .iter()
        .map(|entry| entry.ran_model.as_ref().map(ModelBucket::as_str))
        .collect();
    assert_eq!(ran, [Some("openrouter/~vendor/latest")]);
}

#[test]
fn a_limit_message_of_an_agent_that_succeeded_changes_nothing() {
    let mut host = Host::with_accounts(
        &["work", "spare"],
        "echo 'Error 429: usage limit reached, try again in 45 minutes' >&2",
    );
    let mut seen = Recorder::default();

    assert_eq!(host.follow(&automatic(), &mut seen), AgentExit::SUCCESS);

    assert_eq!(seen.events, ["launch work"]);
    let state = RuntimeState::load(&host.app.paths.state_file).expect("load state");
    let cooling = state
        .status_for(&account_id("work"))
        .map_or(0, |status| status.cooldowns.len());
    assert_eq!(cooling, 0);
}

#[test]
fn a_run_without_a_usable_account_fails_before_anything_is_launched() {
    let mut host = Host::new("exit 0");
    cool_codex_down(&mut host);
    let mut seen = Recorder::default();

    let refused = host.app.run_agent(&automatic(), &mut seen, &mut Vec::new());

    assert!(refused.is_err(), "{refused:?}");
    assert_eq!(seen.events, Vec::<String>::new());
    assert!(!host.dir.path().join("profiles/codex/work").exists());
}

/// A fake agent that hits a rate limit on the accounts matched by `limited`.
fn limited_on(limited: &str) -> String {
    format!(
        "case \"$CODEX_HOME\" in {limited}) \
         echo 'Error 429: usage limit reached, try again in 45 minutes' >&2; \
         exit {AGENT_FAILURE_CODE};; esac"
    )
}

#[test]
fn a_rate_limit_ends_the_run_and_the_next_run_goes_to_another_account() {
    let mut host = Host::with_accounts(&["work", "spare"], &limited_on("*/work*"));
    let mut seen = Recorder::default();

    let exit = host.follow(&automatic(), &mut seen);

    // Nothing else is started: toly does not move a run to another account.
    assert_eq!(exit, AgentExit::from_code(AGENT_FAILURE_CODE));
    assert_eq!(seen.events, ["launch work", "limit work"]);
    assert!(!host.dir.path().join("profiles/codex/spare").exists());

    // The saved cooldown steers the next run.
    let mut seen = Recorder::default();
    assert_eq!(host.follow(&automatic(), &mut seen), AgentExit::SUCCESS);
    assert_eq!(seen.events, ["launch spare"]);
}

#[test]
fn a_normal_exit_reports_one_launch_and_nothing_else() {
    let mut host = Host::with_accounts(&["work", "spare"], "exit 0");
    let mut seen = Recorder::default();

    assert_eq!(host.follow(&automatic(), &mut seen), AgentExit::SUCCESS);

    assert_eq!(seen.events, ["launch work"]);
}

#[test]
fn an_ordinary_error_is_not_a_limit() {
    let mut host = Host::with_accounts(&["work", "spare"], &format!("exit {AGENT_FAILURE_CODE}"));
    let mut seen = Recorder::default();

    let exit = host.follow(&automatic(), &mut seen);

    assert_eq!(exit, AgentExit::from_code(AGENT_FAILURE_CODE));
    assert_eq!(seen.events, ["launch work"]);
}

/// A Codex account that hits its limit and, next in a chain, a Claude one that
/// writes down the arguments it gets.
fn codex_then_claude() -> Host {
    let agent = format!(
        "{}\n[ -n \"$CLAUDE_CONFIG_DIR\" ] && printf '%s\\n' \"$@\" > \"$CLAUDE_CONFIG_DIR/args\"\nexit 0",
        limited_on("*/work*")
    );
    let mut host = Host::with_accounts(&["work", "spare"], &agent);
    let spare = account_id("spare");
    let account = host.app.config.find_account_mut(&spare).expect("spare");
    account.provider = ProviderKind::Claude;
    let targets = ["codex", "claude"].map(|target| target.parse().expect("target"));
    host.app
        .config
        .fallback_chains
        .insert("both".parse().expect("chain"), targets.to_vec());
    host.app
        .config
        .save_atomic(&host.app.paths.config_file)
        .expect("save config");
    host
}

fn over_both(args: &[&str]) -> RunRequest {
    RunRequest {
        provider: None,
        chain: Some("both".parse().expect("chain")),
        args: args.iter().map(|arg| (*arg).to_owned()).collect(),
        ..automatic()
    }
}

fn arguments_of_claude(host: &Host) -> Option<String> {
    fs::read_to_string(host.dir.path().join("profiles/claude/spare/args")).ok()
}

/// Leaves the Codex account of [`codex_then_claude`] cooling down, so that a run
/// starts on the Claude one.
fn cool_codex_down(host: &mut Host) {
    let work = account_id("work");
    host.app
        .update_state(|state| {
            state.status_for_mut(&work).cooldowns.push(CooldownEntry {
                bucket: ModelBucket::default_bucket(),
                resets_at: Utc::now() + TimeDelta::hours(1),
                reason: "test".to_owned(),
                ran_model: None,
            });
        })
        .expect("save state");
}

#[test]
fn a_run_starting_on_a_later_provider_of_the_chain_hands_over_too() {
    let mut host = codex_then_claude();
    cool_codex_down(&mut host);
    let mut seen = Recorder::default();
    let request = over_both(&["--sandbox", "read-only", "fix it"]);

    let refused = host.app.run_agent(&request, &mut seen, &mut Vec::new());

    let error = refused.expect_err("not launched").to_string();
    assert!(error.contains("'spare' was not launched"), "{error}");
    assert_eq!(seen.events, ["hand over spare"]);
    assert!(!host.dir.path().join("profiles/claude/spare").exists());

    let mut seen = Recorder {
        accept_handover: true,
        ..Recorder::default()
    };
    assert_eq!(host.follow(&request, &mut seen), AgentExit::SUCCESS);
    assert_eq!(seen.events, ["hand over spare", "launch spare"]);
    assert_eq!(arguments_of_claude(&host).as_deref(), Some("--\nfix it\n"));
}

#[test]
fn a_start_that_keeps_everything_asks_nothing_and_the_dry_run_shows_it() {
    let mut host = codex_then_claude();
    cool_codex_down(&mut host);
    let mut request = over_both(&["exec", "fix it"]);
    request.dry_run = true;
    let mut out = Vec::new();
    let exit = host
        .app
        .run_agent(&request, &mut Recorder::default(), &mut out)
        .expect("dry run");
    assert_eq!(exit, AgentExit::SUCCESS);
    let printed = String::from_utf8(out).expect("text");
    assert!(
        printed.contains("args rewritten from codex: claude -p -- 'fix it'\n"),
        "{printed}"
    );

    request.dry_run = false;
    let mut seen = Recorder::default();
    assert_eq!(host.follow(&request, &mut seen), AgentExit::SUCCESS);
    assert_eq!(seen.events, ["launch spare"]);
    assert_eq!(
        arguments_of_claude(&host).as_deref(),
        Some("-p\n--\nfix it\n")
    );
}

#[test]
fn a_built_in_chain_runs_unconfigured_and_hands_over_from_the_best_priority() {
    let mut host = codex_then_claude();
    let spare = account_id("spare");
    host.app
        .update_state(|state| {
            state.status_for_mut(&spare).windows = vec![QuotaWindow {
                window_name: "weekly".to_owned(),
                bucket: ModelBucket::default_bucket(),
                remaining: Some(RemainingPercent::try_from(90).expect("percent")),
                resets_at: None,
                remaining_hundredths: None,
            }];
        })
        .expect("save state");
    let mut request = over_both(&["exec", "fix it"]);

    // By priority the Codex account comes first and gets the arguments as written.
    request.chain = Some("all-priority".parse().expect("chain"));
    let mut seen = Recorder::default();
    assert_eq!(
        host.follow(&request, &mut seen),
        AgentExit::from_code(AGENT_FAILURE_CODE)
    );
    assert_eq!(seen.events, ["launch work", "limit work"]);

    // By quota the Claude one comes first, and still reads them as Codex arguments.
    request.chain = Some("all-quota".parse().expect("chain"));
    let mut seen = Recorder::default();
    assert_eq!(host.follow(&request, &mut seen), AgentExit::SUCCESS);
    assert_eq!(seen.events, ["launch spare"]);
    assert_eq!(
        arguments_of_claude(&host).as_deref(),
        Some("-p\n--\nfix it\n")
    );
}

/// The agent stands in for a terminal, which signals it and `toly` together.
/// Installing the handler is process-wide; nextest runs each test in its own process.
#[test]
fn a_host_can_forget_a_ctrl_c_received_while_the_agent_ran() {
    install_ctrlc_handler();
    let mut host = Host::new("kill -INT $PPID");

    assert_eq!(host.run(), AgentExit::SUCCESS);

    // A test does not run on the main thread, which may be the one that takes a
    // signal sent to the process, so the record can trail the agent's exit here.
    let deadline = Instant::now() + SIGNAL_DEADLINE;
    while !INTERRUPTS.pending() {
        assert!(Instant::now() < deadline, "the CLI must see the press");
        thread::yield_now();
    }
    INTERRUPTS.clear();
    assert!(!INTERRUPTS.pending(), "the host must not end");
}

/// A host that outlives the agent, such as the TUI, must get the status back.
#[test]
fn run_agent_returns_a_failed_status_to_its_caller_and_releases_the_session() {
    let mut host = Host::new(&format!(
        "touch \"$CODEX_HOME/ran\"\nexit {AGENT_FAILURE_CODE}"
    ));

    for _ in 0..2 {
        assert_eq!(host.run(), AgentExit::from_code(AGENT_FAILURE_CODE));
        assert_eq!(host.recorded_sessions(), 0);
    }
    assert!(host.dir.path().join("profiles/codex/work/ran").exists());
}

/// Uses up the included limit of `id`, leaving it paid usage to go on with.
fn use_up(host: &mut Host, id: &str) {
    let id = account_id(id);
    host.app
        .update_state(|state| {
            let status = state.status_for_mut(&id);
            status.windows = vec![QuotaWindow {
                window_name: "current session".to_owned(),
                bucket: ModelBucket::default_bucket(),
                remaining: Some(RemainingPercent::try_from(0).expect("percent")),
                resets_at: Some(Utc::now() + TimeDelta::hours(1)),
                remaining_hundredths: None,
            }];
            status.metrics = vec![Metric {
                scope: MetricScope::Account,
                period: Some(MetricPeriod::Month),
                reading: MetricReading::Spend {
                    used: Money {
                        minor: 0,
                        currency: "USD".to_owned(),
                        exponent: 2,
                    },
                    limit: None,
                },
                role: MetricRole::Reserve { usable: true },
            }];
        })
        .expect("save state");
}

#[test]
fn paid_usage_is_not_asked_about_while_another_account_has_included_quota() {
    let mut host = Host::with_accounts(&["work", "spare"], "exit 0");
    use_up(&mut host, "work");
    let mut seen = Recorder::default();

    assert_eq!(host.follow(&automatic(), &mut seen), AgentExit::SUCCESS);

    assert_eq!(seen.events, ["launch spare"]);
}

#[test]
fn with_every_limit_used_up_an_account_runs_on_paid_usage_only_after_a_yes() {
    let mut host = Host::new("touch \"$CODEX_HOME/ran\"");
    use_up(&mut host, "work");
    let ran = host.dir.path().join("profiles/codex/work/ran");
    let mut named = automatic();
    named.account = Some(account_id("work"));

    for request in [automatic(), named] {
        let mut seen = Recorder::default();
        let refused = host.app.run_agent(&request, &mut seen, &mut Vec::new());
        let message = refused.expect_err("refused").to_string();
        assert!(message.contains("paid usage"), "{message}");
        assert_eq!(seen.events, ["pay work"]);
        assert!(!ran.exists());
    }

    let mut seen = Recorder {
        accept_paid_usage: true,
        ..Recorder::default()
    };
    assert_eq!(host.follow(&automatic(), &mut seen), AgentExit::SUCCESS);

    assert_eq!(seen.events, ["pay work", "launch work"]);
    assert!(ran.exists());
    assert_eq!(host.recorded_sessions(), 0);
}

fn setup_scripted_probe_host(ids_and_providers: &[(&str, ProviderKind, bool)]) -> Host {
    let dir = TempDir::new().expect("temp dir");
    let paths = XdgPaths::under(dir.path());
    fs::create_dir_all(&paths.home_dir).expect("create fake home");
    let root = dir.path().display().to_string();
    let script = dir.path().join("probe-agent.sh");
    let body = format!(
        r#"#!/bin/sh
root='{root}'
account="${{CODEX_HOME##*/}}"
if [ "$account" = "" ] && [ -n "${{CLAUDE_CONFIG_DIR:-}}" ]; then
  account="${{CLAUDE_CONFIG_DIR##*/}}"
fi
if [ "${{1:-}}" = "app-server" ]; then
  echo "$account" >> "$root/probes.log"
  IFS= read -r _
  printf '%s\n' '{{"id":1,"result":{{}}}}'
  IFS= read -r _
  IFS= read -r _
  [ -e "$root/used-$account" ] || exit 2
  printf '{{"id":2,"result":{{"rateLimits":{{"primary":{{"usedPercent":%s,"resetsAt":4102444800}}}}}}}}\n' "$(cat "$root/used-$account")"
else
  echo "$account" >> "$root/launches.log"
  exit 0
fi
"#
    );
    fs::write(&script, body).expect("write probe script");
    fs::set_permissions(&script, fs::Permissions::from_mode(SCRIPT_MODE)).expect("chmod");

    let mut config = AppConfig::default();
    for (idx, (id, provider, enabled)) in ids_and_providers.iter().enumerate() {
        let mut account = AccountConfig::new(
            account_id(id),
            *provider,
            (*id).to_owned().parse().expect("label"),
        );
        account.binary_override = Some(script.display().to_string());
        account.priority = Priority::new(u8::try_from(idx + 1).expect("priority"));
        account.enabled = *enabled;
        config.upsert_account(account);
    }
    config.save_atomic(&paths.config_file).expect("save config");
    Host {
        dir,
        app: App {
            paths,
            config,
            state: RuntimeState::default(),
        },
    }
}

#[test]
fn measured_launch_probes_once_and_never_pays() {
    let mut host = setup_scripted_probe_host(&[("work", ProviderKind::Codex, true)]);
    fs::write(host.dir.path().join("used-work"), "20").expect("write quota");
    let mut request = automatic();
    request.require_quota = true;
    let cwd = std::env::current_dir().expect("cwd");
    let query = host
        .app
        .prepare_measured_query(&request, None, &cwd)
        .expect("query");
    let readings = query.measure(&mut host.app.state).expect("measure");
    let duplicate = (query.clone(), readings.clone());
    let mut seen = Recorder::default();
    let exit = host
        .app
        .run_agent_measured(&request, &mut seen, &mut Vec::new(), query, readings)
        .expect("run");
    assert_eq!(exit, AgentExit::SUCCESS);
    assert_eq!(seen.events, ["launch work"]);
    assert!(
        host.app
            .run_agent_measured(
                &request,
                &mut seen,
                &mut Vec::new(),
                duplicate.0,
                duplicate.1
            )
            .is_err()
    );
    assert_eq!(seen.events, ["launch work"]);
    assert_eq!(
        fs::read_to_string(host.dir.path().join("probes.log"))
            .expect("probes")
            .lines()
            .count(),
        1
    );
    use_up(&mut host, "work");
    fs::write(host.dir.path().join("used-work"), "100").expect("used quota");
    let query = host
        .app
        .prepare_measured_query(&request, None, &cwd)
        .expect("query");
    let readings = query.measure(&mut host.app.state).expect("measure");
    let mut declined = Recorder {
        accept_paid_usage: true,
        ..Recorder::default()
    };
    assert!(
        host.app
            .run_agent_measured(&request, &mut declined, &mut Vec::new(), query, readings)
            .is_err()
    );
    assert!(
        declined.events.is_empty(),
        "measured routing must not ask to pay"
    );
}

#[test]
fn only_this_requests_measurements_qualify() {
    let mut host = setup_scripted_probe_host(&[("work", ProviderKind::Codex, true)]);
    let work = account_id("work");
    // Seed cached 90% remaining quota in saved state.
    host.app
        .update_state(|state| {
            state.status_for_mut(&work).windows = vec![QuotaWindow {
                window_name: "weekly".to_owned(),
                bucket: ModelBucket::default_bucket(),
                remaining: Some(RemainingPercent::try_from(90).expect("pct")),
                resets_at: Some(Utc::now() + TimeDelta::hours(24)),
                remaining_hundredths: None,
            }];
        })
        .expect("seed cache");

    // Request 1 succeeds and measures work.
    fs::write(host.dir.path().join("used-work"), "15").expect("write used");
    let mut req1 = automatic();
    req1.require_quota = true;
    let cwd = host.dir.path().to_path_buf();
    let q1 = host
        .app
        .prepare_measured_query(&req1, None, &cwd)
        .expect("q1");
    let r1 = q1.measure(&mut host.app.state).expect("r1");
    let router = toly_core::AccountRouter::new(host.app.config.default_policy).require_quota(true);
    let sel = host
        .app
        .select_from_measured(&q1, &r1, router, &std::sync::atomic::AtomicBool::new(false))
        .expect("r1 satisfies q1");
    assert_eq!(sel.account.id, work);

    // Request 2 (separate scope) cannot reuse r1 or cached state!
    let mut req2 = automatic();
    req2.require_quota = true;
    let q2 = host
        .app
        .prepare_measured_query(&req2, None, &cwd)
        .expect("q2");
    let stale_reuse =
        host.app
            .select_from_measured(&q2, &r1, router, &std::sync::atomic::AtomicBool::new(false));
    assert!(
        stale_reuse.is_err(),
        "readings from another request must not qualify for q2"
    );

    // Without fresh measurements for q2 (probe failure), cached quota in state must not qualify.
    fs::remove_file(host.dir.path().join("used-work")).expect("remove used");
    let err = host
        .app
        .run_agent(&req2, &mut Recorder::default(), &mut Vec::new())
        .expect_err("cached quota must not qualify when fresh probe fails");
    let msg = format!("{err:#}");
    assert!(
        msg.contains("work") || msg.contains("quota") || msg.contains("failed"),
        "{msg}"
    );

    // Paid-usage reserve in cached state must never allow paid fallback under require-quota.
    use_up(&mut host, "work");
    let paid_refused = host
        .app
        .run_agent(&req2, &mut Recorder::default(), &mut Vec::new())
        .expect_err("require-quota never falls back to paid usage");
    assert!(
        !paid_refused.to_string().contains("paid usage"),
        "{paid_refused:#}"
    );
}

#[test]
fn interrupt_even_after_success_prevents_selection() {
    let mut host = setup_scripted_probe_host(&[("work", ProviderKind::Codex, true)]);
    fs::write(host.dir.path().join("used-work"), "20").expect("write used");
    let mut req = automatic();
    req.require_quota = true;
    let cwd = host.dir.path().to_path_buf();
    let query = host
        .app
        .prepare_measured_query(&req, None, &cwd)
        .expect("query");
    // Probes succeed cleanly first!
    let readings = query.measure(&mut host.app.state).expect("probe succeeds");
    assert_eq!(readings.probed_accounts(), [account_id("work")]);

    // Cancel fires AFTER probes already succeeded, right before selection.
    let cancel = std::sync::atomic::AtomicBool::new(true);
    let router = toly_core::AccountRouter::new(host.app.config.default_policy).require_quota(true);
    let err = host
        .app
        .select_from_measured(&query, &readings, router, &cancel)
        .expect_err("interrupt even after success must prevent selection");
    assert!(err.to_string().contains("interrupt"), "{err:#}");
}

#[test]
fn model_and_chain_restrict_candidate_set() {
    let mut host = setup_scripted_probe_host(&[
        ("work", ProviderKind::Codex, true),
        ("off", ProviderKind::Codex, false),
        ("spare", ProviderKind::Claude, true),
    ]);
    fs::write(host.dir.path().join("used-work"), "10").expect("write used");
    fs::write(host.dir.path().join("used-spare"), "10").expect("write used");
    host.app.config.fallback_chains.insert(
        "only-codex".parse().expect("chain"),
        vec!["codex".parse().expect("target")],
    );
    host.app
        .config
        .save_atomic(&host.app.paths.config_file)
        .expect("save config");

    let cwd = host.dir.path().to_path_buf();
    let chain_req = RunRequest {
        provider: None,
        chain: Some("only-codex".parse().expect("chain")),
        require_quota: true,
        ..automatic()
    };
    let chain_query = host
        .app
        .prepare_measured_query(&chain_req, None, &cwd)
        .expect("chain query");
    let probed_ids: Vec<_> = chain_query
        .candidates()
        .iter()
        .map(|a| a.id.as_str())
        .collect();
    assert_eq!(probed_ids, ["work"]);

    // Model + explicit account also restricts candidate set strictly to matching candidates.
    let forced_req = RunRequest {
        account: Some(account_id("work")),
        provider: Some(ProviderKind::Codex),
        model: Some("o3".parse().expect("bucket")),
        require_quota: true,
        ..automatic()
    };
    let mut second_codex = AccountConfig::new(
        account_id("backup"),
        ProviderKind::Codex,
        "backup".parse().expect("label"),
    );
    second_codex.binary_override = host.app.config.accounts[0].binary_override.clone();
    host.app.config.upsert_account(second_codex);
    host.app
        .config
        .save_atomic(&host.app.paths.config_file)
        .expect("save config");

    let forced_query = host
        .app
        .prepare_measured_query(&forced_req, None, &cwd)
        .expect("forced query");
    let forced_ids: Vec<_> = forced_query
        .candidates()
        .iter()
        .map(|a| a.id.as_str())
        .collect();
    assert_eq!(
        forced_ids,
        ["work"],
        "must not probe unrelated backup codex account"
    );
}

#[test]
fn removed_account_never_probed_or_recreated() {
    let mut host = setup_scripted_probe_host(&[
        ("work", ProviderKind::Codex, true),
        ("removed", ProviderKind::Codex, true),
    ]);
    fs::write(host.dir.path().join("used-work"), "10").expect("write used");
    fs::write(host.dir.path().join("used-removed"), "5").expect("write used");
    let mut req = automatic();
    req.require_quota = true;
    let cwd = host.dir.path().to_path_buf();

    // Dashboard / caller prepared a query while `removed` was still present.
    let stale_query = host
        .app
        .prepare_measured_query(&req, None, &cwd)
        .expect("prepare query");
    assert_eq!(stale_query.candidates().len(), 2);

    // User removes `removed` from config.toml and deletes its profile directory before measure runs.
    let removed_profile = host.dir.path().join("profiles/codex/removed");
    let _ = fs::remove_dir_all(&removed_profile);
    let mut disk = AppConfig::load(&host.app.paths.config_file).expect("load config");
    disk.accounts.retain(|a| a.id.as_str() != "removed");
    disk.save_atomic(&host.app.paths.config_file)
        .expect("save updated config");

    let readings = stale_query
        .measure(&mut host.app.state)
        .expect("measure succeeds for remaining account");
    assert_eq!(readings.probed_accounts(), [account_id("work")]);
    assert!(
        !removed_profile.exists(),
        "removed account profile must never be recreated"
    );
    let logged = fs::read_to_string(host.dir.path().join("probes.log")).unwrap_or_default();
    assert!(!logged.contains("removed"), "{logged}");
}

#[test]
fn measured_selection_invariant_across_terminal_layouts() {
    let mut host = setup_scripted_probe_host(&[
        ("work", ProviderKind::Codex, true),
        ("spare", ProviderKind::Codex, true),
    ]);
    fs::write(host.dir.path().join("used-work"), "60").expect("write used");
    fs::write(host.dir.path().join("used-spare"), "15").expect("write used");
    host.app.config.default_policy = toly_core::SelectionPolicy::MostQuota;
    host.app
        .config
        .save_atomic(&host.app.paths.config_file)
        .expect("save config");

    let mut req = automatic();
    req.require_quota = true;
    req.policy = Some(toly_core::SelectionPolicy::MostQuota);
    let cwd = host.dir.path().to_path_buf();
    let query = host
        .app
        .prepare_measured_query(&req, None, &cwd)
        .expect("prepare query");
    let readings = query.measure(&mut host.app.state).expect("measure");
    let isolated_statuses = readings.statuses().to_vec();

    let mut rendered = Vec::new();
    for (width, no_color) in [(120_u16, true), (120, false), (200, true), (200, false)] {
        let cancel = std::sync::atomic::AtomicBool::new(false);
        let plan = host
            .app
            .plan_measured_run(&query, &readings, &cancel)
            .expect("plan measured");
        assert_eq!(plan.decision.selection.account.id, account_id("spare"));
        assert!(!plan.asks_for_paid_usage);

        let mut buf = Vec::new();
        plan.write_for_mode(
            &mut buf,
            &req,
            &isolated_statuses,
            crate::render::OutputMode::Terminal { width, no_color },
        )
        .expect("render");
        let text = String::from_utf8(buf).expect("utf8");
        assert!(text.starts_with("codex on spare"), "{text}");
        assert!(text.contains("Quota: 85%"), "{text}");
        assert!(text.contains("target: codex:default"), "{text}");
        rendered.push(text);
    }
    assert_eq!(rendered[0], rendered[1]);
    assert_eq!(rendered[2], rendered[3]);
}
