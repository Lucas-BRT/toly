//! Routing that measures quota first.

use std::fs;
use std::process::Output;

use crate::support::*;

/// Exit status of the fake agent that hits a rate limit.
#[cfg(unix)]
const RATE_LIMITED_EXIT_CODE: i32 = 7;

/// Codex stand-in whose behaviour is driven by files in the test directory.
///
/// `used-<account>` holds the used percentage reported by the quota server; without that file
/// the probe fails. `on-probe-<account>` is sourced before the quota server answers and
/// `on-launch-<account>` while the agent runs. Probes and agent launches are appended to
/// `probes.log` and `launches.log`.
#[cfg(unix)]
const SCRIPTED_QUOTA_CLI: &str = r#"#!/bin/bash
root='@ROOT@'
account="${CODEX_HOME##*/}"
if [[ "${1:-}" == app-server ]]; then
  echo "$account" >> "$root/probes.log"
  IFS= read -r _
  printf '%s\n' '{"id":1,"result":{}}'
  IFS= read -r _
  IFS= read -r _
  [[ -e "$root/on-probe-$account" ]] && . "$root/on-probe-$account"
  [[ -e "$root/used-$account" ]] || exit 2
  printf '{"id":2,"result":{"rateLimits":{"primary":{"usedPercent":%s,"resetsAt":4102444800}}}}\n' "$(< "$root/used-$account")"
elif [[ $# -eq 0 || "$1" == --* || "$1" == resume ]]; then
  echo "$account" >> "$root/launches.log"
  [[ -e "$root/on-launch-$account" ]] && . "$root/on-launch-$account"
  exit 0
else
  exit 1
fi
"#;

/// Codex accounts in decreasing order of remaining quota, so `first` is selected first.
/// `first` hits a rate limit as soon as it runs, unless a test changes that.
#[cfg(unix)]
struct QuotaFixture {
    env: TestEnv,
}

#[cfg(unix)]
impl QuotaFixture {
    /// Account ids paired with the used percentage their probes report at first.
    const ACCOUNTS: [(&'static str, u8); 3] = [("first", 10), ("second", 40), ("third", 70)];
    /// Used percentage of an exhausted account.
    const EXHAUSTED: u8 = 100;

    fn new(accounts: usize) -> Self {
        let env = TestEnv::new();
        let root = env.dir.path().display().to_string();
        let cli = env.write_mock_script("codex", &SCRIPTED_QUOTA_CLI.replace("@ROOT@", &root));
        let fixture = Self { env };
        for (id, used) in Self::ACCOUNTS.into_iter().take(accounts) {
            fixture
                .env
                .run_ok(&["add", "codex", id, "--no-login", "--binary", &cli]);
            fixture.set_used(id, used);
        }
        fixture.on_first_launch("");
        fixture
    }

    fn path(&self, name: &str) -> std::path::PathBuf {
        self.env.dir.path().join(name)
    }

    fn write(&self, name: &str, contents: &str) {
        fs::write(self.path(name), contents).expect("write fixture file");
    }

    fn set_used(&self, account: &str, used: u8) {
        self.write(&format!("used-{account}"), &used.to_string());
    }

    /// Runs `script` while `first` is working, right before it reports the rate limit.
    fn on_first_launch(&self, script: &str) {
        self.write(
            "on-launch-first",
            &format!(
                "{script}\necho 'Error 429: usage limit reached, try again in 45 minutes' >&2\nexit {RATE_LIMITED_EXIT_CODE}\n"
            ),
        );
    }

    fn lines(&self, name: &str) -> Vec<String> {
        fs::read_to_string(self.path(name))
            .unwrap_or_default()
            .lines()
            .map(str::to_owned)
            .collect()
    }

    fn launches(&self) -> Vec<String> {
        self.lines("launches.log")
    }

    fn probes_of(&self, account: &str) -> usize {
        self.lines("probes.log")
            .iter()
            .filter(|line| *line == account)
            .count()
    }

    fn run(&self) -> Output {
        self.env.run_cli(&["run", "codex", "--require-quota"])
    }
}

/// Sends `SIGINT` to `toly` from inside a probe that then answers successfully.
#[cfg(unix)]
const INTERRUPT_DURING_PROBE: &str = "kill -INT $PPID\nsleep 0.2";

#[cfg(unix)]
#[test]
fn strict_routing_probes_each_profile_and_skips_unknown_or_exhausted_quota() {
    let env = TestEnv::new();
    let mock_codex = env.write_mock_script(
        "codex-quota",
        r#"#!/bin/bash
set -eu
if [[ "${1:-}" == app-server ]]; then
  IFS= read -r initialize
  [[ "$initialize" == *'"method":"initialize"'* ]]
  printf '%s\n' '{"id":1,"result":{}}'
  IFS= read -r initialized
  [[ "$initialized" == *'"method":"initialized"'* ]]
  IFS= read -r quota
  [[ "$quota" == *'"method":"account/rateLimits/read"'* ]]
  case "$CODEX_HOME" in
    */codex-full) used=100 ;;
    */codex-available) used=27 ;;
    *) exit 2 ;;
  esac
  printf '{"id":2,"result":{"rateLimits":{"primary":{"usedPercent":%s,"resetsAt":4102444800}}}}\n' "$used"
else
  printf 'ran %s\n' "${CODEX_HOME##*/}"
fi
"#,
    );
    let mock_claude =
        env.write_mock_script("claude-auth", "#!/bin/sh\nprintf '{\"loggedIn\":true}\n'\n");
    for (id, provider, priority, binary) in [
        ("codex-full", "codex", "10", &mock_codex),
        ("codex-available", "codex", "20", &mock_codex),
        ("claude-unknown", "claude", "1", &mock_claude),
    ] {
        env.run_ok(&[
            "add",
            provider,
            id,
            "--no-login",
            "--priority",
            priority,
            "--binary",
            binary,
        ]);
    }
    let config = env.dir.path().join("config/toly/config.toml");
    let contents = fs::read_to_string(&config).expect("read config");
    fs::write(
        &config,
        contents.replace(
            "[fallback_chains]",
            "[fallback_chains]\nauto = [\"claude\", \"codex\"]",
        ),
    )
    .expect("configure chain");

    let launch = env.run_ok(&["run", "--chain", "auto", "--require-quota"]);
    assert!(launch.contains("ran codex-available"));
    let automatic = env.run_ok(&["auto", "run"]);
    assert!(automatic.contains("ran codex-available"));
    fs::write(&config, contents).expect("remove configured chain");
    let automatic = env.run_ok(&["auto", "run"]);
    assert!(automatic.contains("ran codex-available"));
    fs::write(
        &config,
        fs::read_to_string(&config).expect("config").replace(
            "[fallback_chains]",
            "[fallback_chains]\nauto = [\"claude\", \"codex\"]",
        ),
    )
    .expect("restore chain");
    let status = env.run_ok(&["ls"]);
    assert!(status.contains("default:73%"));
    assert!(status.contains("EXHAUSTED"));

    let preview = env.run_ok(&["run", "--chain", "auto", "--require-quota", "--dry-run"]);
    assert!(preview.contains("account: codex-available"));
}

#[cfg(unix)]
#[test]
fn opencode_strict_routing_uses_the_catalog_and_passes_the_measured_model() {
    let env = TestEnv::new();
    let mock_opencode = env.write_mock_script(
        "opencode-catalog",
        r#"#!/bin/sh
case "$1" in
  auth) printf '%s\n' '[{"id":"github-copilot","connections":[{"id":"linked"}]},{"id":"google","connections":[{"id":"unknown"}]}]' ;;
  models) printf '%s\n' 'github-copilot/gpt-test' 'google/gemini-test' ;;
  *) printf '%s\n' "$*" ;;
esac
"#,
    );
    let mock_copilot = env.write_mock_script(
        "copilot-quota",
        r#"#!/bin/bash
IFS= read -r header
IFS= read -r empty
length="${header#Content-Length: }"
IFS= read -r -N "${length//$'\r'/}" request
[[ "$request" == *'account.getQuota'* ]] || exit 2
response='{"jsonrpc":"2.0","id":2,"result":{"quotaSnapshots":{"premium_interactions":{"entitlementRequests":300,"usedRequests":174,"remainingPercentage":42,"resetDate":"2099-01-01T00:00:00Z"}}}}'
printf 'Content-Length: %s\r\n\r\n%s' "${#response}" "$response"
"#,
    );
    env.run_ok(&[
        "add",
        "opencode",
        "open",
        "--no-login",
        "--binary",
        &mock_opencode,
    ]);
    env.run_ok(&[
        "add",
        "copilot",
        "copilot",
        "--no-login",
        "--binary",
        &mock_copilot,
    ]);
    let config = env.dir.path().join("config/toly/config.toml");
    let contents = fs::read_to_string(&config).expect("read config");
    let contents = contents.replace(
        "provider = \"opencode\"",
        "provider = \"opencode\"\nopencode_copilot_account = \"copilot\"",
    );
    fs::write(config, contents).expect("link matching Copilot profile");

    let launch = env.run_ok(&["run", "opencode", "--require-quota"]);
    assert!(launch.contains("--model github-copilot/gpt-test"));
    let models = env.run_ok(&["ls", "opencode", "--list-models"]);
    assert!(models.contains("github-copilot/gpt-test 42% github-copilot"));
    assert!(models.contains("google/gemini-test unknown google"));
    let quota = "Copilot premium requests: 174 of 300 used";
    let linked = env.run_ok(&["ls", "opencode"]);
    assert!(linked.contains(quota), "{linked}");
    env.run_ok(&["probe", "copilot"]);
    let direct = env.run_ok(&["ls", "copilot"]);
    assert!(direct.contains(quota), "{direct}");
    let unavailable = env.run_cli(&[
        "run",
        "opencode",
        "--require-quota",
        "--model",
        "google/gemini-test",
        "--dry-run",
    ]);
    assert!(!unavailable.status.success());
}

#[cfg(unix)]
#[test]
fn interrupt_during_the_first_quota_refresh_launches_no_agent() {
    let fixture = QuotaFixture::new(2);
    fixture.write("on-probe-second", INTERRUPT_DURING_PROBE);

    let output = fixture.run();

    assert_eq!(output.status.code(), Some(SIGINT_EXIT_CODE), "{output:?}");
    assert_eq!(fixture.launches(), Vec::<String>::new());
}

#[cfg(unix)]
#[test]
fn resuming_on_a_disabled_account_requires_a_new_measurement() {
    let fixture = QuotaFixture::new(1);
    fixture.write("on-launch-first", "");
    let resume = ["run", "codex", "--require-quota", "--", "resume", "--last"];
    assert!(fixture.run().status.success());
    fixture.env.run_ok(&["disable", "first"]);

    fixture.env.run_ok(&resume);
    assert_eq!(fixture.probes_of("first"), 2);

    fixture.set_used("first", QuotaFixture::EXHAUSTED);
    let output = fixture.env.run_cli(&resume);

    assert!(!output.status.success(), "{output:?}");
    assert_eq!(fixture.launches(), ["first", "first"]);
}

#[cfg(unix)]
#[test]
fn quota_is_not_probed_without_require_quota_or_for_a_dry_run() {
    let fixture = QuotaFixture::new(2);
    // Accounts without a recorded reading are routable only without `--require-quota`.
    let output = fixture.env.run_cli(&["run", "codex"]);
    assert_eq!(
        output.status.code(),
        Some(RATE_LIMITED_EXIT_CODE),
        "{output:?}"
    );
    assert_eq!(fixture.launches(), ["first"]);
    let dry_run = fixture
        .env
        .run_cli(&["run", "codex", "--require-quota", "--dry-run"]);
    assert!(!dry_run.status.success(), "{dry_run:?}");
    assert_eq!(fixture.lines("probes.log"), Vec::<String>::new());
}

#[cfg(unix)]
#[test]
fn auto_run_refreshes_quota_once() {
    let fixture = QuotaFixture::new(2);

    let output = fixture.env.run_cli(&["auto", "run"]);

    assert_eq!(output.status.code(), Some(RATE_LIMITED_EXIT_CODE));
    assert_eq!(fixture.launches(), ["first"]);
    for account in ["first", "second"] {
        assert_eq!(fixture.probes_of(account), 1, "{account}");
    }
}

#[cfg(unix)]
#[test]
fn required_quota_passes_agy_the_model_of_the_measured_family() {
    let env = TestEnv::new();
    let root = env.dir.path().display().to_string();
    let cli = env.write_mock_script(
        "agy.sh",
        &format!(
            "#!/bin/sh\ncase \"$*\" in\n  *usage*) printf '%s Models\\tWeekly Limit Remaining\\t43%%\\n' \"$(cat '{root}/family')\" ;;\n  *) echo \"agent $*\" ;;\nesac\n"
        ),
    );
    env.run_ok(&["add", "agy", "work", "--no-login", "--binary", &cli]);

    for (family, model) in [
        ("Gemini", "gemini-4-carbon-medium"),
        ("Claude", "claude-sonnet-5-5-medium"),
    ] {
        fs::write(env.dir.path().join("family"), family).expect("set family");

        let launched = env.run_ok(&["run", "agy", "--require-quota", "--", "-p", "hi"]);

        assert!(
            launched.contains(&format!("agent --model {model} -p hi\n")),
            "{launched}"
        );
        let conflict = env.run_cli(&["run", "agy", "--require-quota", "--", "-m", "other"]);
        assert!(!conflict.status.success(), "{conflict:?}");
        assert!(
            String::from_utf8_lossy(&conflict.stderr).contains("an explicit agent model conflicts"),
            "{conflict:?}"
        );
    }
}

#[cfg(unix)]
#[test]
fn require_quota_dry_run_tty_reads_cached_quota_and_never_probes() {
    use portable_pty::{CommandBuilder, PtySize, native_pty_system};
    use std::io::Read;

    let fixture = QuotaFixture::new(2);
    // Record initial quota without hitting --dry-run first.
    let probe = fixture.env.run_cli(&["probe"]);
    assert!(probe.status.success(), "{probe:?}");
    let probes_before = fixture.lines("probes.log").len();

    for (cols, rows) in [(80_u16, 24_u16), (120, 40), (200, 55)] {
        let pair = match native_pty_system().openpty(PtySize {
            rows,
            cols,
            pixel_width: 0,
            pixel_height: 0,
        }) {
            Ok(pair) => pair,
            Err(err) if err.to_string().contains("Permission denied") => return,
            Err(err) => panic!("openpty failed: {err}"),
        };
        let mut cmd = CommandBuilder::new(env!("CARGO_BIN_EXE_toly"));
        cmd.args(["run", "codex", "--require-quota", "--dry-run"]);
        cmd.cwd(fixture.env.dir.path());
        cmd.env("PATH", "/usr/bin:/bin");
        cmd.env("HOME", fixture.env.dir.path().join("home"));
        cmd.env("XDG_CONFIG_HOME", fixture.env.dir.path().join("config"));
        cmd.env("XDG_STATE_HOME", fixture.env.dir.path().join("state"));
        cmd.env("XDG_DATA_HOME", fixture.env.dir.path().join("data"));
        cmd.env("TOLY_NO_UPDATE_CHECK", "1");
        cmd.env("NO_COLOR", "1");
        cmd.env("TERM", "xterm-256color");
        cmd.env("LANG", "C.UTF-8");
        for var in [
            "TOLY_HOST_HOME",
            "TOLY_HOST_CONFIG_FILE",
            "TOLY_HOST_STATE_FILE",
            "TOLY_HOST_TELEMETRY_FILE",
            "TOLY_HOST_PROFILES_DIR",
        ] {
            cmd.env_remove(var);
        }

        let mut reader = pair.master.try_clone_reader().expect("pty reader");
        let mut child = pair.slave.spawn_command(cmd).expect("spawn toly");
        drop(pair.slave);
        let mut raw = Vec::new();
        let mut buf = [0u8; 4096];
        while let Ok(n) = reader.read(&mut buf) {
            if n == 0 {
                break;
            }
            raw.extend_from_slice(&buf[..n]);
        }
        let status = child.wait().expect("wait toly");
        assert_eq!(status.exit_code(), 0, "cols={cols} rows={rows}");
        let output = String::from_utf8_lossy(&raw).replace("\r\n", "\n");
        assert!(!output.contains('\x1b'), "cols={cols}: {output}");
        assert!(output.starts_with("codex on first\n"), "{output}");
        assert!(output.contains("90%"), "{output}");
        assert!(output.contains("dry-run never probes"), "{output}");
    }

    assert_eq!(fixture.lines("probes.log").len(), probes_before);
}
