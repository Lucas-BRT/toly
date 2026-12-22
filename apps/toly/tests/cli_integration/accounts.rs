//! Adding, listing and removing accounts.

use std::fs;

use crate::support::*;

/// Fake CLI keeping its login under `HOME`: stores `LOGIN_AS` when set, else prints it.
#[cfg(unix)]
const HOME_LOGIN_CLI: &str = "#!/bin/sh\n\
if [ -n \"$LOGIN_AS\" ]; then mkdir -p \"$HOME/.fakecli\" && echo \"$LOGIN_AS\" > \"$HOME/.fakecli/token\"\n\
else cat \"$HOME/.fakecli/token\" 2>/dev/null || echo none; fi\n";

#[cfg(unix)]
#[test]
fn import_leaves_a_login_saved_in_a_kept_profile_unless_told_to_replace_it() {
    let env = TestEnv::new();
    env.write_mock_script("claude", "#!/bin/sh\nexit 0\n");
    let host = env.dir.path().join("home/.claude/.credentials.json");
    fs::create_dir_all(host.parent().expect("parent")).expect("host dir");
    fs::write(&host, "host-login").expect("host login");
    let import = |extra: &[&str]| {
        let path = format!("{}:/usr/bin:/bin", env.dir.path().display());
        let output = env
            .command()
            .env("PATH", path)
            .args(["import", "--provider", "claude"])
            .args(extra)
            .output()
            .expect("spawn toly");
        assert!(output.status.success(), "{output:?}");
        String::from_utf8(output.stdout).expect("utf8")
    };
    let saved = env
        .dir
        .path()
        .join("data/toly/profiles/claude/claude-host/.credentials.json");
    let login = || fs::read_to_string(&saved).expect("saved login");

    import(&[]);
    fs::write(&saved, "profile-login").expect("own login");
    // A registered account is only copied over when asked to refresh it.
    import(&[]);
    assert_eq!(login(), "profile-login");
    env.run_ok(&["rm", "claude-host"]);

    for extra in [&[][..], &["--dry-run"], &["--refresh"], &["--move-auth"]] {
        let printed = import(extra);
        assert!(
            printed.contains("Skipping 'claude-host'") && printed.contains("--replace-login"),
            "{extra:?}: {printed}"
        );
        assert_eq!(login(), "profile-login", "{extra:?}");
        assert_eq!(fs::read_to_string(&host).expect("host"), "host-login");
    }
    assert!(!env.run_ok(&["ls"]).contains("claude-host"));

    import(&["--replace-login"]);
    assert_eq!(login(), "host-login");
    env.run_ok(&["rm", "claude-host"]);
    import(&["--replace-login"]);
    assert!(env.run_ok(&["ls"]).contains("claude-host"));
}

#[cfg(unix)]
#[test]
fn a_registered_account_is_refreshed_over_its_saved_login() {
    let env = TestEnv::new();
    env.write_mock_script("claude", "#!/bin/sh\nexit 0\n");
    let host = env.dir.path().join("home/.claude/.credentials.json");
    fs::create_dir_all(host.parent().expect("parent")).expect("host dir");
    fs::write(&host, "host-login").expect("host login");
    let path = format!("{}:/usr/bin:/bin", env.dir.path().display());
    let import = |extra: &[&str]| {
        let output = env
            .command()
            .env("PATH", &path)
            .args(["import", "--provider", "claude"])
            .args(extra)
            .output()
            .expect("spawn toly");
        assert!(output.status.success(), "{output:?}");
    };
    import(&[]);
    fs::write(&host, "newer-host-login").expect("newer");

    import(&["--refresh"]);

    let saved = env
        .dir
        .path()
        .join("data/toly/profiles/claude/claude-host/.credentials.json");
    assert_eq!(
        fs::read_to_string(saved).expect("saved"),
        "newer-host-login"
    );
}

/// A fake `agy` whose login screen is left with a `Ctrl-C` that the terminal also sends
/// to `toly`, then ends as `leaving` says. Its usage query runs `usage`.
#[cfg(unix)]
fn agy_left_by_interrupting(env: &TestEnv, usage: &str, leaving: &str) {
    let script = env.write_mock_script(
        "agy-stub",
        &format!(
            "#!/bin/sh\ncase \"$*\" in\n*usage*) {usage};;\n\
             *) kill -INT $PPID; {leaving};;\nesac\n"
        ),
    );
    env.run_ok(&["add", "agy", "solo", "--no-login", "--binary", &script]);
}

/// The two ways the login screen can end after the press: with the status a shell gives
/// an interrupted command, or ended by the signal itself.
#[cfg(unix)]
const LEAVING_WAYS: [&str; 2] = ["exit 130", "kill -INT $$; sleep 1"];

#[cfg(unix)]
#[test]
fn leaving_the_login_with_a_signal_still_reads_the_quota() {
    for leaving in LEAVING_WAYS {
        let env = TestEnv::new();
        agy_left_by_interrupting(
            &env,
            "printf 'Gemini Models\\tWeekly Limit Remaining\\t90%%\\t2030-12-03T11:01:24Z\\n'",
            leaving,
        );

        let login = env.run_cli(&["login", "solo"]);

        assert!(login.status.success(), "{leaving}: {login:?}");
        let table = env.run_ok(&["ls"]);
        assert!(table.contains("gemini:90%"), "{leaving}: {table}");
    }
}

#[cfg(unix)]
#[test]
fn leaving_the_login_signed_out_still_ends_as_interrupted() {
    for leaving in LEAVING_WAYS {
        let env = TestEnv::new();
        agy_left_by_interrupting(&env, "echo 'not signed in' >&2; exit 1", leaving);

        let login = env.run_cli(&["login", "solo"]);

        assert_eq!(
            login.status.code(),
            Some(SIGINT_EXIT_CODE),
            "{leaving}: {login:?}"
        );
    }
}

#[test]
fn account_lifecycle_and_aligned_status_table() {
    let env = TestEnv::new();

    let added = env.run_ok(&[
        "add",
        "agy",
        "agy-student",
        "--no-login",
        "--label",
        "Student Plan",
        "--priority",
        "10",
    ]);
    assert!(added.contains("Added account 'agy-student' (agy)"));

    let env_out = env.run_ok(&["where", "--account", "agy-student"]);
    assert!(env_out.contains("env: HOME="));
    assert!(env_out.contains("env: XDG_CONFIG_HOME="));

    let status_out = env.run_ok(&["ls"]);
    assert!(status_out.contains("agy-student        agy        10"));
    assert!(status_out.contains("READY"));

    let removed = env.run_ok(&["rm", "agy-student"]);
    assert!(removed.contains("Removed account 'agy-student'"));
}

#[test]
fn filtered_empty_status_names_the_requested_provider() {
    let env = TestEnv::new();
    env.run_ok(&["add", "agy", "work", "--no-login"]);
    let output = env.run_ok(&["ls", "codex"]);
    assert!(output.contains("No accounts configured for codex"));
    assert!(output.contains("toly add codex"));
}

#[test]
fn concurrent_account_registrations_do_not_lose_updates() {
    let env = TestEnv::new();
    let children: Vec<_> = (0..8)
        .map(|index| {
            env.command()
                .args(["add", "codex", &format!("worker-{index}"), "--no-login"])
                .stdout(std::process::Stdio::null())
                .spawn()
                .expect("start registration")
        })
        .collect();
    for mut child in children {
        assert!(child.wait().expect("wait for registration").success());
    }
    let status = env.run_ok(&["ls"]);
    for index in 0..8 {
        assert!(status.contains(&format!("worker-{index}")));
    }
}

#[test]
fn bare_command_lists_accounts_and_json_is_machine_readable() {
    let env = TestEnv::new();
    env.run_ok(&["add", "claude", "--no-login"]);
    env.run_ok(&["add", "claude", "--no-login"]);

    let bare = env.run_ok(&[]);
    assert!(bare.contains("claude-2"));

    let json = env.run_ok(&["ls", "--json"]);
    let parsed: serde_json::Value = serde_json::from_str(&json).expect("valid json");
    assert_eq!(parsed["accounts"].as_array().map(Vec::len), Some(2));
}

#[cfg(unix)]
#[test]
fn cached_window_past_its_reset_is_shown_as_reset_and_routable() {
    let env = TestEnv::new();
    let script = env.write_mock_script(
        "mock-agy-old.sh",
        "#!/usr/bin/env bash\ncat <<'EOF'\nQuota:\nGemini Models          Five Hour Limit Remaining  0%  2000-01-01 00:00 -03\nEOF\n",
    );
    env.run_ok(&["add", "agy", "old", "--binary", &script, "--no-login"]);
    env.run_ok(&["probe"]);

    let table = env.run_ok(&["ls"]);
    assert!(table.contains("gemini:reset"), "{table}");
    assert!(table.is_ascii(), "{table}");
    assert!(table.contains("READY"));
    assert!(!table.contains("EXHAUSTED"));

    let json = env.run_ok(&["ls", "--json"]);
    let parsed: serde_json::Value = serde_json::from_str(&json).expect("json");
    assert_eq!(parsed["quota"][0]["state"], "reset");

    let routed = env.run_ok(&["where", "agy", "--model", "gemini"]);
    assert!(routed.contains("account: old"));
}

#[test]
fn add_clears_stale_auth_artifacts_for_every_provider() {
    let env = TestEnv::new();
    let profiles = env.dir.path().join("data/toly/profiles");

    let stale_cases = [
        (
            "agy",
            "agy-reused",
            "home/.local/share/keyrings/login.keyring",
            "home/.gemini/antigravity-cli/settings.json",
        ),
        (
            "claude",
            "claude-reused",
            ".credentials.json",
            "settings.json",
        ),
        ("codex", "codex-reused", "auth.json", "config.toml"),
        ("copilot", "copilot-reused", "hosts.json", "mcp-config.json"),
        (
            "opencode",
            "opencode-reused",
            "home/.local/share/opencode/auth.json",
            "home/.config/opencode/opencode.json",
        ),
    ];

    for (provider, id, auth_rel, keep_rel) in stale_cases {
        let root = profiles.join(provider).join(id);
        let auth_path = root.join(auth_rel);
        let keep_path = root.join(keep_rel);
        fs::create_dir_all(auth_path.parent().unwrap()).unwrap();
        fs::create_dir_all(keep_path.parent().unwrap()).unwrap();
        fs::write(&auth_path, "stale-secret").unwrap();
        fs::write(&keep_path, "keep-me").unwrap();

        let refused = env.run_cli(&["add", provider, id, "--no-login"]);
        let error = String::from_utf8_lossy(&refused.stderr);
        assert!(!refused.status.success(), "{refused:?}");
        assert!(error.contains("--replace-login"), "{error}");
        assert_eq!(fs::read_to_string(&auth_path).unwrap(), "stale-secret");

        env.run_ok(&["add", provider, id, "--no-login", "--replace-login"]);

        assert!(
            !auth_path.exists(),
            "{provider} auth file {auth_rel} should be cleared by `toly add`"
        );
        assert!(
            keep_path.is_file(),
            "{provider} non-auth file {keep_rel} should be preserved"
        );
    }
}

#[test]
fn rm_purge_deletes_profile_and_doctor_warns_on_orphans() {
    let env = TestEnv::new();
    let mock = env.write_mock_script("mock-claude.sh", "#!/bin/sh\nexit 0\n");

    env.run_ok(&["add", "claude", "keep-me", "--no-login", "--binary", &mock]);
    env.run_ok(&["add", "claude", "purge-me", "--no-login", "--binary", &mock]);
    env.run_ok(&["add", "claude", "active", "--no-login", "--binary", &mock]);

    let kept_profile = env.dir.path().join("data/toly/profiles/claude/keep-me");
    let purged_profile = env.dir.path().join("data/toly/profiles/claude/purge-me");
    assert!(kept_profile.is_dir());
    assert!(purged_profile.is_dir());

    let rm_keep = env.run_ok(&["rm", "keep-me"]);
    assert!(rm_keep.contains("pass --purge to delete"), "{rm_keep}");
    assert!(kept_profile.is_dir());

    let rm_purge = env.run_ok(&["rm", "purge-me", "--purge"]);
    assert!(rm_purge.contains("deleted"), "{rm_purge}");
    assert!(!purged_profile.exists());

    let doctor = env.run_ok(&["doctor"]);
    assert!(doctor.contains("orphaned profile directory"), "{doctor}");
    assert!(doctor.contains("keep-me"), "{doctor}");
    assert!(!doctor.contains("purge-me"), "{doctor}");
}

/// #200: a profile file shadowing agy's shared `mcp_config.json` is linked, and doctor
/// names the backup it leaves.
#[cfg(unix)]
#[test]
fn run_links_shadowed_agy_mcp_config_and_doctor_names_the_backup() {
    let env = TestEnv::new();
    let host = env.dir.path().join("home/.gemini/config/mcp_config.json");
    fs::create_dir_all(host.parent().unwrap()).unwrap();
    fs::write(&host, r#"{"mcpServers":{"host":{}}}"#).unwrap();
    let mock = env.write_mock_script("mock-agy.sh", "#!/bin/sh\nexit 0\n");
    env.run_ok(&["add", "agy", "agy-main", "--no-login", "--binary", &mock]);
    let own = env
        .dir
        .path()
        .join("data/toly/profiles/agy/agy-main/home/.gemini/config/mcp_config.json");
    let _ = fs::remove_file(&own);
    fs::create_dir_all(own.parent().unwrap()).unwrap();
    fs::write(&own, r#"{"mcpServers":{"stale":{}}}"#).unwrap();

    env.run_ok(&["run", "agy-main"]);

    assert_eq!(fs::read_link(&own).unwrap(), host);
    let doctor = env.run_ok(&["doctor"]);
    assert!(
        doctor.contains("moved an existing entry aside")
            && doctor.contains("mcp_config.json.toly-backup"),
        "{doctor}"
    );
}

#[test]
fn ls_accepts_legacy_locked_probe_error_from_older_state_json() {
    let env = TestEnv::new();
    env.run_ok(&["add", "agy", "agy-locked", "--no-login"]);

    let state_dir = env.dir.path().join("state/toly");
    fs::create_dir_all(&state_dir).unwrap();
    fs::write(
        state_dir.join("state.json"),
        r#"{
  "statuses": [
    {
      "account_id": "agy-locked",
      "last_probed_at": null,
      "windows": [],
      "cooldowns": [],
      "last_probe_error": {
        "kind": "locked",
        "message": "legacy locked keyring entry"
      }
    }
  ]
}"#,
    )
    .unwrap();

    let table = env.run_ok(&["ls"]);
    assert!(table.contains("ERROR"), "{table}");
    assert!(table.contains("toly probe agy-locked"), "{table}");
}

#[cfg(unix)]
#[test]
fn rm_is_refused_while_an_agent_session_is_running() {
    let env = TestEnv::new();
    let started = env.dir.path().join("started");
    let release = env.dir.path().join("release");
    // The loop is bounded so a failing test cannot leave the agent running forever.
    let agent = env.write_mock_script(
        "agent.sh",
        &format!(
            "#!/bin/sh\n: > '{}'\ni=0\nwhile [ ! -e '{}' ] && [ $i -lt 1500 ]; do sleep 0.01; i=$((i+1)); done\n",
            started.display(),
            release.display()
        ),
    );
    env.run_ok(&["add", "codex", "work", "--no-login", "--binary", &agent]);
    let profile = env.dir.path().join("data/toly/profiles/codex/work");

    let mut run = env
        .command()
        .args(["run", "--account", "work"])
        .spawn()
        .expect("spawn run");
    wait_until("the agent to start", || started.exists());

    for args in [&["rm", "work"][..], &["rm", "work", "--purge"]] {
        let output = env.run_cli(args);
        assert!(!output.status.success(), "{args:?}: {output:?}");
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(
            stderr.contains(&format!(
                "account 'work' has 1 active session(s) (toly PID {})",
                run.id()
            )),
            "{stderr}"
        );
        assert!(profile.is_dir());
        assert!(env.run_ok(&["ls"]).contains("work"));
    }

    fs::write(&release, "").expect("release agent");
    assert!(run.wait().expect("wait for run").success());
    env.run_ok(&["rm", "work", "--purge"]);
    assert!(!profile.exists());
}

#[cfg(target_os = "linux")]
#[test]
fn rm_ignores_dead_and_pid_recycled_sessions() {
    /// A PID above the Linux `PID_MAX_LIMIT`, so never alive.
    const DEAD_PID: u32 = 4_999_999;
    /// A start time that cannot match the live test process.
    const OTHER_START_TICKS: u64 = 1;
    let env = TestEnv::new();
    env.run_ok(&["add", "codex", "work", "--no-login"]);
    let recycled = std::process::id();
    let state = serde_json::json!({
        "statuses": [{
            "account_id": "work",
            "last_probed_at": null,
            "active_sessions": 2,
            "session_pids": [DEAD_PID, recycled],
            "session_start_ticks": { recycled.to_string(): OTHER_START_TICKS },
        }]
    });
    let state_path = env.dir.path().join("state/toly/state.json");
    fs::create_dir_all(state_path.parent().expect("state dir")).expect("create state dir");
    fs::write(&state_path, state.to_string()).expect("write state");

    env.run_ok(&["rm", "work", "--purge"]);

    assert!(
        !fs::read_to_string(state_path)
            .expect("state")
            .contains("work")
    );
}

#[test]
fn add_records_the_connection_and_later_commands_keep_it() {
    let env = TestEnv::new();
    for id in ["first", "second", "third"] {
        env.run_ok(&["add", "codex", id, "--no-login"]);
    }
    let config = env.dir.path().join("config/toly/config.toml");
    let record = |id: &str| {
        let raw = fs::read_to_string(&config).expect("read config");
        let section = raw
            .split("[[accounts]]")
            .find(|section| section.contains(&format!("id = \"{id}\"")))
            .unwrap_or_else(|| panic!("no account {id}: {raw}"))
            .to_owned();
        section
            .lines()
            .filter(|line| line.starts_with("connected_at = ") || line.starts_with("shade = "))
            .map(str::to_owned)
            .collect::<Vec<_>>()
    };
    let third = record("third");
    assert_eq!(third.len(), 2, "{third:?}");
    // `second` and `third` are companions of `first`, so they wear different shades.
    assert_eq!(record("second")[1], "shade = 0");
    assert_eq!(third[1], "shade = 1");

    env.run_ok(&["edit", "third", "--priority", "1"]);
    env.run_ok(&["disable", "third"]);
    env.run_ok(&["rm", "second"]);

    assert_eq!(record("third"), third);
}

#[cfg(unix)]
#[test]
fn share_flag_links_declared_paths_only_where_home_is_replaced() {
    let env = TestEnv::new();
    let cli = env.write_mock_script("fakecli", HOME_LOGIN_CLI);
    fs::create_dir_all(env.dir.path().join("home/.fakecli")).expect("mkdir");
    fs::write(env.dir.path().join("home/.fakecli/token"), "host\n").expect("host login");

    env.run_ok(&[
        "add",
        "agy",
        "shared",
        "--isolate-tools",
        "--no-login",
        "--binary",
        &cli,
        "--share",
        ".fakecli",
    ]);
    assert!(env.run_ok(&["run", "shared"]).contains("host"));

    let native = env.run_cli(&["add", "claude", "c", "--no-login", "--share", ".x"]);
    assert!(!native.status.success());
    let exposing = env.run_cli(&[
        "add",
        "opencode",
        "o",
        "--no-login",
        "--share",
        ".local/share",
    ]);
    assert!(!exposing.status.success());
    let error = String::from_utf8_lossy(&exposing.stderr);
    assert!(error.contains("would expose a login"), "{error}");
    assert!(!env.run_ok(&["ls"]).contains("opencode"));
}

#[test]
fn new_accounts_persist_allowlist_sharing_and_old_entries_stay_unchanged() {
    let env = TestEnv::new();
    let config_dir = env.dir.path().join("config/toly");
    fs::create_dir_all(&config_dir).expect("mkdir");
    fs::write(
        config_dir.join("config.toml"),
        "[[accounts]]\nid = \"old\"\nprovider = \"codex\"\nlabel = \"Old\"\n",
    )
    .expect("old config");

    env.run_ok(&["add", "claude", "fresh", "--no-login"]);

    let saved = fs::read_to_string(config_dir.join("config.toml")).expect("saved");
    let accounts: Vec<&str> = saved.split("[[accounts]]").skip(1).collect();
    let entry = |id: &str| {
        *accounts
            .iter()
            .find(|entry| entry.contains(&format!("id = \"{id}\"")))
            .expect("entry")
    };
    assert!(!entry("old").contains("sharing"), "{saved}");
    assert!(entry("old").contains("mirror_home = true"), "{saved}");
    assert!(
        entry("fresh").contains("sharing = \"allowlist\""),
        "{saved}"
    );
    assert!(entry("fresh").contains("mirror_home = false"), "{saved}");

    let report = env.run_cli(&["doctor"]);
    let report = String::from_utf8_lossy(&report.stdout);
    let warned: Vec<&str> = report
        .lines()
        .filter(|line| line.contains("created without `sharing"))
        .collect();
    assert_eq!(warned.len(), 1, "{report}");
    assert!(warned[0].contains(" old "), "{report}");
}

#[cfg(unix)]
#[test]
fn rm_purge_is_retryable_after_delete_failure_and_preserves_live_session_guard() {
    use std::os::unix::fs::PermissionsExt;

    let env = TestEnv::new();
    let started = env.dir.path().join("started");
    let release = env.dir.path().join("release");
    let agent = env.write_mock_script(
        "agent.sh",
        &format!(
            "#!/bin/sh\n: > '{}'\ni=0\nwhile [ ! -e '{}' ] && [ $i -lt 1500 ]; do sleep 0.01; i=$((i+1)); done\n",
            started.display(),
            release.display()
        ),
    );
    env.run_ok(&["add", "codex", "work", "--no-login", "--binary", &agent]);

    let profile = env.dir.path().join("data/toly/profiles/codex/work");
    let locked_dir = profile.join("locked-subdir");
    fs::create_dir_all(&locked_dir).expect("mkdir locked-subdir");
    fs::write(locked_dir.join("keep"), "data").expect("write locked file");
    fs::set_permissions(&locked_dir, fs::Permissions::from_mode(0o500)).expect("chmod 500");

    // 1. Failing profile deletion leaves account registered so `rm --purge` stays retryable.
    let first_attempt = env.run_cli(&["rm", "work", "--purge"]);
    if first_attempt.status.success() {
        // Running with elevated privileges (e.g. CAP_DAC_OVERRIDE) bypasses chmod 0500.
        return;
    }
    let err = String::from_utf8_lossy(&first_attempt.stderr);
    assert!(err.contains("failed to delete profile directory"), "{err}");
    assert!(env.run_ok(&["ls"]).contains("work"));
    assert!(profile.is_dir());

    // 2. While a live session is active on that still-registered account, retry is refused.
    let mut run = env
        .command()
        .args(["run", "--account", "work"])
        .spawn()
        .expect("spawn run");
    wait_until("the agent to start", || started.exists());

    fs::set_permissions(&locked_dir, fs::Permissions::from_mode(0o700)).expect("chmod 700");
    let guarded = env.run_cli(&["rm", "work", "--purge"]);
    assert!(!guarded.status.success(), "{guarded:?}");
    let guarded_err = String::from_utf8_lossy(&guarded.stderr);
    assert!(
        guarded_err.contains(&format!(
            "account 'work' has 1 active session(s) (toly PID {})",
            run.id()
        )),
        "{guarded_err}"
    );
    assert!(profile.is_dir());

    // 3. Once the live session exits, retrying `rm --purge` completes cleanly.
    fs::write(&release, "").expect("release agent");
    assert!(run.wait().expect("wait for run").success());
    let retried = env.run_ok(&["rm", "work", "--purge"]);
    assert!(retried.contains("deleted"), "{retried}");
    assert!(!profile.exists());
    assert!(!env.run_ok(&["ls"]).contains("work"));
}

#[test]
fn doctor_is_usable_on_corrupted_state_while_rm_purge_stays_guarded() {
    let env = TestEnv::new();
    let mock = env.write_mock_script("mock-claude.sh", "#!/bin/sh\nexit 0\n");
    env.run_ok(&["add", "claude", "work", "--no-login", "--binary", &mock]);

    let state_dir = env.dir.path().join("state/toly");
    fs::create_dir_all(&state_dir).expect("state dir");
    fs::write(state_dir.join("state.json"), "{corrupted-json").expect("corrupt state");
    fs::write(state_dir.join("telemetry.db"), "not a database, just text")
        .expect("corrupt telemetry");

    // `doctor` must still run account checks and report both corrupted files cleanly.
    let doctor = env.run_cli(&["doctor"]);
    assert!(!doctor.status.success(), "{doctor:?}");
    let stdout = String::from_utf8_lossy(&doctor.stdout);
    assert!(stdout.contains("[OK  ] work"), "{stdout}");
    assert!(stdout.contains("[ERR ] state"), "{stdout}");
    assert!(stdout.contains("state.json"), "{stdout}");
    assert!(stdout.contains("[ERR ] telemetry"), "{stdout}");
    assert!(stdout.contains("telemetry.db"), "{stdout}");

    // Corrupted `state.json` must NOT bypass live session guards on `rm --purge`.
    let rm = env.run_cli(&["rm", "work", "--purge"]);
    assert!(!rm.status.success(), "{rm:?}");
    assert!(
        env.dir
            .path()
            .join("data/toly/profiles/claude/work")
            .is_dir()
    );
}

#[test]
fn doctor_reports_corrupted_config_and_state_together() {
    let env = TestEnv::new();
    let config_dir = env.dir.path().join("config/toly");
    let state_dir = env.dir.path().join("state/toly");
    fs::create_dir_all(&config_dir).expect("config dir");
    fs::create_dir_all(&state_dir).expect("state dir");
    fs::write(config_dir.join("config.toml"), "[[accounts]\nbroken = [").expect("corrupt config");
    fs::write(state_dir.join("state.json"), "{broken-state").expect("corrupt state");

    let doctor = env.run_cli(&["doctor"]);
    assert!(!doctor.status.success(), "{doctor:?}");
    let stdout = String::from_utf8_lossy(&doctor.stdout);
    assert!(stdout.contains("[ERR ] config"), "{stdout}");
    assert!(stdout.contains("config.toml"), "{stdout}");
    assert!(stdout.contains("[ERR ] state"), "{stdout}");
    assert!(stdout.contains("state.json"), "{stdout}");
}

#[test]
fn add_and_edit_share_between_accounts_flag_persists_atomic_policy() {
    let env = TestEnv::new();
    env.run_ok(&[
        "add",
        "claude",
        "claude-scoped",
        "--no-login",
        "--share-between-accounts",
        "mcp,permissions",
    ]);
    let cfg =
        toly_store::AppConfig::load(&env.dir.path().join("config/toly/config.toml")).expect("cfg");
    let acc = cfg
        .find_account(&"claude-scoped".parse().expect("id"))
        .expect("account");
    assert_eq!(acc.share_between_accounts.to_string(), "mcp,permissions");

    env.run_ok(&["edit", "claude-scoped", "--share-between-accounts", "none"]);
    let cfg =
        toly_store::AppConfig::load(&env.dir.path().join("config/toly/config.toml")).expect("cfg");
    let acc = cfg
        .find_account(&"claude-scoped".parse().expect("id"))
        .expect("account");
    assert_eq!(acc.share_between_accounts.to_string(), "none");
}

/// #194 / #202: doctor names MCP servers that drifted, without printing their arguments.
#[test]
fn doctor_reports_mcp_drift_between_profile_host_and_clis() {
    let env = TestEnv::new();
    let home = env.dir.path().join("home");
    let write = |path: std::path::PathBuf, body: &str| {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, body).unwrap();
    };
    write(
        home.join(".copilot/mcp-config.json"),
        r#"{"mcpServers":{"mem":{"command":"/bin/sh","args":["-c","secret-token"]}}}"#,
    );
    write(
        home.join(".config/opencode/opencode.json"),
        r#"{"mcp":{"servers":{"mem":{"type":"local","command":["mise","exec"]}}}}"#,
    );
    let mock = env.write_mock_script("mock-copilot.sh", "#!/bin/sh\nexit 0\n");
    env.run_ok(&[
        "add",
        "copilot",
        "copilot-main",
        "--no-login",
        "--binary",
        &mock,
    ]);
    let profile = env
        .dir
        .path()
        .join("data/toly/profiles/copilot/copilot-main/mcp-config.json");
    write(
        profile,
        r#"{"mcpServers":{"mem":{"command":"mise"},"gone":{}}}"#,
    );

    let doctor = env.run_cli(&["doctor"]);
    let out = String::from_utf8_lossy(&doctor.stdout);

    assert!(
        out.contains("MCP server 'mem' is defined 2 ways: ~/.copilot/mcp-config.json vs ~/.config/opencode/opencode.json"),
        "{out}"
    );
    assert!(out.contains("MCP server 'mem' in "), "{out}");
    assert!(
        out.contains("differs from the one in ~/.copilot/mcp-config.json"),
        "{out}"
    );
    assert!(out.contains("MCP server 'gone' is in "), "{out}");
    assert!(!out.contains("secret-token"), "{out}");
}

/// #194: `config sync` prints the plan, writes only with `--apply`, keeps profile-only servers.
#[test]
fn config_sync_updates_profile_mcp_servers_only_with_apply() {
    let env = TestEnv::new();
    let host = env.dir.path().join("home/.copilot/mcp-config.json");
    fs::create_dir_all(host.parent().unwrap()).unwrap();
    fs::write(
        &host,
        r#"{"mcpServers":{"mem":{"command":"/bin/sh"},"new":{"command":"n"}}}"#,
    )
    .unwrap();
    let mock = env.write_mock_script("mock-copilot.sh", "#!/bin/sh\nexit 0\n");
    env.run_ok(&["add", "copilot", "cp-main", "--no-login", "--binary", &mock]);
    let profile = env
        .dir
        .path()
        .join("data/toly/profiles/copilot/cp-main/mcp-config.json");
    let mine = r#"{"mcpServers":{"mem":{"command":"mise"},"own":{"command":"o"}}}"#;
    fs::write(&profile, mine).unwrap();

    let plan = env.run_ok(&["config", "sync"]);
    for line in [
        "update  mcpServers.mem",
        "add     mcpServers.new",
        "keep    mcpServers.own",
        "Nothing written",
    ] {
        assert!(plan.contains(line), "missing {line:?}:\n{plan}");
    }
    assert_eq!(fs::read_to_string(&profile).unwrap(), mine);

    let applied = env.run_ok(&["config", "sync", "--apply", "--account", "cp-main"]);
    assert!(applied.contains("Updated 1 file(s)"), "{applied}");
    let synced: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(&profile).unwrap()).unwrap();
    assert_eq!(
        synced,
        serde_json::json!({"mcpServers":{
            "mem":{"command":"/bin/sh"},"new":{"command":"n"},"own":{"command":"o"}
        }})
    );
    assert_eq!(
        fs::read_to_string(profile.with_file_name("mcp-config.json.toly-sync-backup")).unwrap(),
        mine
    );
    let again = env.run_ok(&["config", "sync"]);
    assert!(again.contains("keep    mcpServers.own"), "{again}");
    assert!(again.contains("already match"), "{again}");

    let unknown = env.run_cli(&["config", "sync", "--account", "nope"]);
    assert!(!unknown.status.success());
}

/// #194: `toly run` syncs settings by default; `config-sync off` keeps the old add-only merge.
/// `mcp-sync`, the setting's former name, still works.
#[test]
fn run_syncs_profile_settings_unless_config_sync_is_off() {
    let env = TestEnv::new();
    let host = env.dir.path().join("home/.copilot/mcp-config.json");
    fs::create_dir_all(host.parent().unwrap()).unwrap();
    let mock = env.write_mock_script("mock-copilot.sh", "#!/bin/sh\nexit 0\n");
    env.run_ok(&["add", "copilot", "cp-main", "--no-login", "--binary", &mock]);
    let profile = env
        .dir
        .path()
        .join("data/toly/profiles/copilot/cp-main/mcp-config.json");
    let stale = r#"{"mcpServers":{"mem":{"command":"mise"},"own":{"command":"o"}}}"#;
    fs::write(&host, r#"{"mcpServers":{"mem":{"command":"/bin/sh"}}}"#).unwrap();

    assert_eq!(env.run_ok(&["config", "get", "config-sync"]).trim(), "on");
    env.run_ok(&["config", "set", "mcp-sync", "off"]);
    assert_eq!(env.run_ok(&["config", "get", "config-sync"]).trim(), "off");
    fs::write(&profile, stale).unwrap();
    env.run_ok(&["run", "cp-main"]);
    assert_eq!(fs::read_to_string(&profile).unwrap(), stale);

    env.run_ok(&["config", "set", "config-sync", "on"]);
    let run = env.run_cli(&["run", "cp-main"]);
    assert!(run.status.success());
    let stderr = String::from_utf8_lossy(&run.stderr);
    assert!(
        stderr.contains("updated 'mcpServers.mem' in 'cp-main'"),
        "{stderr}"
    );
    let synced: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(&profile).unwrap()).unwrap();
    assert_eq!(
        synced,
        serde_json::json!({"mcpServers":{"mem":{"command":"/bin/sh"},"own":{"command":"o"}}})
    );
}

/// #201: `toly mcp` writes one server in every CLI's format, per account when asked.
#[test]
fn mcp_add_ls_rm_cover_home_files_and_profiles() {
    let env = TestEnv::new();
    let home = env.dir.path().join("home");
    let mock = env.write_mock_script("mock.sh", "#!/bin/sh\nexit 0\n");
    for (provider, id) in [
        ("claude", "claude-a"),
        ("opencode", "oc-a"),
        ("agy", "agy-a"),
    ] {
        env.run_ok(&["add", provider, id, "--no-login", "--binary", &mock]);
    }
    let json = |path: std::path::PathBuf| -> serde_json::Value {
        serde_json::from_str(&fs::read_to_string(path).unwrap()).unwrap()
    };

    let added = env.run_ok(&[
        "mcp", "add", "mem", "-e", "LEVEL=1", "--", "/bin/mem", "serve",
    ]);
    assert!(added.contains("added    mem in ~/.claude.json"), "{added}");
    assert!(
        !home.join(".codex/config.toml").exists(),
        "no codex account"
    );
    assert_eq!(
        json(home.join(".claude.json"))["mcpServers"]["mem"],
        serde_json::json!({"type":"stdio","command":"/bin/mem","args":["serve"],"env":{"LEVEL":"1"}})
    );
    assert_eq!(
        json(home.join(".config/opencode/opencode.json"))["mcp"]["servers"]["mem"]["command"],
        serde_json::json!(["/bin/mem", "serve"])
    );

    let one = env.run_ok(&[
        "mcp",
        "add",
        "docs",
        "--url",
        "https://example.test/mcp",
        "--account",
        "claude-a",
        "--account",
        "agy-a",
    ]);
    assert!(one.contains("added    docs in claude-a"), "{one}");
    assert!(
        one.contains("skipped  agy-a: its profile links ~/.gemini/config/mcp_config.json"),
        "{one}"
    );
    assert!(
        json(home.join(".claude.json"))["mcpServers"]
            .get("docs")
            .is_none()
    );

    let table = env.run_ok(&["mcp", "ls"]);
    let row = |name: &str| {
        table
            .lines()
            .find(|line| line.starts_with(name))
            .unwrap_or_default()
            .split_whitespace()
            .skip(1)
            .collect::<Vec<_>>()
    };
    assert_eq!(row("SERVER"), ["claude-a", "oc-a", "agy-a"], "{table}");
    assert_eq!(row("docs"), ["profile", "-", "-"], "{table}");
    assert_eq!(row("mem"), ["ok", "ok", "ok"], "{table}");

    let removed = env.run_ok(&["mcp", "rm", "mem"]);
    assert!(removed.contains("removed  mem in claude-a"), "{removed}");
    let profile = env
        .dir
        .path()
        .join("data/toly/profiles/claude/claude-a/.claude.json");
    assert!(json(profile)["mcpServers"].get("mem").is_none());
    assert!(!env.run_cli(&["mcp", "rm", "mem"]).status.success());

    for bad in [
        &["mcp", "add", "bad name", "--", "x"][..],
        &["mcp", "add", "nothing"],
        &["mcp", "add", "h", "--header", "A: b", "--", "x"],
    ] {
        assert!(!env.run_cli(bad).status.success(), "{bad:?}");
    }
}

/// #201 phase 2: `--secret` keeps the value out of every config; the wrapper hands it over.
#[cfg(unix)]
#[test]
fn mcp_secret_reaches_the_server_through_the_wrapper_and_no_config() {
    use std::os::unix::fs::PermissionsExt;

    let env = TestEnv::new();
    let home = env.dir.path().join("home");
    let mock = env.write_mock_script("mock.sh", "#!/bin/sh\nexit 0\n");
    env.run_ok(&["add", "claude", "claude-a", "--no-login", "--binary", &mock]);
    env.run_ok(&["add", "copilot", "cp-a", "--no-login", "--binary", &mock]);
    let secret = env.dir.path().join("token");
    fs::write(&secret, "s3cr3t\n").unwrap();
    let secret_arg = format!("API_TOKEN={}", secret.display());

    fs::set_permissions(&secret, fs::Permissions::from_mode(0o644)).unwrap();
    let open = env.run_cli(&["mcp", "add", "mem", "--secret", &secret_arg, "--", "x"]);
    assert!(!open.status.success());
    assert!(String::from_utf8_lossy(&open.stderr).contains("chmod 600"));
    assert!(!home.join(".claude.json").exists(), "nothing written");
    fs::set_permissions(&secret, fs::Permissions::from_mode(0o600)).unwrap();
    let remote = [
        "mcp",
        "add",
        "web",
        "--url",
        "https://x.test",
        "--secret",
        &secret_arg,
    ];
    assert!(!env.run_cli(&remote).status.success());

    let out_file = env.dir.path().join("seen");
    let script = format!(
        r#"printf '%s %s' "$API_TOKEN" "$LEVEL" > '{}'"#,
        out_file.display()
    );
    let added = env.run_ok(&[
        "mcp",
        "add",
        "mem",
        "--secret",
        &secret_arg,
        "-e",
        "LEVEL=1",
        "--",
        "/bin/sh",
        "-c",
        &script,
    ]);
    assert!(
        added.contains("secrets  API_TOKEN read from their files"),
        "{added}"
    );

    for config in [
        home.join(".claude.json"),
        home.join(".copilot/mcp-config.json"),
    ] {
        assert!(
            !fs::read_to_string(&config).unwrap().contains("s3cr3t"),
            "{config:?}"
        );
    }
    let claude: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(home.join(".claude.json")).unwrap()).unwrap();
    let entry = &claude["mcpServers"]["mem"];
    let wrapper = std::path::PathBuf::from(entry["command"].as_str().unwrap());
    assert_eq!(wrapper, env.dir.path().join("data/toly/mcp/mem"));
    assert_eq!(
        fs::metadata(&wrapper).unwrap().permissions().mode() & 0o777,
        0o700
    );
    let args: Vec<String> = serde_json::from_value(entry["args"].clone()).unwrap();
    assert_eq!(args[..2], ["/bin/sh", "-c"]);

    // Started the way the CLI would: the config's command, arguments and environment.
    let status = std::process::Command::new(&wrapper)
        .args(&args)
        .env("LEVEL", entry["env"]["LEVEL"].as_str().unwrap())
        .status()
        .unwrap();
    assert!(status.success());
    assert_eq!(fs::read_to_string(&out_file).unwrap(), "s3cr3t 1");

    env.run_ok(&["mcp", "rm", "mem"]);
    assert!(!wrapper.exists(), "rm everywhere deletes the wrapper");
}

/// #201 phase 3: one store of skills, linked into each CLI's folder; a CLI's own skill stays.
#[cfg(unix)]
#[test]
fn skill_add_links_the_store_into_each_cli_and_rm_takes_it_back() {
    let env = TestEnv::new();
    let home = env.dir.path().join("home");
    let mock = env.write_mock_script("mock.sh", "#!/bin/sh\nexit 0\n");
    env.run_ok(&["add", "claude", "claude-a", "--no-login", "--binary", &mock]);
    env.run_ok(&["add", "codex", "codex-a", "--no-login", "--binary", &mock]);
    // codex already has its own skill with that name; it must stay.
    let own = home.join(".codex/skills/pdf-tools");
    fs::create_dir_all(&own).unwrap();
    fs::write(own.join("SKILL.md"), "mine").unwrap();

    let source = env.dir.path().join("src-folder");
    fs::create_dir_all(source.join("scripts")).unwrap();
    fs::write(
        source.join("SKILL.md"),
        "---\nname: pdf-tools\ndescription: d\n---\nv1\n",
    )
    .unwrap();
    fs::write(source.join("scripts/run.sh"), "echo").unwrap();
    let no_skill = env.run_cli(&[
        "skill",
        "add",
        env.dir.path().join("home").to_str().unwrap(),
    ]);
    assert!(String::from_utf8_lossy(&no_skill.stderr).contains("no SKILL.md"));

    let added = env.run_ok(&["skill", "add", source.to_str().unwrap()]);
    let stored = env.dir.path().join("data/toly/skills/pdf-tools");
    assert!(stored.join("scripts/run.sh").is_file(), "{added}");
    let link = home.join(".claude/skills/pdf-tools");
    assert_eq!(fs::read_link(&link).unwrap(), stored);
    assert!(added.contains("skipped  codex"), "{added}");
    assert_eq!(fs::read_to_string(own.join("SKILL.md")).unwrap(), "mine");
    assert!(!home.join(".copilot/skills").exists(), "no copilot account");

    // Adding again updates the copy in place; the link keeps working.
    fs::write(source.join("SKILL.md"), "---\nname: pdf-tools\n---\nv2\n").unwrap();
    assert!(
        env.run_ok(&["skill", "add", source.to_str().unwrap()])
            .contains("updated")
    );
    assert!(
        fs::read_to_string(link.join("SKILL.md"))
            .unwrap()
            .ends_with("v2\n")
    );

    let listed = env.run_ok(&["skill", "ls"]);
    let row = listed
        .lines()
        .find(|line| line.starts_with("pdf-tools"))
        .unwrap();
    assert_eq!(
        row.split_whitespace().collect::<Vec<_>>(),
        ["pdf-tools", "toly", "own"]
    );

    env.run_ok(&["skill", "rm", "pdf-tools"]);
    assert!(link.symlink_metadata().is_err() && !stored.exists());
    assert!(
        own.join("SKILL.md").is_file(),
        "the CLI's own skill is left alone"
    );
    let gone = env.run_cli(&["skill", "rm", "pdf-tools"]);
    assert!(String::from_utf8_lossy(&gone.stderr).contains("codex's own skill"));
}

/// `toly skill add <git-url> --path`: a repository with several skills, one picked.
#[cfg(unix)]
#[test]
fn skill_add_clones_a_repository_and_picks_a_skill_with_path() {
    let env = TestEnv::new();
    let home = env.dir.path().join("home");
    let mock = env.write_mock_script("mock.sh", "#!/bin/sh\nexit 0\n");
    env.run_ok(&["add", "claude", "claude-a", "--no-login", "--binary", &mock]);
    let repo = env.dir.path().join("repo");
    for skill in ["pdf", "docx"] {
        let dir = repo.join("skills").join(skill);
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("SKILL.md"), format!("---\nname: {skill}\n---\n")).unwrap();
    }
    let git = |args: &[&str]| {
        let status = std::process::Command::new("git")
            .args(["-c", "user.name=t", "-c", "user.email=t@t", "-C"])
            .arg(&repo)
            .args(args)
            .stdout(std::process::Stdio::null())
            .status()
            .unwrap();
        assert!(status.success(), "git {args:?}");
    };
    git(&["init", "-q"]);
    git(&["add", "."]);
    git(&["commit", "-q", "-m", "skills"]);
    let url = format!("file://{}", repo.display());

    let top = env.run_cli(&["skill", "add", &url]);
    let error = String::from_utf8_lossy(&top.stderr);
    assert!(error.contains("--path: skills/docx, skills/pdf"), "{error}");

    env.run_ok(&["skill", "add", &url, "--path", "skills/pdf"]);
    let stored = env.dir.path().join("data/toly/skills/pdf");
    assert!(stored.join("SKILL.md").is_file());
    assert!(!stored.join(".git").exists());
    assert_eq!(
        fs::read_link(home.join(".claude/skills/pdf")).unwrap(),
        stored
    );
    let store = fs::read_dir(env.dir.path().join("data/toly/skills")).unwrap();
    assert_eq!(store.count(), 1, "no clone or staging folder left behind");
    assert!(
        !env.run_cli(&["skill", "add", &url, "--path", "../x"])
            .status
            .success()
    );
}

/// A --secret wrapper goes once the last CLI stops running its server, as the dashboard's
/// Tools settings do one CLI at a time.
#[cfg(unix)]
#[test]
fn mcp_secret_wrapper_goes_with_the_last_cli_that_runs_it() {
    use std::os::unix::fs::PermissionsExt;

    let env = TestEnv::new();
    let mock = env.write_mock_script("mock.sh", "#!/bin/sh\nexit 0\n");
    env.run_ok(&["add", "claude", "claude-a", "--no-login", "--binary", &mock]);
    env.run_ok(&["add", "copilot", "cp-a", "--no-login", "--binary", &mock]);
    let secret = env.dir.path().join("token");
    fs::write(&secret, "t").unwrap();
    fs::set_permissions(&secret, fs::Permissions::from_mode(0o600)).unwrap();
    let secret_arg = format!("API_TOKEN={}", secret.display());
    env.run_ok(&["mcp", "add", "mem", "--secret", &secret_arg, "--", "srv"]);
    let wrapper = env.dir.path().join("data/toly/mcp/mem");

    env.run_ok(&["mcp", "rm", "mem", "--provider", "claude"]);
    assert!(wrapper.exists(), "copilot still runs it");
    env.run_ok(&["mcp", "rm", "mem", "--provider", "copilot"]);
    assert!(!wrapper.exists(), "no CLI runs it any more");
}

/// A leading `~/` is the home even where no shell expands it (zsh after `=`, the dashboard).
#[cfg(unix)]
#[test]
fn secret_files_and_skill_folders_take_a_leading_tilde() {
    use std::os::unix::fs::PermissionsExt;

    let env = TestEnv::new();
    let home = env.dir.path().join("home");
    let mock = env.write_mock_script("mock.sh", "#!/bin/sh\nexit 0\n");
    env.run_ok(&["add", "claude", "claude-a", "--no-login", "--binary", &mock]);
    fs::write(home.join("token"), "t").unwrap();
    fs::set_permissions(home.join("token"), fs::Permissions::from_mode(0o600)).unwrap();
    env.run_ok(&[
        "mcp",
        "add",
        "mem",
        "--secret",
        "API_TOKEN=~/token",
        "--",
        "srv",
    ]);
    let wrapper = fs::read_to_string(env.dir.path().join("data/toly/mcp/mem")).unwrap();
    assert!(
        wrapper.contains(&format!("'{}'", home.join("token").display())),
        "{wrapper}"
    );

    fs::create_dir_all(home.join("my-skill")).unwrap();
    fs::write(home.join("my-skill/SKILL.md"), "hi").unwrap();
    env.run_ok(&["skill", "add", "~/my-skill"]);
    assert!(
        home.join(".claude/skills/my-skill")
            .symlink_metadata()
            .is_ok()
    );
}

/// #194: a hook removed in your home leaves the profile at its next run, while a permission
/// the profile approved itself stays. A `config.toml` still saying `mcp_sync` is understood.
#[test]
fn a_hook_removed_at_home_leaves_the_profile_and_its_own_permission_stays() {
    let env = TestEnv::new();
    let host = env.dir.path().join("home/.claude/settings.json");
    fs::create_dir_all(host.parent().unwrap()).unwrap();
    let hook = |command: &str| serde_json::json!({"matcher": "Edit", "hooks": [{"type": "command", "command": command}]});
    let host_settings = |hooks: Vec<serde_json::Value>| {
        serde_json::json!({"hooks": {"PostToolUse": hooks}, "permissions": {"allow": ["Bash(ls)"]}})
            .to_string()
    };
    fs::write(&host, host_settings(vec![hook("lint"), hook("fmt")])).unwrap();
    let mock = env.write_mock_script("mock-claude.sh", "#!/bin/sh\nexit 0\n");
    env.run_ok(&["add", "claude", "claude-a", "--no-login", "--binary", &mock]);
    let config = env.dir.path().join("config/toly/config.toml");
    // As an older toly wrote it.
    let text = fs::read_to_string(&config).unwrap();
    assert!(text.contains("config_sync = true"), "{text}");
    fs::write(
        &config,
        text.replace("config_sync = true", "mcp_sync = true"),
    )
    .unwrap();
    // The first run prepares the profile and records what your home had.
    env.run_ok(&["run", "claude-a"]);
    let profile = env
        .dir
        .path()
        .join("data/toly/profiles/claude/claude-a/settings.json");
    let read = || -> serde_json::Value {
        serde_json::from_str(&fs::read_to_string(&profile).unwrap()).unwrap()
    };
    let mut own = read();
    own["permissions"]["allow"]
        .as_array_mut()
        .unwrap()
        .push("Bash(cargo test)".into());
    fs::write(&profile, own.to_string()).unwrap();

    fs::write(&host, host_settings(vec![hook("lint")])).unwrap();
    let run = env.run_cli(&["run", "claude-a"]);
    let stderr = String::from_utf8_lossy(&run.stderr);
    assert!(
        stderr.contains("updated 'hooks.PostToolUse' in 'claude-a'"),
        "{stderr}"
    );
    let synced = read();
    assert_eq!(
        synced["hooks"]["PostToolUse"],
        serde_json::json!([hook("lint")])
    );
    assert_eq!(
        synced["permissions"]["allow"],
        serde_json::json!(["Bash(ls)", "Bash(cargo test)"])
    );
    let plan = env.run_ok(&["config", "sync"]);
    assert!(plan.contains("keep    permissions.allow"), "{plan}");
}

#[test]
fn rename_and_edit_name_move_profile_and_update_config_and_state() {
    let env = TestEnv::new();
    env.run_ok(&["add", "agy", "agy-2", "--no-login", "--label", "Agy Two"]);
    env.run_ok(&["add", "opencode", "oc-main", "--no-login"]);

    let old_profile = env.dir.path().join("data/toly/profiles/agy/agy-2");
    let new_profile = env.dir.path().join("data/toly/profiles/agy/trabalho");
    let final_profile = env.dir.path().join("data/toly/profiles/agy/trabalho-2");
    let marker = "saved-login-marker";
    fs::write(old_profile.join(marker), "secret-session").expect("write marker");

    let config_path = env.dir.path().join("config/toly/config.toml");
    let mut cfg = toly_store::AppConfig::load(&config_path).expect("load cfg");
    cfg.find_account_mut(&"oc-main".parse().expect("id"))
        .expect("opencode")
        .opencode_copilot_account = Some("agy-2".parse().expect("id"));
    cfg.autocompact.accounts.insert(
        "agy-2".parse().expect("id"),
        toly_core::AutocompactMode::Adaptive,
    );
    cfg.save_atomic(&config_path).expect("save cfg");

    let state_path = env.dir.path().join("state/toly/state.json");
    let repo_dir = env.dir.path().join("repo");
    fs::create_dir_all(&repo_dir).expect("mkdir repo");
    toly_store::RuntimeState::update_locked(&state_path, |state| {
        let old_id: toly_core::AccountId = "agy-2".parse().expect("id");
        state
            .status_for_mut(&old_id)
            .set_probe_failure(toly_core::ProbeFailure::other("cached-status"));
        state.record_cwd_account(&repo_dir, toly_core::ProviderKind::Agy, old_id);
    })
    .expect("seed state");

    let renamed = env.run_ok(&["rename", "agy-2", "trabalho"]);
    assert!(renamed.contains("Renamed account 'agy-2' to 'trabalho'"));
    assert!(!old_profile.exists());
    assert_eq!(
        fs::read_to_string(new_profile.join(marker)).expect("moved marker"),
        "secret-session"
    );

    let cfg = toly_store::AppConfig::load(&config_path).expect("reload cfg");
    assert!(cfg.find_account(&"agy-2".parse().expect("id")).is_none());
    assert!(cfg.find_account(&"trabalho".parse().expect("id")).is_some());
    assert_eq!(
        cfg.find_account(&"oc-main".parse().expect("id"))
            .expect("opencode")
            .opencode_copilot_account
            .as_ref()
            .map(toly_core::AccountId::as_str),
        Some("trabalho")
    );
    assert_eq!(
        cfg.autocompact
            .accounts
            .get(&"trabalho".parse().expect("id"))
            .copied(),
        Some(toly_core::AutocompactMode::Adaptive)
    );

    let state = toly_store::RuntimeState::load(&state_path).expect("reload state");
    assert!(state.status_for(&"agy-2".parse().expect("id")).is_none());
    assert!(state.status_for(&"trabalho".parse().expect("id")).is_some());
    assert_eq!(
        state
            .last_cwd_account(&repo_dir, toly_core::ProviderKind::Agy)
            .map(toly_core::AccountId::as_str),
        Some("trabalho")
    );

    let ls_out = env.run_ok(&["ls"]);
    assert!(ls_out.contains("trabalho"));
    assert!(!ls_out.contains("agy-2"));

    let edited = env.run_ok(&[
        "edit",
        "trabalho",
        "--name",
        "trabalho-2",
        "--label",
        "Trabalho",
        "--priority",
        "5",
    ]);
    assert!(edited.contains("Renamed account 'trabalho' to 'trabalho-2'"));
    assert!(!new_profile.exists());
    assert_eq!(
        fs::read_to_string(final_profile.join(marker)).expect("final marker"),
        "secret-session"
    );
    let cfg = toly_store::AppConfig::load(&config_path).expect("reload cfg 2");
    let acc = cfg
        .find_account(&"trabalho-2".parse().expect("id"))
        .expect("renamed account");
    assert_eq!(acc.label.as_str(), "Trabalho");
    assert_eq!(acc.priority.value(), 5);
}

#[test]
fn rename_refuses_duplicate_account_id_and_existing_target_profile() {
    let env = TestEnv::new();
    env.run_ok(&["add", "claude", "a", "--no-login"]);
    env.run_ok(&["add", "claude", "b", "--no-login"]);

    let dup = env.run_cli(&["rename", "a", "b"]);
    assert!(!dup.status.success(), "{dup:?}");
    let dup_err = String::from_utf8_lossy(&dup.stderr);
    assert!(dup_err.contains("already exists"), "{dup_err}");

    let orphan_profile = env.dir.path().join("data/toly/profiles/claude/orphan");
    fs::create_dir_all(&orphan_profile).expect("mkdir orphan");
    fs::write(orphan_profile.join("marker"), "keep").expect("write orphan marker");

    let conflict = env.run_cli(&["rename", "a", "orphan"]);
    assert!(!conflict.status.success(), "{conflict:?}");
    let conflict_err = String::from_utf8_lossy(&conflict.stderr);
    assert!(conflict_err.contains("already exists"), "{conflict_err}");
    assert!(env.dir.path().join("data/toly/profiles/claude/a").is_dir());
    assert_eq!(
        fs::read_to_string(orphan_profile.join("marker")).expect("orphan marker"),
        "keep"
    );
}

#[cfg(unix)]
#[test]
fn rename_keeps_account_and_profile_when_a_save_fails() {
    use std::os::unix::fs::PermissionsExt as _;

    for blocked_dir in ["state/toly", "config/toly"] {
        let env = TestEnv::new();
        env.run_ok(&["add", "agy", "old", "--no-login"]);
        let config_path = env.dir.path().join("config/toly/config.toml");
        let state_path = env.dir.path().join("state/toly/state.json");
        let old_profile = env.dir.path().join("data/toly/profiles/agy/old");
        let new_profile = env.dir.path().join("data/toly/profiles/agy/new");
        fs::write(old_profile.join("marker"), "keep").expect("write profile marker");
        toly_store::RuntimeState::update_locked(&state_path, |state| {
            state
                .status_for_mut(&"old".parse().expect("account ID"))
                .set_probe_failure(toly_core::ProbeFailure::other("cached-status"));
        })
        .expect("seed state and create state lock");
        let config_before = fs::read(&config_path).expect("read config");
        let state_before = fs::read(&state_path).expect("read state");

        let blocked_dir = env.dir.path().join(blocked_dir);
        let permissions = fs::metadata(&blocked_dir)
            .expect("stat directory")
            .permissions();
        fs::set_permissions(&blocked_dir, fs::Permissions::from_mode(0o500)).expect("chmod 500");
        if tempfile::NamedTempFile::new_in(&blocked_dir).is_ok() {
            // Elevated privileges can bypass directory permissions.
            fs::set_permissions(&blocked_dir, permissions).expect("restore permissions");
            return;
        }
        let output = env.run_cli(&["rename", "old", "new"]);
        fs::set_permissions(&blocked_dir, permissions).expect("restore permissions");

        assert!(!output.status.success(), "{output:?}");
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(
            stderr.contains(&format!("failed to save {}", blocked_dir.display())),
            "{stderr}"
        );
        assert_eq!(fs::read(&config_path).expect("read config"), config_before);
        assert_eq!(fs::read(&state_path).expect("read state"), state_before);
        assert_eq!(
            fs::read_to_string(old_profile.join("marker")).expect("read profile marker"),
            "keep"
        );
        assert!(!new_profile.exists());
        env.run_ok(&["rename", "old", "new"]);
    }
}

#[cfg(unix)]
#[test]
fn rename_refuses_while_session_is_active_but_label_edit_still_works() {
    let env = TestEnv::new();
    let started = env.dir.path().join("started");
    let release = env.dir.path().join("release");
    let agent = env.write_mock_script(
        "agent.sh",
        &format!(
            "#!/bin/sh\n: > '{}'\ni=0\nwhile [ ! -e '{}' ] && [ $i -lt 1500 ]; do sleep 0.01; i=$((i+1)); done\n",
            started.display(),
            release.display()
        ),
    );
    env.run_ok(&["add", "codex", "work", "--no-login", "--binary", &agent]);
    let old_profile = env.dir.path().join("data/toly/profiles/codex/work");
    let new_profile = env.dir.path().join("data/toly/profiles/codex/renamed");

    let mut run = env
        .command()
        .args(["run", "--account", "work"])
        .spawn()
        .expect("spawn run");
    wait_until("the agent to start", || started.exists());

    for args in [
        &["rename", "work", "renamed"][..],
        &["edit", "work", "--name", "renamed"],
    ] {
        let output = env.run_cli(args);
        assert!(!output.status.success(), "{args:?}: {output:?}");
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(
            stderr.contains(&format!(
                "account 'work' has 1 active session(s) (toly PID {})",
                run.id()
            )),
            "{stderr}"
        );
        assert!(old_profile.is_dir());
        assert!(!new_profile.exists());
    }

    // Editing metadata without renaming remains allowed during an active session.
    env.run_ok(&["edit", "work", "--label", "Still editable"]);

    fs::write(&release, "").expect("release agent");
    assert!(run.wait().expect("wait for run").success());

    env.run_ok(&["rename", "work", "renamed"]);
    assert!(!old_profile.exists());
    assert!(new_profile.is_dir());
}

#[cfg(unix)]
fn run_pty_cmd(
    env: &TestEnv,
    args: &[&str],
    cols: u16,
    rows: u16,
    extra_path: Option<&str>,
) -> Option<(i32, String)> {
    use portable_pty::{CommandBuilder, PtySize, native_pty_system};
    use std::io::Read;

    let pair = match native_pty_system().openpty(PtySize {
        rows,
        cols,
        pixel_width: 0,
        pixel_height: 0,
    }) {
        Ok(pair) => pair,
        Err(err) if err.to_string().contains("Permission denied") => return None,
        Err(err) => panic!("openpty failed: {err}"),
    };

    let mut cmd = CommandBuilder::new(env!("CARGO_BIN_EXE_toly"));
    for arg in args {
        cmd.arg(arg);
    }
    cmd.cwd(env.dir.path());
    cmd.env("PATH", extra_path.unwrap_or("/usr/bin:/bin"));
    cmd.env("HOME", env.dir.path().join("home"));
    cmd.env("XDG_CONFIG_HOME", env.dir.path().join("config"));
    cmd.env("XDG_STATE_HOME", env.dir.path().join("state"));
    cmd.env("XDG_DATA_HOME", env.dir.path().join("data"));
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
    let text = String::from_utf8_lossy(&raw).replace("\r\n", "\n");
    let code = i32::try_from(status.exit_code()).unwrap_or(1);
    Some((code, text))
}

#[cfg(unix)]
#[test]
fn tty_ls_fits_80_without_losing_fields() {
    let env = TestEnv::new();
    env.run_ok(&[
        "add",
        "claude",
        "claude-work",
        "--no-login",
        "--priority",
        "15",
        "--label",
        "Personal Workspace Pro Account",
    ]);
    env.run_ok(&["add", "codex", "codex-unprobed", "--no-login"]);
    let state = serde_json::json!({
        "statuses": [{
            "account_id": "claude-work",
            "last_probed_at": "2026-12-01T10:00:00Z",
            "windows": [
                {
                    "window_name": "five_hour",
                    "bucket": "default",
                    "remaining": 72,
                    "resets_at": "2099-01-01T15:00:00Z"
                },
                {
                    "window_name": "weekly",
                    "bucket": "opus",
                    "remaining": 45,
                    "resets_at": "2099-01-07T00:00:00Z"
                }
            ]
        }]
    });
    let state_dir = env.dir.path().join("state/toly");
    fs::create_dir_all(&state_dir).expect("state dir");
    fs::write(state_dir.join("state.json"), state.to_string()).expect("write state");

    let Some((code, out_80)) = run_pty_cmd(&env, &["ls"], 80, 24, None) else {
        return;
    };
    assert_eq!(code, 0, "{out_80}");
    assert!(
        !out_80.contains('\x1b'),
        "NO_COLOR emitted escape:\n{out_80}"
    );
    let lines: Vec<&str> = out_80.lines().collect();
    assert!(
        lines.first().is_some_and(|hdr| {
            hdr.contains("ACCOUNT")
                && hdr.contains("AGENT")
                && hdr.contains("STATE")
                && hdr.contains("QUOTA LEFT")
                && hdr.contains("LAST CHECK")
        }),
        "expected 80-col TTY header:\n{out_80}"
    );
    for line in &lines {
        assert!(
            line.chars().count() <= 80,
            "line exceeded 80 chars ({}): {line}",
            line.chars().count()
        );
    }
    for required in [
        "claude-work",
        "Personal Workspace Pro Account",
        "priority 15",
        "sessions 0",
        "72%",
        "45%",
        "2099-01-07 00:00",
        "codex-unprobed",
        "unknown",
    ] {
        assert!(out_80.contains(required), "missing `{required}`:\n{out_80}");
    }
    assert!(
        !out_80.contains("codex-unprobed")
            || !out_80
                .lines()
                .any(|l| l.contains("codex-unprobed") && l.contains("0%")),
        "unknown must never look like zero:\n{out_80}"
    );

    let (code_120, out_120) = run_pty_cmd(&env, &["ls"], 120, 40, None).expect("pty 120");
    assert_eq!(code_120, 0);
    assert!(out_120.contains("claude-work") && out_120.contains("Personal Workspace Pro Account"));
    let (code_200, out_200) = run_pty_cmd(&env, &["ls"], 200, 55, None).expect("pty 200");
    assert_eq!(code_200, 0);
    assert!(out_200.contains("claude-work") && out_200.contains("Personal Workspace Pro Account"));
}

#[test]
fn redirected_text_and_json_stay_compatible() {
    let env = TestEnv::new();
    env.run_ok(&[
        "add",
        "agy",
        "agy-student",
        "--no-login",
        "--priority",
        "10",
        "--label",
        "Student",
    ]);

    let piped = env.run_ok(&["ls"]);
    let expected_header = format!(
        "{:<18} {:<10} {:<4} {:<18} {:<13} {:<28} {:<20} {:<8} LABEL",
        "ACCOUNT", "PROVIDER", "PRI", "STATE", "LOGIN", "QUOTA", "LAST PROBE (UTC)", "SESSIONS"
    );
    assert!(
        piped.lines().next() == Some(expected_header.as_str()),
        "redirected header drifted:\n{piped}"
    );
    assert!(
        piped.contains("agy-student        agy        10   READY              unverified    unknown                      never                0        Student"),
        "redirected row drifted:\n{piped}"
    );

    let json = env.run_ok(&["ls", "--json"]);
    let parsed: serde_json::Value = serde_json::from_str(&json).expect("json");
    assert_eq!(parsed["accounts"][0]["id"], "agy-student");
    assert!(parsed["quota"].is_array());
}

#[cfg(unix)]
#[test]
fn filtered_empty_and_auth_have_specific_hints() {
    let env = TestEnv::new();
    let Some((_, empty_80)) = run_pty_cmd(&env, &["ls"], 80, 24, None) else {
        return;
    };
    assert!(
        empty_80.contains("import --dry-run") && empty_80.contains("add"),
        "unfiltered empty TTY must suggest import --dry-run and add:\n{empty_80}"
    );

    env.run_ok(&["add", "agy", "work", "--no-login"]);
    let (_, filtered_80) = run_pty_cmd(&env, &["ls", "codex"], 80, 24, None).expect("pty filtered");
    assert!(
        filtered_80.contains("codex")
            && filtered_80.contains("import --dry-run")
            && filtered_80.contains("add codex"),
        "filtered empty TTY missing specific codex hints:\n{filtered_80}"
    );

    env.run_ok(&["add", "claude", "claude-auth", "--no-login"]);
    let state = serde_json::json!({
        "statuses": [{
            "account_id": "claude-auth",
            "last_probed_at": "2026-12-01T10:00:00Z",
            "last_probe_error": { "kind": "authentication", "message": "session expired" }
        }]
    });
    let state_dir = env.dir.path().join("state/toly");
    fs::create_dir_all(&state_dir).expect("state dir");
    fs::write(state_dir.join("state.json"), state.to_string()).expect("write state");

    for (w, h) in [(80, 24), (120, 40), (200, 55)] {
        let (code, auth_out) = run_pty_cmd(&env, &["ls"], w, h, None).expect("pty auth");
        assert_eq!(code, 0);
        assert!(
            auth_out.contains("AUTH") && auth_out.contains("toly login claude-auth"),
            "auth hint missing at {w}x{h}:\n{auth_out}"
        );
    }
}
