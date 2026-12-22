use super::view::{HandoffFrame, SummaryFrame};
use super::*;
use crate::tui::snapshots::assert_snapshot;
use crate::tui::theme::Theme;
use crate::tui::view::render_backdrop;
use chrono::TimeDelta;
use ratatui::Terminal;
use ratatui::backend::TestBackend;
use toly_core::{AccountStatus, ModelBucket, QuotaWindow, RemainingPercent};
use toly_mascot::{ColorMode, Mascot, Motion};

/// Fixed instant, so that countdowns do not change between runs.
const NOW: &str = "2026-01-15T12:00:00Z";
/// Minutes until the limited account of the fixtures is available again.
const RESET_MINUTES: i64 = 299;
/// Status of an agent that fails.
const FAILURE: i32 = 7;
/// Length of the fixture session.
const TOOK: Duration = Duration::from_secs(42 * 60 + 10);

fn now() -> DateTime<Utc> {
    NOW.parse().expect("instant")
}

fn id(raw: &str) -> AccountId {
    raw.parse().expect("id")
}

fn limit(account: &str) -> Limit {
    Limit {
        account: id(account),
        resets_at: now() + TimeDelta::minutes(RESET_MINUTES),
    }
}

/// A run that launched `accounts` of which `limited` hit a limit.
/// A run on `account` that ended with `code`, at a limit when `limited`.
fn ended(account: &str, limited: bool, code: i32) -> SessionEnd {
    SessionEnd {
        asked: "claude".to_owned(),
        record: SessionRecord {
            launch: Some((id(account), ProviderKind::Claude)),
            limit: limited.then(|| limit(account)),
        },
        result: Ok(AgentExit::from_code(code)),
        took: TOOK,
    }
}

#[test]
fn a_run_is_judged_by_how_its_last_agent_ended() {
    let completed = ended("work", false, 0);
    assert_eq!(completed.outcome(), Outcome::Completed);
    assert_eq!(completed.headline(), "claude exited normally");
    assert_eq!(completed.explanation(), Vec::<String>::new());

    let failed = ended("work", false, FAILURE);
    assert_eq!(failed.outcome(), Outcome::Failed(FAILURE));
    assert_eq!(failed.headline(), "claude exited with status 7");

    let limited = ended("work", true, FAILURE);
    assert_eq!(limited.outcome(), Outcome::RateLimited);
    assert_eq!(limited.explanation(), Vec::<String>::new());
}

#[test]
fn a_run_that_toly_could_not_carry_out_reports_why() {
    let mut end = ended("work", false, 0);
    end.record.launch = None;
    end.result = Err("no available account".to_owned());

    assert_eq!(end.headline(), "claude did not start");
    assert_eq!(end.explanation(), ["no available account"]);
}

#[test]
fn going_home_is_what_the_summary_offers_first_and_what_escape_does() {
    for end in [
        ended("work", false, 0),
        ended("work", true, FAILURE),
        ended("work", false, FAILURE),
    ] {
        let mut state = SummaryState::default();
        assert_eq!(
            state.handle_key(KeyCode::Enter, &end),
            Some(SummaryAction::Home)
        );
        assert_eq!(state.handle_key(KeyCode::Down, &end), None);
        assert_eq!(
            state.handle_key(KeyCode::Esc, &end),
            Some(SummaryAction::Home)
        );
        assert_eq!(
            state.handle_key(KeyCode::Enter, &end),
            Some(SummaryAction::RunAgain)
        );
    }
}

#[test]
fn the_third_choice_opens_the_account_worth_a_look() {
    let mut state = SummaryState::default();
    let end = ended("work", true, FAILURE);
    state.handle_key(KeyCode::Down, &end);
    state.handle_key(KeyCode::Down, &end);
    // Left/Right do nothing on a single-column Summary action list, and Down clamps.
    state.handle_key(KeyCode::Right, &end);
    state.handle_key(KeyCode::Down, &end);

    assert_eq!(SummaryState::actions(&end)[2].0, "View cooldown (work)");
    assert_eq!(
        state.handle_key(KeyCode::Enter, &end),
        Some(SummaryAction::Accounts(Some(id("work"))))
    );
}

fn draw(render: impl FnOnce(&mut ratatui::Frame<'_>, &Theme, Mascot)) -> String {
    let theme = Theme::default();
    let mascot = Mascot::new(Motion::Off, ColorMode::TrueColor);
    let mut terminal = Terminal::new(TestBackend::new(80, 24)).expect("test terminal");
    terminal
        .draw(|frame| {
            if render_backdrop(frame, &theme) {
                render(frame, &theme, mascot);
            }
        })
        .expect("draw");
    let lines: Vec<String> = terminal
        .backend()
        .buffer()
        .content()
        .chunks(80)
        .map(|row| {
            let line: String = row.iter().map(ratatui::buffer::Cell::symbol).collect();
            line.trim_end().to_owned()
        })
        .collect();
    format!("{}\n", lines.join("\n"))
}

#[test]
fn the_handoff_names_the_agent_and_the_account() {
    let account = id("claude-work");
    assert_snapshot(
        "run-handoff",
        &draw(|frame, theme, mascot| {
            HandoffFrame {
                theme,
                mascot,
                asked: "claude",
                account: &account,
                elapsed: Duration::ZERO,
            }
            .render(frame);
        }),
    );
}

fn summary(end: &SessionEnd, status: Option<&AccountStatus>, checking: bool) -> String {
    let _tz = super::view::TestUtcOffsetGuard::set(0);
    let state = SummaryState::default();
    draw(|frame, theme, mascot| {
        SummaryFrame {
            state: &state,
            end,
            theme,
            mascot,
            status,
            checking,
            next_run: Some((ProviderKind::Claude, id("claude-home"))),
            now: now(),
            elapsed: Duration::ZERO,
        }
        .render(frame);
    })
}

#[test]
fn the_summary_of_a_finished_run_shows_the_quota_left() {
    let mut status = AccountStatus::empty(id("claude-home"));
    status.last_probed_at = Some(now());
    status.windows.push(QuotaWindow {
        window_name: "5h".to_owned(),
        bucket: ModelBucket::default_bucket(),
        remaining: Some(RemainingPercent::try_from(41).expect("percent")),
        resets_at: None,
        remaining_hundredths: None,
    });
    let end = ended("claude-home", false, 0);
    assert_snapshot(
        "run-summary-completed",
        &summary(&end, Some(&status), false),
    );
}

#[test]
fn the_summary_of_a_limit_shows_the_cooldown() {
    let end = ended("claude-work", true, FAILURE);
    assert_snapshot("run-summary-limit", &summary(&end, None, true));
}

#[test]
fn handoff_has_no_timed_delay() {
    use crate::tui::testing::{ColorCapability, RenderedFrame, Viewport};
    use std::time::Instant;

    let account = id("claude-work");
    let theme = ColorCapability::TrueColor.native_theme();
    let mascot = Mascot::new(Motion::Full, ColorMode::TrueColor);
    for (w, h) in [
        (80u16, 24u16),
        (100, 30),
        (120, 40),
        (140, 45),
        (200, 55),
        (235, 55),
        (300, 60),
    ] {
        let frame = RenderedFrame::draw(Viewport::new(w, h), |frame| {
            HandoffFrame {
                theme: &theme,
                mascot,
                asked: "claude",
                account: &account,
                elapsed: Duration::ZERO,
            }
            .render(frame);
        });
        frame.assert_bounds();
        frame.assert_footer_at(h - 1, &[]);
        let text = frame.text();
        assert!(!text.contains('╭'), "no box border at {w}x{h}:\n{text}");
        assert!(text.contains("claude-work"), "{text}");
    }

    let mut term = FakeTerminal::new();
    let mut host = FakeLaunchHost::completed(account.clone());
    let handoff = flow::Handoff {
        asked: "claude".to_owned(),
        account: Some(account.clone()),
        request: crate::run::routing::RunRequest::on_account(account),
    };
    let start = Instant::now();
    let end = flow::run_session_with(&mut term, flow::Look { theme, mascot }, &mut host, handoff)
        .expect("session");
    assert!(
        start.elapsed() < Duration::from_millis(150),
        "handoff must not sleep for timed animation (took {:?})",
        start.elapsed()
    );
    assert_eq!(end.outcome(), Outcome::Completed);
    assert_eq!(term.draws_while_released, 0);
}

#[test]
fn no_dashboard_draw_while_child_owns_terminal() {
    let account = id("claude-work");
    let mut term = FakeTerminal::new();
    let mut host = FakeLaunchHost::completed(account.clone());
    let handoff = flow::Handoff {
        asked: "claude".to_owned(),
        account: Some(account.clone()),
        request: crate::run::routing::RunRequest::on_account(account),
    };
    let _ = flow::run_session_with(
        &mut term,
        flow::Look {
            theme: Theme::default(),
            mascot: Mascot::new(Motion::Off, ColorMode::TrueColor),
        },
        &mut host,
        handoff,
    )
    .expect("session");
    assert_eq!(term.draws_while_released, 0);
    assert_eq!(term.events, vec!["draw", "release", "reclaim", "discard"]);
    assert!(term.held);
}

#[test]
fn error_and_interrupt_restore_terminal() {
    let account = id("claude-work");
    let look = flow::Look {
        theme: Theme::default(),
        mascot: Mascot::new(Motion::Off, ColorMode::TrueColor),
    };

    // Spawn error restores terminal and reports Outcome::Error.
    let mut err_term = FakeTerminal::new();
    let mut err_host = FakeLaunchHost::error("spawn failed: missing binary");
    let err_end = flow::run_session_with(
        &mut err_term,
        look,
        &mut err_host,
        flow::Handoff {
            asked: "claude".to_owned(),
            account: Some(account.clone()),
            request: crate::run::routing::RunRequest::on_account(account.clone()),
        },
    )
    .expect("error captured in SessionEnd");
    assert!(matches!(err_end.outcome(), Outcome::Error(ref msg) if msg.contains("spawn failed")));
    assert!(err_term.held);
    assert_eq!(
        err_term.events,
        vec!["draw", "release", "reclaim", "discard"]
    );

    // Signal / interrupt (e.g., Ctrl-C to child, exit 130) clears pending interrupt and restores terminal.
    let mut sig_term = FakeTerminal::new();
    let mut sig_host = FakeLaunchHost::signal_interrupt(account.clone());
    let sig_end = flow::run_session_with(
        &mut sig_term,
        look,
        &mut sig_host,
        flow::Handoff {
            asked: "claude".to_owned(),
            account: Some(account.clone()),
            request: crate::run::routing::RunRequest::on_account(account),
        },
    )
    .expect("signal captured in SessionEnd");
    assert_eq!(sig_end.outcome(), Outcome::Failed(130));
    assert!(sig_term.held);
    assert!(!crate::run::session::INTERRUPTS.pending());
}

#[test]
fn declined_paid_use_spawns_nothing() {
    let account = id("claude-work");
    let mut term = FakeTerminal::new();
    let mut host = FakeLaunchHost::declined_paid(account.clone());
    let end = flow::run_session_with(
        &mut term,
        flow::Look {
            theme: Theme::default(),
            mascot: Mascot::new(Motion::Off, ColorMode::TrueColor),
        },
        &mut host,
        flow::Handoff {
            asked: "claude".to_owned(),
            account: Some(account.clone()),
            request: crate::run::routing::RunRequest::on_account(account),
        },
    )
    .expect("declined paid use returns SessionEnd");
    assert_eq!(host.spawned_children, 0);
    assert!(end.record.launch.is_none());
    assert!(matches!(end.outcome(), Outcome::Error(ref msg) if msg.contains("paid usage")));
    assert!(term.held);
    assert_eq!(term.draws_while_released, 0);
}

struct FakeTerminal {
    held: bool,
    draws_while_released: usize,
    events: Vec<&'static str>,
}

impl FakeTerminal {
    fn new() -> Self {
        Self {
            held: true,
            draws_while_released: 0,
            events: Vec::new(),
        }
    }
}

impl crate::tui::terminal::TerminalSession for FakeTerminal {
    fn draw_frame(&mut self, render: impl FnOnce(&mut ratatui::Frame<'_>)) -> anyhow::Result<()> {
        if !self.held {
            self.draws_while_released += 1;
        }
        self.events.push("draw");
        let mut terminal = Terminal::new(TestBackend::new(80, 24)).expect("test terminal");
        terminal.draw(render).expect("draw");
        Ok(())
    }

    fn release(&mut self) {
        self.held = false;
        self.events.push("release");
    }

    fn reclaim(&mut self) -> anyhow::Result<()> {
        self.held = true;
        self.events.push("reclaim");
        Ok(())
    }

    fn discard_typed_ahead(&mut self) -> anyhow::Result<()> {
        self.events.push("discard");
        Ok(())
    }
}

enum FakeOutcome {
    Completed(AccountId),
    Error(&'static str),
    Interrupt(AccountId),
    DeclinedPaid(AccountId),
}

struct FakeLaunchHost {
    outcome: FakeOutcome,
    spawned_children: usize,
}

impl FakeLaunchHost {
    fn completed(account: AccountId) -> Self {
        Self {
            outcome: FakeOutcome::Completed(account),
            spawned_children: 0,
        }
    }

    fn error(msg: &'static str) -> Self {
        Self {
            outcome: FakeOutcome::Error(msg),
            spawned_children: 0,
        }
    }

    fn signal_interrupt(account: AccountId) -> Self {
        Self {
            outcome: FakeOutcome::Interrupt(account),
            spawned_children: 0,
        }
    }

    fn declined_paid(account: AccountId) -> Self {
        Self {
            outcome: FakeOutcome::DeclinedPaid(account),
            spawned_children: 0,
        }
    }
}

impl crate::tui::run::Host for FakeLaunchHost {
    fn accounts(&self) -> &[toly_core::AccountConfig] {
        &[]
    }
    fn routes(&self, _: &toly_store::RuntimeState) -> Vec<crate::run::agents::AgentRoute> {
        Vec::new()
    }
    fn set_enabled(&mut self, _: &AccountId, _: bool) -> anyhow::Result<()> {
        unreachable!()
    }
    fn edit_account(
        &mut self,
        _: &AccountId,
        _: Option<&AccountId>,
        _: Option<toly_core::AccountLabel>,
        _: Option<toly_core::Priority>,
    ) -> anyhow::Result<()> {
        unreachable!()
    }
    fn profile_size(&self, _: &AccountId) -> Option<crate::tui::FolderSize> {
        None
    }
    fn remove_account(&mut self, _: &AccountId, _: bool) -> anyhow::Result<()> {
        unreachable!()
    }
    fn add_preview(&self, _: ProviderKind, _: Option<&AccountId>) -> crate::tui::AddPreview {
        unreachable!()
    }
    fn add_account(&mut self, _: crate::ops::account::NewAccount) -> anyhow::Result<AccountId> {
        unreachable!()
    }
    fn import_candidates(&self) -> Vec<crate::ops::import::ImportCandidate> {
        Vec::new()
    }
    fn import(
        &mut self,
        _: Vec<ProviderKind>,
    ) -> anyhow::Result<Vec<crate::ops::import::Imported>> {
        unreachable!()
    }
    fn routing(&mut self, _: &toly_store::RuntimeState) -> anyhow::Result<crate::tui::RoutingView> {
        unreachable!()
    }
    fn set_routing(&mut self, _: crate::tui::RoutingChange) -> anyhow::Result<()> {
        unreachable!()
    }
    fn describe_project(&self) -> (String, String, Vec<toly_core::ChainName>) {
        ("~/demo".to_owned(), "most-quota".to_owned(), Vec::new())
    }
    fn preferences(&mut self) -> anyhow::Result<crate::tui::Preferences> {
        unreachable!()
    }
    fn set_preference(
        &mut self,
        _: crate::tui::PreferenceChange,
    ) -> anyhow::Result<crate::tui::UiOptions> {
        unreachable!()
    }
    fn calibrate_autocompact(
        &mut self,
        _: toly_core::AutocompactPreset,
    ) -> anyhow::Result<crate::ops::autocompact::CalibrationApplyOutcome> {
        unreachable!()
    }
    fn finish_setup(&mut self) -> anyhow::Result<()> {
        Ok(())
    }
    fn release_check_job(&self) -> crate::tui::ReleaseCheckJob {
        Box::new(|| unreachable!())
    }
    fn update(&mut self, _: &str) -> crate::tui::UpdateOutcome {
        unreachable!()
    }
    fn doctor(&mut self) -> anyhow::Result<Vec<crate::doctor::CheckItem>> {
        Ok(Vec::new())
    }
    fn profile_of(&self, _: &toly_core::AccountConfig) -> String {
        String::new()
    }
    fn plan(
        &self,
        _: &crate::run::routing::RunRequest,
        _: &toly_store::RuntimeState,
    ) -> anyhow::Result<crate::run::decision::RunPlan> {
        unreachable!()
    }
    fn run_agent(
        &mut self,
        _: &crate::run::routing::RunRequest,
        observer: &mut dyn crate::run::observer::RunObserver,
    ) -> anyhow::Result<AgentExit> {
        match &self.outcome {
            FakeOutcome::Completed(account) => {
                let selection = crate::run::decision::Selection {
                    account: toly_core::AccountConfig::new(
                        account.clone(),
                        ProviderKind::Claude,
                        "Work".parse().expect("label"),
                    ),
                    bucket: ModelBucket::default_bucket(),
                    reason: crate::run::decision::SelectionReason::Policy,
                };
                observer.launching(&selection);
                self.spawned_children += 1;
                Ok(AgentExit::SUCCESS)
            }
            FakeOutcome::Error(msg) => anyhow::bail!("{msg}"),
            FakeOutcome::Interrupt(account) => {
                let selection = crate::run::decision::Selection {
                    account: toly_core::AccountConfig::new(
                        account.clone(),
                        ProviderKind::Claude,
                        "Work".parse().expect("label"),
                    ),
                    bucket: ModelBucket::default_bucket(),
                    reason: crate::run::decision::SelectionReason::Policy,
                };
                observer.launching(&selection);
                self.spawned_children += 1;
                crate::run::session::INTERRUPTS.record();
                Ok(AgentExit::from_code(130))
            }
            FakeOutcome::DeclinedPaid(account) => {
                let question = crate::run::paid_usage::PaidQuestion {
                    account: account.clone(),
                    offer: toly_core::PaidUsageOffer {
                        reading: toly_core::MetricReading::Credits {
                            balance: Some("10.00".to_owned()),
                            unlimited: false,
                        },
                        resets_at: None,
                    },
                };
                let _accepted = observer.confirm_paid_usage(&question)?;
                anyhow::bail!("'{account}' was not launched: paid usage was not accepted");
            }
        }
    }
    fn login(&mut self, _: &AccountId) -> anyhow::Result<()> {
        unreachable!()
    }
    fn cwd(&self) -> &std::path::Path {
        std::path::Path::new(".")
    }
    fn sessions_job(
        &self,
        _: &toly_store::RuntimeState,
        _: &crate::ops::sessions::SessionFilter,
    ) -> crate::tui::run::SessionsJob {
        unreachable!()
    }
    fn probe_job(&self, _: Option<&AccountId>) -> crate::tui::probe::ProbeJob {
        unreachable!()
    }
}

#[test]
fn summary_matches_prototype_responsive_layout_without_box_or_subtext() {
    let mut status = AccountStatus::empty(id("viviane"));
    status.last_probed_at = Some(now() - TimeDelta::minutes(5));
    status.windows.push(QuotaWindow {
        window_name: "5h".to_owned(),
        bucket: "gemini".parse().expect("bucket"),
        remaining: Some(RemainingPercent::try_from(100).expect("percent")),
        resets_at: Some(now() + TimeDelta::minutes(3)),
        remaining_hundredths: None,
    });

    let completed = SessionEnd {
        asked: "agy".to_owned(),
        record: SessionRecord {
            launch: Some((id("viviane"), ProviderKind::Agy)),
            limit: None,
        },
        result: Ok(AgentExit::SUCCESS),
        took: Duration::from_secs(18 * 60 + 42),
    };
    let limited = ended("viviane", true, FAILURE);
    let theme = Theme::default();
    let mascot = Mascot::new(Motion::Off, ColorMode::TrueColor);
    let state = SummaryState::default();

    for (cols, rows) in [(80u16, 24u16), (120, 40), (200, 55)] {
        let mut terminal = Terminal::new(TestBackend::new(cols, rows)).expect("terminal");
        terminal
            .draw(|frame| {
                SummaryFrame {
                    state: &state,
                    end: &completed,
                    theme: &theme,
                    mascot,
                    status: Some(&status),
                    checking: false,
                    next_run: None,
                    now: now(),
                    elapsed: Duration::ZERO,
                }
                .render(frame);
            })
            .expect("draw");
        let text: String = terminal
            .backend()
            .buffer()
            .content()
            .chunks(usize::from(cols))
            .map(|row| {
                row.iter()
                    .map(ratatui::buffer::Cell::symbol)
                    .collect::<String>()
                    .trim_end()
                    .to_owned()
            })
            .collect::<Vec<_>>()
            .join("\n");
        assert!(
            !text.contains("toly > Session ended") && !text.contains('\u{256d}'),
            "legacy bordered frame must be removed at {cols}x{rows}:\n{text}"
        );
        assert!(
            text.contains("Run completed")
                && text.contains("Antigravity on viviane")
                && text.contains("Exit 0")
                && text.contains("18m 42s")
                && text.contains("Quota windows")
                && text.contains("Back to Launch")
                && text.contains("Run again")
                && text.contains("View account"),
            "missing prototype Summary elements at {cols}x{rows}:\n{text}"
        );
        assert!(
            !text.contains('\u{00b7}'),
            "middle dot forbidden at {cols}x{rows}:\n{text}"
        );
    }

    let limit_rendered = summary(&limited, Some(&status), false);
    assert!(
        limit_rendered.contains("Rate limited")
            && limit_rendered.contains("Account cooling down")
            && limit_rendered.contains("View cooldown")
            && !limit_rendered.contains("Nothing else was started"),
        "rate limit summary mismatch:\n{limit_rendered}"
    );
}

#[test]
fn summary_table_of_sizes_invariants() {
    use crate::tui::testing::{ColorCapability, RenderedFrame, Viewport};

    let mut status = AccountStatus::empty(id("viviane"));
    status.last_probed_at = Some(now() - TimeDelta::minutes(5));
    status.windows.push(QuotaWindow {
        window_name: "5h".to_owned(),
        bucket: "gemini".parse().expect("bucket"),
        remaining: Some(RemainingPercent::try_from(100).expect("percent")),
        resets_at: Some(now() + TimeDelta::minutes(3)),
        remaining_hundredths: None,
    });
    let completed = SessionEnd {
        asked: "agy".to_owned(),
        record: SessionRecord {
            launch: Some((id("viviane"), ProviderKind::Agy)),
            limit: None,
        },
        result: Ok(AgentExit::SUCCESS),
        took: Duration::from_secs(18 * 60 + 42),
    };
    let theme = ColorCapability::Monochrome.native_theme();
    let mascot = Mascot::new(Motion::Off, ColorMode::Monochrome);
    let state = SummaryState::default();

    for (w, h) in [
        (80u16, 24u16),
        (100, 30),
        (120, 40),
        (140, 45),
        (200, 55),
        (235, 55),
        (300, 60),
    ] {
        let frame = RenderedFrame::draw(Viewport::new(w, h), |frame| {
            SummaryFrame {
                state: &state,
                end: &completed,
                theme: &theme,
                mascot,
                status: Some(&status),
                checking: false,
                next_run: None,
                now: now(),
                elapsed: Duration::ZERO,
            }
            .render(frame);
        });
        frame.assert_bounds();
        frame.assert_monochrome();
        frame.assert_footer_at(
            h - 1,
            &["Enter Back to Launch", "Esc Back", "/ Menu", "? Help"],
        );
        let rows = frame.rows();
        if w >= 120 {
            let hdr_row = rows
                .iter()
                .find(|r| r.contains("Window") && r.contains("Reset (local)"))
                .expect("Quota windows table header");
            let right_edge = hdr_row.trim_end().chars().count();
            assert!(
                right_edge + 2 >= usize::from(w - 2),
                "Summary table right edge {right_edge} short of {} at {w}x{h}:\n{hdr_row}",
                w - 2
            );
        }
    }
}

#[test]
fn summary_back_is_default() {
    let end = ended("claude-work", false, 0);
    let mut state = SummaryState::default();
    assert_eq!(state.selected(), 0);
    assert_eq!(
        state.handle_key(KeyCode::Enter, &end),
        Some(SummaryAction::Home)
    );
    assert_eq!(
        state.handle_key(KeyCode::Esc, &end),
        Some(SummaryAction::Home)
    );

    let rendered = summary(&end, None, false);
    assert!(
        rendered.contains("▸ Back to Launch"),
        "Back to Launch must be focused by default:\n{rendered}"
    );
    assert!(
        rendered.contains("Run Claude Code again on claude-home"),
        "Run again must name next candidate:\n{rendered}"
    );
    assert!(
        rendered.contains("View account (claude-work)"),
        "View account must identify account just used:\n{rendered}"
    );
}

#[test]
fn limit_records_cooldown_without_relaunch() {
    let end = ended("claude-work", true, FAILURE);
    let mut status = AccountStatus::empty(id("claude-work"));
    status.set_probe_failure(toly_core::ProbeFailure::other("probe timed out"));
    let rendered = summary(&end, Some(&status), false);
    assert!(
        rendered.contains("Account cooling down"),
        "expected saved cooldown notice:\n{rendered}"
    );
    assert!(
        rendered.contains("Run Claude Code again on claude-home"),
        "expected named next candidate:\n{rendered}"
    );
    assert!(
        rendered.contains("View cooldown (claude-work)"),
        "expected cooldown account identifier:\n{rendered}"
    );
    assert!(
        rendered.contains("probe timed out"),
        "expected quota error on summary:\n{rendered}"
    );
}

#[test]
fn run_summary_error_golden_and_all_sizes() {
    use crate::tui::testing::{ColorCapability, RenderedFrame, SELECTION_MARKER, Viewport};

    let _tz = super::view::TestUtcOffsetGuard::set(0);
    let mut error_end = ended("claude-work", false, 0);
    error_end.record.launch = None;
    error_end.result = Err("spawn failed: claude binary not found".to_owned());

    let state = SummaryState::default();
    let true_theme = ColorCapability::TrueColor.native_theme();
    let mono_theme = ColorCapability::Monochrome.native_theme();
    let mascot = Mascot::new(Motion::Off, ColorMode::TrueColor);

    for (w, h) in [
        (80u16, 24u16),
        (100, 30),
        (120, 40),
        (140, 45),
        (200, 55),
        (235, 55),
        (300, 60),
    ] {
        for (cap, theme) in [
            (ColorCapability::TrueColor, &true_theme),
            (ColorCapability::Monochrome, &mono_theme),
        ] {
            let frame = RenderedFrame::draw(Viewport::new(w, h), |frame| {
                SummaryFrame {
                    state: &state,
                    end: &error_end,
                    theme,
                    mascot,
                    status: None,
                    checking: false,
                    next_run: None,
                    now: now(),
                    elapsed: Duration::ZERO,
                }
                .render(frame);
            });
            frame.assert_bounds();
            frame.assert_color_capability(cap);
            frame.assert_footer_at(
                h - 1,
                &["Enter Back to Launch", "Esc Back", "/ Menu", "? Help"],
            );
            frame.assert_unique_marker(SELECTION_MARKER);
            let text = frame.single_spaced_text();
            assert!(!text.contains('\u{00b7}'), "no middot at {w}x{h}");
            let flat = text.split_whitespace().collect::<Vec<_>>().join(" ");
            assert!(
                flat.contains("spawn failed: claude binary not found"),
                "error text missing at {w}x{h}:\n{text}"
            );
        }
    }

    let laptop = RenderedFrame::draw(Viewport::LAPTOP, |frame| {
        SummaryFrame {
            state: &state,
            end: &error_end,
            theme: &true_theme,
            mascot,
            status: None,
            checking: false,
            next_run: None,
            now: now(),
            elapsed: Duration::ZERO,
        }
        .render(frame);
    });
    laptop.assert_snapshot("run-summary-error");
}
