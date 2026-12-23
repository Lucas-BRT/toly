//! The command line, run as a program against a temporary home.

mod accounts;
mod dry_run;
mod install;
mod probing;
mod quota;
mod run;
mod shell;
mod support;
mod telemetry;

use crate::support::TestEnv;

fn assert_bounded_lines(text: &str, max_cols: usize, label: &str) {
    let lines: Vec<&str> = text.lines().collect();
    assert!(!lines.is_empty(), "{label}: output must not be empty");
    let blank = lines.iter().filter(|l| l.trim().is_empty()).count();
    assert!(
        blank * 3 <= lines.len().max(3),
        "{label}: too many blank lines ({blank}/{}):\n{text}",
        lines.len()
    );
    for line in &lines {
        assert!(
            line.chars().count() <= max_cols,
            "{label}: line exceeds {max_cols} columns ({} chars): {line:?}",
            line.chars().count()
        );
    }
}

#[test]
fn top_help_leads_with_launch_and_preview() {
    let env = TestEnv::new();
    for (cols, rows) in [(80usize, 24usize), (120, 40), (200, 55)] {
        let out = env
            .command()
            .env("NO_COLOR", "1")
            .env("COLUMNS", cols.to_string())
            .env("LINES", rows.to_string())
            .arg("--help")
            .output()
            .expect("spawn toly --help");
        assert!(out.status.success(), "{cols}x{rows}: {out:?}");
        assert!(
            out.stderr.is_empty(),
            "piped --help stderr must be empty: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        let text = String::from_utf8(out.stdout).expect("utf8 stdout");
        let first_line = text.lines().next().unwrap_or_default();
        assert_eq!(
            first_line, "Choose an available account and start your coding agent.",
            "top --help must lead with launch summary at {cols}x{rows}:\n{text}"
        );
        for required in [
            "toly",
            "where claude",
            "run claude",
            "resume --last",
            "Probe quota",
            "Account",
            "Agent",
            "Policy",
            "run",
            "where",
            "resume",
            "ls",
            "probe",
            "doctor",
            "config",
        ] {
            assert!(
                text.contains(required),
                "top --help at {cols}x{rows} missing {required:?}:\n{text}"
            );
        }
        assert!(
            text.contains("terminal") && text.contains("piped"),
            "examples must explain bare toly TTY vs pipe behavior:\n{text}"
        );
        assert_bounded_lines(&text, cols.max(80), &format!("top --help {cols}x{rows}"));
    }

    let run_help = env
        .command()
        .env("NO_COLOR", "1")
        .env("COLUMNS", "80")
        .args(["run", "--help"])
        .output()
        .expect("spawn toly run --help");
    assert!(run_help.status.success(), "{run_help:?}");
    let run_text = String::from_utf8(run_help.stdout).expect("utf8");
    for term in ["Account", "Agent", "Model", "Policy", "Probe quota"] {
        assert!(
            run_text.contains(term),
            "run --help missing consistent term {term:?}:\n{run_text}"
        );
    }
}

#[test]
fn aliases_and_hidden_flags_still_parse() {
    let env = TestEnv::new();
    env.run_ok(&["add", "claude", "claude-main", "--no-login"]);

    for alias in ["r", "x"] {
        let out = env
            .command()
            .env("NO_COLOR", "1")
            .args([alias, "claude", "--dry-run"])
            .output()
            .expect("run alias");
        assert!(out.status.success(), "alias {alias} failed: {out:?}");
        let stdout = String::from_utf8(out.stdout).expect("utf8");
        assert!(
            stdout.contains("account: claude-main"),
            "alias {alias} dry-run output unexpected: {stdout}"
        );
    }

    let hidden_flag = env
        .command()
        .env("NO_COLOR", "1")
        .args(["run", "claude", "--no-failover", "--dry-run"])
        .output()
        .expect("run --no-failover");
    assert!(
        hidden_flag.status.success(),
        "--no-failover must still parse: {hidden_flag:?}"
    );

    let hidden_sub = env
        .command()
        .env("NO_COLOR", "1")
        .args(["__has-account", "claude"])
        .output()
        .expect("__has-account");
    assert!(hidden_sub.status.success(), "{hidden_sub:?}");
    assert_eq!(String::from_utf8_lossy(&hidden_sub.stdout).trim(), "true");

    let top_help = env.run_ok(&["--help"]);
    for hidden in ["cooldown", "migrate", "__check-update", "__has-account"] {
        assert!(
            !top_help
                .lines()
                .any(|line| line.trim_start().starts_with(&format!("{hidden} "))),
            "hidden subcommand {hidden:?} leaked into --help:\n{top_help}"
        );
    }
    let run_help = env.run_ok(&["run", "--help"]);
    assert!(
        !run_help.contains("--no-failover"),
        "hidden --no-failover leaked into run --help:\n{run_help}"
    );
}

#[test]
fn unknown_target_gives_next_step() {
    let env = TestEnv::new();
    for (cols, target) in [
        (80usize, "no-such-target"),
        (120, "bad\x1b[31mtarget"),
        (200, "missing-agent"),
    ] {
        let out = env
            .command()
            .env("NO_COLOR", "1")
            .env("COLUMNS", cols.to_string())
            .args(["run", target])
            .output()
            .expect("spawn unknown target");
        assert!(!out.status.success(), "expected failure for {target:?}");
        assert!(
            out.stdout.is_empty(),
            "unknown target error must leave stdout empty: {}",
            String::from_utf8_lossy(&out.stdout)
        );
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert!(
            !stderr.contains('\x1b'),
            "stderr must sanitize escape bytes from unknown target: {stderr:?}"
        );
        assert!(
            stderr.contains("toly ls") && stderr.contains("run --help"),
            "unknown target error at {cols} cols must suggest `toly ls` and `toly run --help`: {stderr}"
        );
    }
}

#[test]
fn noninteractive_resume_names_list_command() {
    let env = TestEnv::new();
    env.run_ok(&["add", "claude", "claude-work", "--no-login"]);

    let out = env
        .command()
        .env("NO_COLOR", "1")
        .args(["run", "claude", "--resume"])
        .output()
        .expect("spawn run --resume noninteractive");
    assert!(!out.status.success(), "{out:?}");
    assert!(
        out.stdout.is_empty(),
        "failed noninteractive --resume must not write stdout: {}",
        String::from_utf8_lossy(&out.stdout)
    );
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        stderr.contains("resume --list") && stderr.contains("--resume <SESSION_ID>"),
        "noninteractive --resume error must suggest `resume --list` and passing `--resume <SESSION_ID>`: {stderr}"
    );
}
