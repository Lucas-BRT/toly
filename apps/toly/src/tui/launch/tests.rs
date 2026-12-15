use super::view::{HandoffFrame, SummaryFrame};
use super::*;
use crate::tui::snapshots::{assert_centred, assert_snapshot};
use crate::tui::theme::Theme;
use crate::tui::view::render_backdrop;
use chrono::TimeDelta;
use ratatui::Terminal;
use ratatui::backend::TestBackend;
use toly_core::{AccountStatus, ModelBucket, QuotaWindow, RemainingPercent};
use toly_mascot::{ColorMode, Mascot, Motion};

/// First screen row of the handoff sprite.
const SPRITE_TOP: usize = 6;
/// Fewer painted cells than this are a sliver, not an armadillo.
const BALL_CELLS: usize = 20;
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

    assert_eq!(SummaryState::actions(&end)[2].0, "View cooldown");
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

/// Painted cells of the sprite's rows, as `(count, leftmost column)`.
fn handoff_sprite(elapsed: Duration) -> (usize, Option<usize>) {
    let account = id("claude-work");
    let theme = Theme::default();
    let mascot = Mascot::new(Motion::Full, ColorMode::TrueColor);
    let mut terminal = Terminal::new(TestBackend::new(80, 24)).expect("test terminal");
    terminal
        .draw(|frame| {
            HandoffFrame {
                theme: &theme,
                mascot,
                asked: "claude",
                account: &account,
                elapsed,
            }
            .render(frame);
        })
        .expect("draw");
    let painted: Vec<usize> = terminal
        .backend()
        .buffer()
        .content()
        .chunks(80)
        .skip(SPRITE_TOP)
        .take(usize::from(toly_mascot::SPRITE_ROWS))
        .flat_map(|row| {
            row.iter()
                .enumerate()
                .skip(1)
                .take(78)
                .filter(|(_, cell)| cell.symbol() != " ")
                .map(|(column, _)| column)
        })
        .collect();
    (painted.len(), painted.into_iter().min())
}

#[test]
fn the_armadillo_is_seen_rolling_away_for_the_whole_handoff() {
    let moments: Vec<_> = (0..=flow::HANDOFF.as_millis())
        .step_by(50)
        .map(|millis| handoff_sprite(Duration::from_millis(u64::try_from(millis).expect("ms"))))
        .collect();

    for (cells, _) in &moments {
        assert!(*cells >= BALL_CELLS, "{moments:?}");
    }
    let columns: Vec<_> = moments
        .iter()
        .map(|(_, column)| column.expect("seen"))
        .collect();
    assert!(columns.first() > columns.last(), "{columns:?}");
}

/// Rows of a run screen at the minimum size, above its footer rule.
const RUN_ROWS: std::ops::Range<usize> = 1..21;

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
fn the_screens_of_a_run_stay_in_the_middle_of_a_large_terminal() {
    let mascot = Mascot::new(Motion::Off, ColorMode::TrueColor);
    let account = id("claude-work");
    assert_centred(RUN_ROWS, |frame, theme| {
        HandoffFrame {
            theme,
            mascot,
            asked: "claude",
            account: &account,
            elapsed: Duration::ZERO,
        }
        .render(frame);
    });
}
