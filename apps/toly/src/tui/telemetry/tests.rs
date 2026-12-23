use super::*;
use crate::tui::snapshots::assert_snapshot;
use crate::tui::testing::fixtures::{IsolatedTestPaths, fixed_now};
use crate::tui::testing::{ColorCapability, RenderedFrame, Viewport};
use crate::tui::theme::{Theme, ThemeRole};
use chrono::{Duration, Utc};
use ratatui::style::Modifier;
use toly_core::{
    AccountId, AccountStatus, AutocompactMode, ContextOccupancy, ModelBucket, ProviderKind,
    QuotaWindow, RemainingPercent, SessionTelemetrySummary, SessionTurnPoint, TokenUsage,
};
use toly_store::CompactionEventRecord;

fn sample_turn(turn: u64, usage: TokenUsage, context_tokens: u64) -> SessionTurnPoint {
    SessionTurnPoint {
        turn,
        timestamp: None,
        usage,
        context: Some(ContextOccupancy {
            context_tokens,
            context_window: Some(200_000),
        }),
        compacted: false,
        is_summary_turn: false,
        detail: toly_core::TurnDetail::default(),
    }
}

fn sample_summaries(now: DateTime<Utc>) -> Vec<AccountTelemetrySummary> {
    let usage = TokenUsage {
        uncached_input: 1_000,
        cache_read: 9_000,
        cache_write_5m: 500,
        cache_write_1h: 1_500,
        cache_write_unknown: 0,
        output: 600,
        reasoning_output: 120,
    };
    let latest_context = Some(ContextOccupancy {
        context_tokens: 45_000,
        context_window: Some(200_000),
    });
    vec![AccountTelemetrySummary {
        account_id: "claude-work".parse::<AccountId>().expect("id"),
        provider: ProviderKind::Claude,
        sessions_scanned: 1,
        turns: 4,
        usage,
        latest_context,
        avg_ttft_ms: Some(1_150),
        reported_cost_usd: Some(0.42),
        last_activity: Some(now - Duration::minutes(10)),
        static_overhead: toly_core::StaticContextOverhead::default(),
        recent_sessions: vec![SessionTelemetrySummary {
            session_id: "ses_abc123".to_owned(),
            model: Some("claude-sonnet-5-5".to_owned()),
            last_activity: Some(now - Duration::minutes(10)),
            turns: 4,
            usage,
            latest_context,
            avg_ttft_ms: Some(1_150),
            reported_cost_usd: Some(0.42),
            native_compactions: Vec::new(),
            turn_history: vec![sample_turn(1, usage, 45_000)],
            ..SessionTelemetrySummary::default()
        }],
    }]
}

fn sample_statuses(now: DateTime<Utc>) -> Vec<AccountStatus> {
    let mut status = AccountStatus::empty("claude-work".parse::<AccountId>().expect("id"));
    status.windows.push(QuotaWindow {
        bucket: ModelBucket::default_bucket(),
        window_name: "5h".to_owned(),
        remaining: Some(RemainingPercent::try_from(45).expect("pct")),
        remaining_hundredths: None,
        resets_at: Some(now + Duration::hours(2)),
    });
    vec![status]
}

fn render_frame(
    state: &TelemetryState,
    statuses: &[AccountStatus],
    now: DateTime<Utc>,
    viewport: Viewport,
    capability: ColorCapability,
) -> RenderedFrame {
    let theme = capability.native_theme();
    RenderedFrame::draw(viewport, |frame| {
        TelemetryFrame {
            state,
            statuses,
            now,
            theme: &theme,
        }
        .render(frame, frame.area());
    })
}

fn screen(state: &TelemetryState, statuses: &[AccountStatus], now: DateTime<Utc>) -> String {
    render_frame(
        state,
        statuses,
        now,
        Viewport::MINIMUM,
        ColorCapability::TrueColor,
    )
    .single_spaced_text()
}

fn session_point(
    id: &str,
    model: &str,
    at: DateTime<Utc>,
    turns: u64,
    usage: TokenUsage,
    context: Option<ContextOccupancy>,
    reported_cost_usd: Option<f64>,
) -> SessionTelemetrySummary {
    SessionTelemetrySummary {
        session_id: id.to_owned(),
        model: Some(model.to_owned()),
        last_activity: Some(at),
        turns,
        usage,
        latest_context: context,
        avg_ttft_ms: None,
        reported_cost_usd,
        ..SessionTelemetrySummary::default()
    }
}

fn claude_fixture_summary(now: DateTime<Utc>) -> AccountTelemetrySummary {
    let claude_usage = TokenUsage {
        uncached_input: 20_000,
        cache_read: 120_000,
        cache_write_5m: 10_000,
        output: 10_000,
        ..TokenUsage::default()
    };
    let mut s1 = session_point(
        "ses_c1",
        "claude-sonnet-5-5",
        now - Duration::hours(1),
        8,
        TokenUsage {
            uncached_input: 10_000,
            cache_read: 60_000,
            cache_write_5m: 5_000,
            output: 5_000,
            ..TokenUsage::default()
        },
        Some(ContextOccupancy {
            context_tokens: 60_000,
            context_window: Some(200_000),
        }),
        None,
    );
    s1.avg_ttft_ms = Some(920);
    let s2 = session_point(
        "ses_c2",
        "claude-sonnet-5-5",
        now - Duration::days(2),
        6,
        TokenUsage {
            uncached_input: 6_000,
            cache_read: 40_000,
            cache_write_5m: 3_000,
            output: 3_000,
            ..TokenUsage::default()
        },
        None,
        None,
    );
    let s3 = session_point(
        "ses_c3",
        "claude-opus-5-5",
        now - Duration::days(9),
        4,
        TokenUsage {
            uncached_input: 4_000,
            cache_read: 20_000,
            cache_write_5m: 2_000,
            output: 2_000,
            ..TokenUsage::default()
        },
        None,
        None,
    );
    AccountTelemetrySummary {
        account_id: "claude-work".parse().expect("id"),
        provider: ProviderKind::Claude,
        sessions_scanned: 3,
        turns: 18,
        usage: claude_usage,
        latest_context: s1.latest_context,
        avg_ttft_ms: Some(920),
        reported_cost_usd: None,
        last_activity: Some(now - Duration::hours(1)),
        static_overhead: toly_core::StaticContextOverhead::default(),
        recent_sessions: vec![s1, s2, s3],
    }
}

fn codex_fixture_summary(now: DateTime<Utc>) -> AccountTelemetrySummary {
    let codex_usage = TokenUsage {
        uncached_input: 15_000,
        cache_read: 55_000,
        output: 10_000,
        ..TokenUsage::default()
    };
    AccountTelemetrySummary {
        account_id: "codex-home".parse().expect("id"),
        provider: ProviderKind::Codex,
        sessions_scanned: 2,
        turns: 10,
        usage: codex_usage,
        latest_context: Some(ContextOccupancy {
            context_tokens: 32_000,
            context_window: Some(128_000),
        }),
        avg_ttft_ms: Some(740),
        reported_cost_usd: None,
        last_activity: Some(now - Duration::days(1)),
        static_overhead: toly_core::StaticContextOverhead::default(),
        recent_sessions: vec![
            session_point(
                "ses_x1",
                "gpt-5",
                now - Duration::days(1),
                6,
                TokenUsage {
                    uncached_input: 10_000,
                    cache_read: 35_000,
                    output: 6_000,
                    ..TokenUsage::default()
                },
                None,
                None,
            ),
            session_point(
                "ses_x2",
                "gpt-5",
                now - Duration::days(3),
                4,
                TokenUsage {
                    uncached_input: 5_000,
                    cache_read: 20_000,
                    output: 4_000,
                    ..TokenUsage::default()
                },
                None,
                None,
            ),
        ],
    }
}

fn multi_day_fixture(now: DateTime<Utc>) -> (TelemetryState, Vec<AccountStatus>) {
    let mut store = TelemetryStore::default();
    let summaries = vec![claude_fixture_summary(now), codex_fixture_summary(now)];
    store.record_accounts(&summaries, now);

    let mut state = TelemetryState {
        period: UsagePeriod::Days7,
        ..TelemetryState::default()
    };
    state.set_store(store);
    state.set_summaries(summaries, None);
    state.set_updated_utc(now - Duration::minutes(2));
    state.prepare_for(now);

    (state, sample_statuses(now))
}

#[test]
fn period_change_updates_trend_and_delta() {
    let now = fixed_now();
    let acc: AccountId = "claude-work".parse().expect("id");
    let mut store = TelemetryStore::default();
    let usage_today = TokenUsage {
        uncached_input: 1_000,
        cache_read: 4_000,
        output: 400,
        ..TokenUsage::default()
    };
    let usage_prev = TokenUsage {
        uncached_input: 2_000,
        cache_read: 2_000,
        output: 200,
        ..TokenUsage::default()
    };
    let s_today = SessionTelemetrySummary {
        session_id: "ses_today".to_owned(),
        model: Some("claude-sonnet-5-5".to_owned()),
        last_activity: Some(now - Duration::hours(1)),
        turns: 2,
        usage: usage_today,
        reported_cost_usd: None,
        ..SessionTelemetrySummary::default()
    };
    let s_yesterday = SessionTelemetrySummary {
        session_id: "ses_yesterday".to_owned(),
        model: Some("claude-sonnet-5-5".to_owned()),
        last_activity: Some(now - Duration::days(1)),
        turns: 2,
        usage: usage_prev,
        reported_cost_usd: None,
        ..SessionTelemetrySummary::default()
    };
    let s_older = SessionTelemetrySummary {
        session_id: "ses_older".to_owned(),
        model: Some("claude-sonnet-5-5".to_owned()),
        last_activity: Some(now - Duration::days(10)),
        turns: 3,
        usage: usage_prev,
        reported_cost_usd: None,
        ..SessionTelemetrySummary::default()
    };
    store.record_accounts(
        &[AccountTelemetrySummary {
            account_id: acc,
            provider: ProviderKind::Claude,
            sessions_scanned: 3,
            turns: 7,
            usage: usage_today,
            latest_context: None,
            avg_ttft_ms: None,
            reported_cost_usd: None,
            last_activity: Some(now - Duration::hours(1)),
            recent_sessions: vec![s_today, s_yesterday, s_older],
            static_overhead: toly_core::StaticContextOverhead::default(),
        }],
        now,
    );

    let mut state = TelemetryState::default();
    state.set_store(store);
    state.prepare_for(now);

    let today_screen = screen(&state, &[], now);
    assert!(
        today_screen.contains("Today") && today_screen.contains("Daily tokens"),
        "expected Today context and daily spend trend:\n{today_screen}"
    );

    // Open Period/group controls with `f` and select `Last 7 days`.
    state.handle_key(KeyCode::Char('f'), KeyModifiers::NONE);
    state.handle_key(KeyCode::Down, KeyModifiers::NONE);
    state.handle_key(KeyCode::Enter, KeyModifiers::NONE);
    assert_eq!(state.period, UsagePeriod::Days7);

    let days7_screen = screen(&state, &[], now);
    assert!(
        days7_screen.contains("Last 7 days"),
        "expected Last 7 days context:\n{days7_screen}"
    );
    assert_ne!(
        today_screen, days7_screen,
        "changing period must update totals, deltas, and daily trend"
    );

    // Changing to All time includes the 10-day-old session too.
    state.handle_key(KeyCode::Char('f'), KeyModifiers::NONE);
    state.handle_key(KeyCode::Down, KeyModifiers::NONE);
    state.handle_key(KeyCode::Down, KeyModifiers::NONE);
    state.handle_key(KeyCode::Enter, KeyModifiers::NONE);
    assert_eq!(state.period, UsagePeriod::All);
    let all_screen = screen(&state, &[], now);
    assert!(all_screen.contains("All time"), "{all_screen}");
    assert!(all_screen.contains("Sessions 3"), "{all_screen}");
}

#[test]
fn missing_cache_rate_is_unknown() {
    let now = fixed_now();
    let acc_missing: AccountId = "codex-empty".parse().expect("id");
    let acc_zero: AccountId = "claude-cold".parse().expect("id");

    let mut state = TelemetryState {
        period: UsagePeriod::All,
        ..TelemetryState::default()
    };
    state.set_summaries(
        vec![AccountTelemetrySummary {
            account_id: acc_missing,
            provider: ProviderKind::Codex,
            sessions_scanned: 1,
            turns: 1,
            usage: TokenUsage {
                output: 250,
                ..TokenUsage::default()
            },
            latest_context: None,
            avg_ttft_ms: None,
            reported_cost_usd: None,
            last_activity: Some(now - Duration::minutes(5)),
            recent_sessions: vec![SessionTelemetrySummary {
                session_id: "ses_missing".to_owned(),
                model: Some("gpt-5".to_owned()),
                last_activity: Some(now - Duration::minutes(5)),
                turns: 1,
                usage: TokenUsage {
                    output: 250,
                    ..TokenUsage::default()
                },
                ..SessionTelemetrySummary::default()
            }],
            static_overhead: toly_core::StaticContextOverhead::default(),
        }],
        None,
    );

    let missing_rendered = screen(&state, &[], now);
    assert!(
        missing_rendered.contains("Cache hit unknown"),
        "missing cache rate must say unknown, not 0% or '-':\n{missing_rendered}"
    );
    assert!(
        !missing_rendered.contains("Cache hit 0%"),
        "missing cache rate must not render as 0%:\n{missing_rendered}"
    );

    // Zero cache read with non-zero uncached input is a measured 0%, distinct from unknown.
    let mut state_zero = TelemetryState {
        period: UsagePeriod::All,
        ..TelemetryState::default()
    };
    state_zero.set_summaries(
        vec![AccountTelemetrySummary {
            account_id: acc_zero,
            provider: ProviderKind::Claude,
            sessions_scanned: 1,
            turns: 1,
            usage: TokenUsage {
                uncached_input: 1_000,
                cache_read: 0,
                output: 100,
                ..TokenUsage::default()
            },
            latest_context: None,
            avg_ttft_ms: None,
            reported_cost_usd: None,
            last_activity: Some(now - Duration::minutes(2)),
            recent_sessions: vec![SessionTelemetrySummary {
                session_id: "ses_zero".to_owned(),
                model: Some("claude-sonnet-5-5".to_owned()),
                last_activity: Some(now - Duration::minutes(2)),
                turns: 1,
                usage: TokenUsage {
                    uncached_input: 1_000,
                    cache_read: 0,
                    output: 100,
                    ..TokenUsage::default()
                },
                ..SessionTelemetrySummary::default()
            }],
            static_overhead: toly_core::StaticContextOverhead::default(),
        }],
        None,
    );
    let zero_rendered = screen(&state_zero, &[], now);
    assert!(
        zero_rendered.contains("Cache hit 0%"),
        "measured zero cache hit must render 0%:\n{zero_rendered}"
    );
}

#[test]
fn cost_estimate_is_labelled() {
    let now = fixed_now();
    let acc: AccountId = "claude-est".parse().expect("id");
    let usage = TokenUsage {
        uncached_input: 100_000,
        cache_read: 200_000,
        output: 20_000,
        ..TokenUsage::default()
    };

    let mut state = TelemetryState {
        period: UsagePeriod::All,
        ..TelemetryState::default()
    };
    state.set_summaries(
        vec![AccountTelemetrySummary {
            account_id: acc,
            provider: ProviderKind::Claude,
            sessions_scanned: 1,
            turns: 4,
            usage,
            latest_context: None,
            avg_ttft_ms: None,
            reported_cost_usd: None,
            last_activity: Some(now - Duration::minutes(3)),
            recent_sessions: vec![SessionTelemetrySummary {
                session_id: "ses_est".to_owned(),
                model: Some("claude-sonnet-5-5".to_owned()),
                last_activity: Some(now - Duration::minutes(3)),
                turns: 4,
                usage,
                reported_cost_usd: None,
                ..SessionTelemetrySummary::default()
            }],
            static_overhead: toly_core::StaticContextOverhead::default(),
        }],
        None,
    );

    let estimated = screen(&state, &[], now);
    assert!(
        estimated.contains("Spend (estimate)"),
        "estimated spend must be explicitly labelled:\n{estimated}"
    );

    // Reported cost does not claim to be an estimate.
    let mut reported_state = TelemetryState {
        period: UsagePeriod::All,
        ..TelemetryState::default()
    };
    reported_state.set_summaries(sample_summaries(now), None);
    let reported = screen(&reported_state, &[], now);
    assert!(
        reported.contains("Spend $0.42") && !reported.contains("Spend (estimate)"),
        "reported cost should not be labelled estimate:\n{reported}"
    );

    // Empty store has unavailable spend rather than $0.00.
    let empty_state = TelemetryState::default();
    let empty_rendered = screen(&empty_state, &[], now);
    assert!(
        empty_rendered.contains("Spend unavailable"),
        "empty store must mark spend unavailable:\n{empty_rendered}"
    );
}

fn account_summary_with(
    id: &str,
    provider: ProviderKind,
    usage: TokenUsage,
    sessions: Vec<SessionTelemetrySummary>,
    reported_cost_usd: Option<f64>,
) -> AccountTelemetrySummary {
    let turns = sessions.iter().map(|s| s.turns).sum();
    let last_activity = sessions.iter().filter_map(|s| s.last_activity).max();
    AccountTelemetrySummary {
        account_id: id.parse().expect("id"),
        provider,
        sessions_scanned: sessions.len(),
        turns,
        usage,
        latest_context: None,
        avg_ttft_ms: None,
        reported_cost_usd,
        last_activity,
        recent_sessions: sessions,
        static_overhead: toly_core::StaticContextOverhead::default(),
    }
}

#[test]
fn account_detail_survives_refresh() {
    let now = fixed_now();
    let small_usage = TokenUsage {
        uncached_input: 500,
        cache_read: 1_000,
        output: 100,
        ..TokenUsage::default()
    };
    let large_usage = TokenUsage {
        uncached_input: 50_000,
        cache_read: 200_000,
        output: 10_000,
        ..TokenUsage::default()
    };

    let mut state = TelemetryState {
        period: UsagePeriod::All,
        ..TelemetryState::default()
    };
    let initial_ses = session_point(
        "ses_1",
        "claude-sonnet-5-5",
        now - Duration::minutes(10),
        2,
        small_usage,
        None,
        Some(0.10),
    );
    state.set_summaries(
        vec![account_summary_with(
            "claude-work",
            ProviderKind::Claude,
            small_usage,
            vec![initial_ses.clone()],
            Some(0.10),
        )],
        None,
    );

    // Open detail on claude-work.
    state.handle_key(KeyCode::Enter, KeyModifiers::NONE);
    let detail_before = screen(&state, &[], now);
    assert!(detail_before.contains("claude-work"), "{detail_before}");

    // Background refresh arrives: codex-home now ranks above claude-work, and claude-work gets a 2nd session.
    let newer_ses = session_point(
        "ses_2",
        "claude-opus-5-5",
        now - Duration::minutes(2),
        3,
        small_usage,
        None,
        Some(0.15),
    );
    let codex_ses = session_point(
        "ses_codex",
        "gpt-5",
        now - Duration::minutes(1),
        10,
        large_usage,
        None,
        None,
    );
    state.set_summaries(
        vec![
            account_summary_with(
                "codex-home",
                ProviderKind::Codex,
                large_usage,
                vec![codex_ses],
                None,
            ),
            account_summary_with(
                "claude-work",
                ProviderKind::Claude,
                small_usage,
                vec![newer_ses, initial_ses],
                Some(0.25),
            ),
        ],
        None,
    );

    let detail_after = screen(&state, &[], now);
    assert!(
        detail_after.contains("claude-work") && detail_after.contains("claude-opus-5-5"),
        "detail view must remain on claude-work with refreshed data:\n{detail_after}"
    );
    assert!(
        !detail_after.contains("codex-home"),
        "detail view must not jump to newly sorted codex-home:\n{detail_after}"
    );
}

#[test]
fn group_choices_match_existing_report() {
    let now = fixed_now();
    let (mut state, _) = multi_day_fixture(now);
    state.period = UsagePeriod::All;
    state.prepare_for(now);

    // Open Period/group controls (`f`) and verify every TelemetryGroupBy::ALL choice appears.
    state.handle_key(KeyCode::Char('f'), KeyModifiers::NONE);
    let controls = screen(&state, &[], now);
    for dim in TelemetryGroupBy::ALL {
        assert!(
            controls.contains(dim.as_str()),
            "missing grouping option `{}` in controls:\n{controls}",
            dim.as_str()
        );
    }
    state.handle_key(KeyCode::Esc, KeyModifiers::NONE);

    // Selecting each grouping dimension matches TelemetryStore::summarize_window_local.
    let choices = state.control_choices();
    for dim in TelemetryGroupBy::ALL {
        state.handle_key(KeyCode::Char('f'), KeyModifiers::NONE);
        let pos = choices
            .iter()
            .position(|c| matches!(c, ControlChoice::GroupBy(g) if *g == dim))
            .expect("group choice present");
        state.handle_key(KeyCode::Home, KeyModifiers::NONE);
        for _ in 0..pos {
            state.handle_key(KeyCode::Down, KeyModifiers::NONE);
        }
        state.handle_key(KeyCode::Enter, KeyModifiers::NONE);
        assert_eq!(state.group_by, dim);

        let expected = state
            .store
            .summarize_window_local(dim, None, None, &state.autocompact);
        let rendered = screen(&state, &[], now);
        assert!(
            rendered.contains(&format!("By {}", dim.as_str())),
            "missing header for `{}`:\n{rendered}",
            dim.as_str()
        );
        for group in &expected.groups {
            let short = crate::tui::view::fit_cells(&group.key, 18);
            assert!(
                rendered.contains(&group.key) || rendered.contains(&short),
                "missing group `{}` for `{}`:\n{rendered}",
                group.key,
                dim.as_str()
            );
        }
    }
}

fn assert_wide_preview_passive(
    frame: &RenderedFrame,
    regions: &crate::tui::view::ShellRegions,
    viewport: Viewport,
    text: &str,
) {
    assert!(
        text.contains("Token breakdown")
            && text.contains("60.0k/200.0k (30%)")
            && text.contains("Average TTFT 920ms"),
        "wide preview missing selected group details:\n{text}"
    );
    let right_x = regions.tracks.expect("two tracks").right.left();
    let buffer = frame.buffer();
    for y in 3..regions.footer.y {
        let mut right_row = String::new();
        for x in right_x..viewport.columns {
            let cell = &buffer[(x, y)];
            assert!(
                !cell.modifier.contains(Modifier::REVERSED),
                "wide preview cell ({x},{y}) must not carry REVERSED"
            );
            right_row.push_str(cell.symbol());
        }
        assert!(
            !right_row.contains("▸ "),
            "wide preview row {y} must not contain selection marker: {right_row}"
        );
    }
}

#[test]
fn usage_summary_and_detail_accept_at_both_viewports_with_no_color() {
    let now = fixed_now();
    let (mut state, statuses) = multi_day_fixture(now);

    for viewport in Viewport::ALL {
        let (frame, regions, _) = render_with_extents(
            &state,
            &statuses,
            now,
            viewport,
            ColorCapability::Monochrome,
        );
        frame.assert_bounds();
        frame.assert_monochrome();
        frame.assert_unique_marker("▸ ");
        frame.assert_footer_at(
            regions.footer.y,
            &[
                "Enter Details",
                "f Period/group",
                "Esc Back",
                "/ Menu",
                "? Help",
            ],
        );
        let text = frame.single_spaced_text();
        for needle in [
            "Last 7 days",
            "By account",
            "Updated 2m ago",
            "Tokens",
            "Cache hit",
            "Spend (estimate)",
            "Sessions",
            "Daily tokens",
            "claude-work",
            "codex-home",
        ] {
            assert!(text.contains(needle), "missing `{needle}`:\n{text}");
        }
        assert!(!text.contains("NaN"), "{text}");

        if viewport == Viewport::WIDE {
            assert_wide_preview_passive(&frame, &regions, viewport, &text);
        }
    }

    // Drill into row detail and verify both viewports under NO_COLOR.
    state.handle_key(KeyCode::Enter, KeyModifiers::NONE);
    for viewport in Viewport::ALL {
        let (frame, regions, _) = render_with_extents(
            &state,
            &statuses,
            now,
            viewport,
            ColorCapability::Monochrome,
        );
        frame.assert_bounds();
        frame.assert_monochrome();
        frame.assert_footer_at(regions.footer.y, &["Esc Back", "/ Menu", "? Help"]);
        let text = frame.single_spaced_text();
        for expected in [
            "account claude-work",
            "Spend (API-price estimate):",
            "Cache hit:",
            "Tokens:",
            "Daily spend (USD)",
            "Recent sessions",
            "claude-sonnet-5-5",
        ] {
            assert!(text.contains(expected), "no `{expected}` in:\n{text}");
        }
    }
}

#[test]
fn period_and_group_controls_apply_and_esc_restores() {
    let now = fixed_now();
    let (mut state, _) = multi_day_fixture(now);
    assert_eq!(state.period, UsagePeriod::Days7);
    assert_eq!(state.group_by, TelemetryGroupBy::Account);

    // Open controls, move to Today, press Esc -> restores Days7 without applying.
    state.handle_key(KeyCode::Char('f'), KeyModifiers::NONE);
    assert!(state.captures_digits());
    // Left/Right do not cycle in Choices.
    state.handle_key(KeyCode::Left, KeyModifiers::NONE);
    assert_eq!(state.period, UsagePeriod::Days7);
    // q never bypasses a choice sheet.
    assert_eq!(
        state.handle_key(KeyCode::Char('q'), KeyModifiers::NONE),
        TelemetryEffect::None
    );
    assert!(state.in_controls());

    state.handle_key(KeyCode::Home, KeyModifiers::NONE);
    state.handle_key(KeyCode::Esc, KeyModifiers::NONE);
    assert!(!state.in_controls());
    assert_eq!(state.period, UsagePeriod::Days7);

    // Open controls, choose Today, press Enter -> applies Today.
    state.handle_key(KeyCode::Char('f'), KeyModifiers::NONE);
    state.handle_key(KeyCode::Home, KeyModifiers::NONE);
    state.handle_key(KeyCode::Enter, KeyModifiers::NONE);
    assert!(!state.in_controls());
    assert_eq!(state.period, UsagePeriod::Today);
}

#[test]
fn memoization_reuses_prepared_report_across_renders_and_row_moves() {
    let now = fixed_now();
    let (mut state, statuses) = multi_day_fixture(now);
    let baseline = state.aggregation_count();

    // Repeated renders at same inputs do zero extra aggregations.
    for _ in 0..5 {
        let _ = render_frame(
            &state,
            &statuses,
            now,
            Viewport::MINIMUM,
            ColorCapability::Monochrome,
        );
    }
    assert_eq!(
        state.aggregation_count(),
        baseline,
        "repeated renders must hit memoized overview"
    );

    // Moving selection between rows does not re-aggregate overview.
    state.handle_key(KeyCode::Down, KeyModifiers::NONE);
    let _ = render_frame(
        &state,
        &statuses,
        now,
        Viewport::MINIMUM,
        ColorCapability::Monochrome,
    );
    assert_eq!(state.aggregation_count(), baseline);

    // Changing period invalidates memoized overview and recomputes once.
    state.handle_key(KeyCode::Char('p'), KeyModifiers::NONE);
    let after_period = state.aggregation_count();
    assert!(after_period > baseline);
    let _ = render_frame(
        &state,
        &statuses,
        now,
        Viewport::MINIMUM,
        ColorCapability::Monochrome,
    );
    assert_eq!(state.aggregation_count(), after_period);
}

#[test]
fn stale_partial_and_failed_refresh_have_distinct_labels() {
    let now = fixed_now();
    let (mut state, _) = multi_day_fixture(now);

    // Stale (>5m old).
    state.set_updated_utc(now - Duration::minutes(12));
    let stale_screen = screen(&state, &[], now);
    assert!(stale_screen.contains("Stale telemetry"), "{stale_screen}");

    // Partial scan (capped at DEFAULT_MAX_TELEMETRY_SESSIONS).
    state.set_updated_utc(now - Duration::minutes(1));
    state.set_partial(true);
    let partial = screen(&state, &[], now);
    assert!(partial.contains("Partial scan"), "{partial}");

    // Failed refresh retains cached rows and labels failure.
    state.mark_refresh_failed("worker disconnected");
    let failed = screen(&state, &[], now);
    assert!(
        failed.contains("Refresh failed: worker disconnected")
            && failed.contains("showing cached data")
            && failed.contains("claude-work"),
        "{failed}"
    );
}

#[test]
fn account_stats_link_scopes_usage_and_clears_via_controls() {
    let now = fixed_now();
    let (mut state, _) = multi_day_fixture(now);
    let codex_id: AccountId = "codex-home".parse().expect("id");
    let summaries = state.summaries.clone();

    // Link from Account Stats passes focus = Some(&codex_id).
    state.set_summaries(summaries, Some(&codex_id));
    state.prepare_for(now);
    let scoped = screen(&state, &[], now);
    assert!(scoped.contains("Account codex-home"), "{scoped}");
    assert!(scoped.contains("codex-home"), "{scoped}");
    assert!(!scoped.contains("claude-work"), "{scoped}");

    // `f` controls expose `All accounts` to clear scope.
    state.handle_key(KeyCode::Char('f'), KeyModifiers::NONE);
    let choices = state.control_choices();
    let all_pos = choices
        .iter()
        .position(|c| matches!(c, ControlChoice::Scope(None)))
        .expect("All accounts option");
    state.handle_key(KeyCode::Home, KeyModifiers::NONE);
    for _ in 0..all_pos {
        state.handle_key(KeyCode::Down, KeyModifiers::NONE);
    }
    state.handle_key(KeyCode::Enter, KeyModifiers::NONE);
    state.prepare_for(now);
    let unscoped = screen(&state, &[], now);
    assert!(unscoped.contains("claude-work"), "{unscoped}");
    assert!(unscoped.contains("codex-home"), "{unscoped}");
}

#[test]
fn isolated_home_xdg_usage_navigation_and_refresh() {
    use toly_store::XdgPaths;

    let isolated = IsolatedTestPaths::new();
    let _env = isolated.env_map();
    let paths = XdgPaths::under(isolated.home());
    assert!(paths.telemetry_file.starts_with(isolated.home()));

    let now = fixed_now();
    let mut store = TelemetryStore::default();
    let summaries = sample_summaries(now);
    store.record_accounts(&summaries, now);
    // Persist into isolated telemetry.db and reload via XdgPaths.
    TelemetryStore::update_locked(&paths.telemetry_file, |s| {
        *s = store.clone();
    })
    .expect("write isolated telemetry");
    let loaded = TelemetryStore::load(&paths.telemetry_file).expect("load isolated telemetry");

    let mut state = TelemetryState::default();
    state.set_store(loaded);
    state.set_summaries(summaries, None);
    state.period = UsagePeriod::All;

    let frame = render_frame(
        &state,
        &[],
        now,
        Viewport::MINIMUM,
        ColorCapability::Monochrome,
    );
    frame.assert_monochrome();
    assert!(frame.single_spaced_text().contains("claude-work"));
}

#[test]
fn side_panel_lines_render_compact_summary_and_unknown_cache() {
    let now = fixed_now();
    let summaries = sample_summaries(now);
    let theme = Theme::default();
    let lines = side_panel_lines(summaries.first(), &theme);
    let joined: String = lines
        .iter()
        .map(ToString::to_string)
        .collect::<Vec<_>>()
        .join("\n");
    assert!(joined.contains("turns 4"), "{joined}");
    assert!(joined.contains("cache 75%"), "{joined}");
    assert!(joined.contains("reported $0.420"), "{joined}");

    let mut empty_usage = sample_summaries(now);
    empty_usage[0].usage = TokenUsage {
        output: 120,
        ..TokenUsage::default()
    };
    empty_usage[0].latest_context = None;
    let unknown_lines = side_panel_lines(empty_usage.first(), &theme);
    let unknown_joined: String = unknown_lines
        .iter()
        .map(ToString::to_string)
        .collect::<Vec<_>>()
        .join("\n");
    assert!(unknown_joined.contains("cache unknown"), "{unknown_joined}");
    assert!(unknown_joined.contains("ctx unknown"), "{unknown_joined}");
}

#[test]
fn usage_handles_empty_single_day_and_negative_savings() {
    let now = fixed_now();
    let mut state = TelemetryState::default();
    for period in UsagePeriod::ALL {
        state.period = period;
        let rendered = screen(&state, &[], now);
        assert!(rendered.contains("Spend unavailable"), "{rendered}");
        assert!(rendered.contains("Cache hit unknown"), "{rendered}");
        assert!(!rendered.contains("NaN"), "{rendered}");
        assert!(!rendered.contains("+-"), "{rendered}");
    }

    let mut store = TelemetryStore::default();
    let acc: AccountId = "claude-work".parse().expect("id");
    store.record_accounts(&sample_summaries(now), now);
    store.compaction_events.push(CompactionEventRecord {
        timestamp: now - Duration::minutes(6),
        account_id: acc,
        provider: ProviderKind::Claude,
        model: Some("claude-sonnet-5-5".to_owned()),
        session_id: "ses_abc123".to_owned(),
        mode: AutocompactMode::Adaptive,
        context_tokens: 60_000,
        context_window: Some(200_000),
        decision: "triggered".to_owned(),
        expected_delta_units: -5_000.0,
        estimated_savings_usd: Some(-0.25),
        external_triggered: true,
        break_even_turns: None,
        cache_cold: false,
    });
    state.period = UsagePeriod::Today;
    state.set_store(store);

    let rendered = screen(&state, &[], now);
    assert!(rendered.contains("claude-work"), "{rendered}");
    assert!(rendered.contains("$0.42"), "{rendered}");
    assert!(!rendered.contains("NaN"), "{rendered}");
    assert!(!rendered.contains("+-"), "{rendered}");
}

#[test]
fn usage_detail_shows_active_and_recent_session_badges() {
    use crate::ops::sessions::ListedSession;
    use toly_providers::ProviderSession;

    let now = fixed_now();
    let acc: AccountId = "claude-work".parse().expect("id");
    let mut summaries = sample_summaries(now);
    let usage = summaries[0].usage;
    let latest_context = summaries[0].latest_context;
    summaries[0].recent_sessions.push(SessionTelemetrySummary {
        session_id: "ses_recent99".to_owned(),
        model: Some("claude-opus-5-5".to_owned()),
        last_activity: Some(now - Duration::minutes(3)),
        turns: 2,
        usage,
        latest_context,
        avg_ttft_ms: Some(900),
        reported_cost_usd: Some(0.20),
        native_compactions: Vec::new(),
        turn_history: Vec::new(),
        ..SessionTelemetrySummary::default()
    });

    let mut state = TelemetryState {
        period: UsagePeriod::All,
        ..TelemetryState::default()
    };
    state.set_summaries(summaries, None);
    state.set_session_states(&[
        ListedSession {
            account_id: acc.clone(),
            provider: ProviderKind::Claude,
            session: ProviderSession {
                id: "ses_abc123".parse().expect("sid"),
                title: None,
                directory: None,
                updated_at: now - Duration::minutes(1),
                state: SessionState::Active,
            },
            account_active_pids: 1,
        },
        ListedSession {
            account_id: acc,
            provider: ProviderKind::Claude,
            session: ProviderSession {
                id: "ses_recent99".parse().expect("sid"),
                title: None,
                directory: None,
                updated_at: now - Duration::minutes(3),
                state: SessionState::LikelyActive,
            },
            account_active_pids: 1,
        },
    ]);

    state.handle_key(KeyCode::Enter, KeyModifiers::NONE);
    let detail = screen(&state, &[], now);
    assert!(detail.contains("● claude-sonnet-5-5"), "{detail}");
    assert!(detail.contains("◐ claude-opus-5-5"), "{detail}");
}

#[test]
fn usage_summary_golden() {
    let now = fixed_now();
    let (state, statuses) = multi_day_fixture(now);
    let frame = render_frame(
        &state,
        &statuses,
        now,
        Viewport::MINIMUM,
        ColorCapability::Monochrome,
    );
    frame.assert_bounds();
    frame.assert_monochrome();
    assert_snapshot("usage-summary", &frame.text());
}

#[test]
fn usage_detail_golden() {
    let now = fixed_now();
    let (mut state, statuses) = multi_day_fixture(now);
    state.handle_key(KeyCode::Enter, KeyModifiers::NONE);
    let frame = render_frame(
        &state,
        &statuses,
        now,
        Viewport::MINIMUM,
        ColorCapability::Monochrome,
    );
    frame.assert_bounds();
    frame.assert_monochrome();
    assert_snapshot("usage-detail", &frame.text());
}

#[test]
fn selected_group_drives_context_and_recent_sessions() {
    let now = fixed_now();
    let (mut state, statuses) = multi_day_fixture(now);

    // At 120x40 and 200x55, initial selection `claude-work` drives context metrics and recent sessions.
    let laptop = render_frame(
        &state,
        &statuses,
        now,
        Viewport::LAPTOP,
        ColorCapability::Monochrome,
    );
    let laptop_text = laptop.single_spaced_text();
    for expected in [
        "Token breakdown",
        "60.0k/200.0k (30%)",
        "Average TTFT 920ms",
    ] {
        assert!(
            laptop_text.contains(expected),
            "missing `{expected}` at 120x40:\n{laptop_text}"
        );
    }

    let full = render_frame(
        &state,
        &statuses,
        now,
        Viewport::FULL_SCREEN,
        ColorCapability::Monochrome,
    );
    let full_text = full.single_spaced_text();
    for expected in [
        "Token breakdown",
        "Context",
        "60.0k/200.0k (30%)",
        "Recent sessions",
        "claude-sonnet-5-5",
    ] {
        assert!(
            full_text.contains(expected),
            "missing `{expected}` at 200x55:\n{full_text}"
        );
    }
    assert!(
        !full_text.contains("gpt-5"),
        "unselected codex session leaked into claude-work preview:\n{full_text}"
    );

    // Moving selection to `codex-home` updates context and recent sessions to codex-home.
    state.handle_key(KeyCode::Down, KeyModifiers::NONE);
    let full_codex = render_frame(
        &state,
        &statuses,
        now,
        Viewport::FULL_SCREEN,
        ColorCapability::Monochrome,
    )
    .single_spaced_text();
    for expected in [
        "▸ codex-home",
        "32.0k/128.0k (25%)",
        "740ms",
        "Recent sessions",
        "gpt-5",
    ] {
        assert!(
            full_codex.contains(expected),
            "missing `{expected}` after moving to codex-home:\n{full_codex}"
        );
    }
    assert!(
        !full_codex.contains("claude-sonnet-5-5"),
        "previous claude-work sessions stayed after moving to codex-home:\n{full_codex}"
    );

    // Switching grouping to Model also drives context and recent sessions for the selected model group.
    state.handle_key(KeyCode::Char('p'), KeyModifiers::NONE); // Days30
    state.handle_key(KeyCode::Char('g'), KeyModifiers::NONE); // Model
    assert_eq!(state.group_by, TelemetryGroupBy::Model);
    let model_text = render_frame(
        &state,
        &statuses,
        now,
        Viewport::FULL_SCREEN,
        ColorCapability::Monochrome,
    )
    .single_spaced_text();
    let selected_key = state.selected_key.clone().expect("selected model group");
    assert!(
        model_text.contains("Recent sessions") && model_text.contains(&selected_key),
        "model grouping must drive selected group metrics and recent sessions:\n{model_text}"
    );
    if selected_key.contains("claude") {
        assert!(
            model_text.contains("claude-sonnet-5-5") || model_text.contains("claude-opus-5-5"),
            "missing claude session for selected model `{selected_key}`:\n{model_text}"
        );
    }
}

#[test]
fn resize_preserves_period_and_group() {
    let now = fixed_now();
    let (mut state, statuses) = multi_day_fixture(now);
    state.handle_key(KeyCode::Char('p'), KeyModifiers::NONE); // Days30
    state.handle_key(KeyCode::Char('g'), KeyModifiers::NONE); // Model
    state.handle_key(KeyCode::Down, KeyModifiers::NONE);
    let expected_period = state.period;
    let expected_group_by = state.group_by;
    let expected_key = state.selected_key.clone().expect("selected group key");

    let sequence = [
        (80u16, 24u16, true, false, false),
        (120, 40, true, true, false),
        (200, 55, true, true, true),
        (160, 49, true, true, true), // continuous width: two tracks + full detail columns
        (200, 24, true, true, true), // wide short terminal keeps two tracks
        (79, 23, false, false, false), // below minimum
        (120, 30, true, true, false),
        (200, 55, true, true, true),
    ];

    for (cols, rows, fits, expects_tracks, expects_full_screen) in sequence {
        let frame = render_frame(
            &state,
            &statuses,
            now,
            Viewport::new(cols, rows),
            ColorCapability::Monochrome,
        );
        frame.assert_bounds();
        frame.assert_monochrome();
        assert_eq!(state.period, expected_period);
        assert_eq!(state.group_by, expected_group_by);
        assert_eq!(state.selected_key.as_deref(), Some(expected_key.as_str()));

        let text = frame.single_spaced_text();
        if !fits {
            assert!(text.contains("Terminal too small"), "{text}");
            continue;
        }
        assert!(
            text.contains(expected_period.context_label())
                && text.contains(&format!("By {}", expected_group_by.as_str()))
                && text.contains(&format!("▸ {expected_key}")),
            "lost period/group/selection at {cols}x{rows}:\n{text}"
        );
        if expects_tracks {
            assert!(
                text.contains("All accounts") && text.contains("Token breakdown"),
                "expected two-track layout at {cols}x{rows}:\n{text}"
            );
        } else {
            assert!(
                !text.contains("Token breakdown"),
                "expected compact single-column layout at {cols}x{rows}:\n{text}"
            );
        }
        if expects_full_screen {
            assert!(
                text.contains("Recent sessions") && text.contains("Cache saved"),
                "expected full-screen detail columns at {cols}x{rows}:\n{text}"
            );
        }
    }
}

#[test]
fn missing_series_is_not_zero() {
    let now = fixed_now();
    let acc_missing: AccountId = "codex-missing".parse().expect("id");
    let acc_est: AccountId = "claude-est".parse().expect("id");

    // A day with a recorded session turn whose tokens and cost are absent/zeroed
    // must report `n/a` / `unavail`, never synthesize `$0.00` or `0.00`.
    let mut s_missing_cost = session_point(
        "ses_nocost",
        "unknown-custom-model",
        now - Duration::days(5),
        1,
        TokenUsage::default(),
        None,
        None,
    );
    s_missing_cost.avg_ttft_ms = None;

    let s_est = session_point(
        "ses_est_day",
        "claude-sonnet-5-5",
        now - Duration::days(1),
        3,
        TokenUsage {
            uncached_input: 10_000,
            cache_read: 40_000,
            output: 2_000,
            ..TokenUsage::default()
        },
        None,
        None,
    );

    let summaries = vec![
        account_summary_with(
            acc_missing.as_str(),
            ProviderKind::Codex,
            s_missing_cost.usage,
            vec![s_missing_cost],
            None,
        ),
        account_summary_with(
            acc_est.as_str(),
            ProviderKind::Claude,
            s_est.usage,
            vec![s_est],
            None,
        ),
    ];
    let mut store = TelemetryStore::default();
    store.record_accounts(&summaries, now);

    let mut state = TelemetryState {
        period: UsagePeriod::Days7,
        ..TelemetryState::default()
    };
    state.set_store(store);
    state.set_summaries(summaries, None);
    state.prepare_for(now);

    for viewport in Viewport::TARGETS {
        let frame = render_frame(&state, &[], now, viewport, ColorCapability::Monochrome);
        frame.assert_bounds();
        let text = frame.single_spaced_text();
        assert!(
            text.contains("unavail"),
            "unavailable group cost must remain explicit at {viewport}:\n{text}"
        );
        assert!(
            !text.contains("0.00") && !text.contains("$0.00"),
            "missing series or cost rendered as zero at {viewport}:\n{text}"
        );
    }

    // Empty period and empty store keep missing distinct from zero.
    state.period = UsagePeriod::Today;
    state.prepare_for(now);
    for viewport in Viewport::TARGETS {
        let text = render_frame(&state, &[], now, viewport, ColorCapability::Monochrome)
            .single_spaced_text();
        assert!(
            text.contains("Spend") && text.contains("unavailable"),
            "missing spend must say unavailable at {viewport}:\n{text}"
        );
        assert!(
            text.contains("Cache hit") && text.contains("unknown"),
            "missing cache hit must say unknown at {viewport}:\n{text}"
        );
        assert!(text.contains("no samples in period"), "{text}");
        assert!(
            !text.contains("$0.00") && !text.contains("Cache hit 0%"),
            "{text}"
        );
    }
}

fn scrollable_fixture(now: DateTime<Utc>) -> (TelemetryState, Vec<AccountStatus>) {
    let mut summaries = Vec::new();
    let mut statuses = Vec::new();

    for idx in 0..42usize {
        let id_str = match idx {
            0 => "claude-work".to_owned(),
            1 => "codex-home".to_owned(),
            n => format!("team-acc-{n:02}"),
        };
        let provider = if idx % 2 == 0 {
            ProviderKind::Claude
        } else {
            ProviderKind::Codex
        };
        let scale = u64::try_from(45 - idx).unwrap_or(1);
        let mut recent_sessions = Vec::new();
        let session_count = if idx == 0 { 24usize } else { 2usize };
        let mut total_usage = TokenUsage::default();
        for s_idx in 0..session_count {
            let s_usage = TokenUsage {
                uncached_input: 4_000 * scale,
                cache_read: 32_000 * scale,
                cache_write_5m: 2_000 * scale,
                output: 1_500 * scale,
                ..TokenUsage::default()
            };
            total_usage.add_assign(&s_usage);
            let model = if provider == ProviderKind::Claude {
                if s_idx % 2 == 0 {
                    "claude-sonnet-5-5"
                } else {
                    "claude-opus-5-5"
                }
            } else {
                "gpt-5"
            };
            let hours_ago = i64::try_from((s_idx % 8) + 1).unwrap_or(1);
            let days_ago = i64::try_from(s_idx % 6).unwrap_or(0);
            recent_sessions.push(session_point(
                &format!("ses_{idx}_{s_idx}"),
                model,
                now - Duration::hours(hours_ago) - Duration::days(days_ago),
                4 + u64::try_from(s_idx % 5).unwrap_or(0),
                s_usage,
                Some(ContextOccupancy {
                    context_tokens: 48_000 + u64::try_from(s_idx * 1_000).unwrap_or(0),
                    context_window: Some(200_000),
                }),
                None,
            ));
        }
        let mut acc = account_summary_with(&id_str, provider, total_usage, recent_sessions, None);
        acc.avg_ttft_ms = Some(780 + u64::try_from(idx * 10).unwrap_or(0));
        summaries.push(acc);

        let mut st = AccountStatus::empty(id_str.parse().expect("id"));
        st.windows.push(QuotaWindow {
            bucket: ModelBucket::default_bucket(),
            window_name: "5h".to_owned(),
            remaining: Some(
                RemainingPercent::try_from(u8::try_from(85usize.saturating_sub(idx)).unwrap_or(5))
                    .expect("pct"),
            ),
            remaining_hundredths: None,
            resets_at: Some(now + Duration::hours(2)),
        });
        statuses.push(st);
    }

    let mut store = TelemetryStore::default();
    store.record_accounts(&summaries, now);
    let mut state = TelemetryState {
        period: UsagePeriod::Days7,
        ..TelemetryState::default()
    };
    state.set_store(store);
    state.set_summaries(summaries, None);
    state.set_updated_utc(now - Duration::minutes(2));
    state.prepare_for(now);
    (state, statuses)
}

fn render_with_extents(
    state: &TelemetryState,
    statuses: &[AccountStatus],
    now: DateTime<Utc>,
    viewport: Viewport,
    capability: ColorCapability,
) -> (
    RenderedFrame,
    crate::tui::view::ShellRegions,
    crate::tui::testing::RecordedExtents,
) {
    let theme = capability.native_theme();
    let mut extents = crate::tui::testing::RecordedExtents::new();
    let mut captured_regions = None;
    let frame = RenderedFrame::draw(viewport, |frame| {
        captured_regions = TelemetryFrame {
            state,
            statuses,
            now,
            theme: &theme,
        }
        .render_with_extents(frame, frame.area(), &mut extents);
    });
    (frame, captured_regions.expect("viewport fits"), extents)
}

#[test]
fn usage_responsive_finite_goldens_and_colors() {
    let now = fixed_now();
    let (finite_state, finite_statuses) = multi_day_fixture(now);
    for (viewport, golden) in [
        (Viewport::LAPTOP, "usage-responsive-120x40"),
        (Viewport::FULL_SCREEN, "usage-responsive-200x55"),
    ] {
        let (mono_frame, regions, extents) = render_with_extents(
            &finite_state,
            &finite_statuses,
            now,
            viewport,
            ColorCapability::Monochrome,
        );
        mono_frame.assert_bounds();
        mono_frame.assert_monochrome();
        mono_frame.assert_unique_marker("▸ ");
        assert!(
            !regions.footer_attached,
            "footer must always be pinned at {viewport}"
        );
        assert_eq!(regions.footer.y, viewport.footer_row());
        assert!(!regions.overflow);
        mono_frame.assert_footer_at(
            regions.footer.y,
            &[
                "Enter Details",
                "f Period/group",
                "r Refresh",
                "Esc Back",
                "/ Menu",
                "? Help",
            ],
        );
        mono_frame.assert_body_density(
            regions.body,
            regions.tracks.map(|t| t.gutter),
            Some(&extents),
            false,
        );
        mono_frame.assert_snapshot(golden);

        let (color_frame, color_regions, _) = render_with_extents(
            &finite_state,
            &finite_statuses,
            now,
            viewport,
            ColorCapability::TrueColor,
        );
        color_frame.assert_bounds();
        color_frame.assert_color_capability(ColorCapability::TrueColor);
        color_frame.assert_footer_at(
            color_regions.footer.y,
            &["Enter Details", "Esc Back", "/ Menu", "? Help"],
        );
    }
}

#[test]
fn daily_token_chart_fills_the_primary_track_width() {
    let now = fixed_now();
    let (state, statuses) = multi_day_fixture(now);
    let (frame, regions, _) = render_with_extents(
        &state,
        &statuses,
        now,
        Viewport::LAPTOP,
        ColorCapability::TrueColor,
    );
    let (_, heading_y) = frame.find_text("Daily tokens").expect("chart heading");
    let y = usize::from(heading_y + 4);
    let row = &frame.rows()[y];
    let last_bar_cell = row
        .char_indices()
        .filter(|(_, character)| matches!(character, '▁'..='█'))
        .map(|(column, _)| column)
        .max()
        .expect("chart bars");
    let edge = usize::from(regions.primary.x + regions.primary.width - 1);
    assert!(edge.saturating_sub(last_bar_cell) <= 2, "{row}");
}

#[test]
fn usage_responsive_scrollable_density_and_height_scaling() {
    let now = fixed_now();
    let (mut scrollable, scroll_statuses) = scrollable_fixture(now);
    let mut visible_rows_by_tier = Vec::new();
    for viewport in Viewport::TARGETS {
        let (frame, regions, extents) = render_with_extents(
            &scrollable,
            &scroll_statuses,
            now,
            viewport,
            ColorCapability::Monochrome,
        );
        frame.assert_bounds();
        frame.assert_monochrome();
        frame.assert_unique_marker("▸ ");
        assert!(regions.overflow, "42 groups should overflow at {viewport}");
        assert!(!regions.footer_attached);
        frame.assert_footer_at(
            regions.footer.y,
            &["Enter Details", "Esc Back", "/ Menu", "? Help"],
        );
        frame.assert_body_density(
            regions.body,
            regions.tracks.map(|t| t.gutter),
            Some(&extents),
            true,
        );

        let text = frame.single_spaced_text();
        let visible_groups = (2..42usize)
            .filter(|idx| text.contains(&format!("team-acc-{idx:02}")))
            .count();
        visible_rows_by_tier.push(visible_groups);

        if viewport == Viewport::FULL_SCREEN {
            frame.assert_snapshot("usage-responsive-200x55-overflow");
        }
    }
    assert!(
        visible_rows_by_tier[1] > visible_rows_by_tier[0]
            && visible_rows_by_tier[2] > visible_rows_by_tier[1],
        "wider/taller tiers must display more real group rows: {visible_rows_by_tier:?}"
    );

    // Scroll to the last group row (`End` then `Up` off Controls) and verify reachability at all tiers.
    scrollable.handle_key(KeyCode::End, KeyModifiers::NONE);
    scrollable.handle_key(KeyCode::Up, KeyModifiers::NONE);
    let last_key = scrollable
        .selected_key
        .clone()
        .expect("last group selected");
    for viewport in Viewport::TARGETS {
        let (frame, _, _) = render_with_extents(
            &scrollable,
            &scroll_statuses,
            now,
            viewport,
            ColorCapability::TrueColor,
        );
        frame.assert_bounds();
        frame.assert_color_capability(ColorCapability::TrueColor);
        let text = frame.single_spaced_text();
        assert!(
            text.contains(&format!("▸ {last_key}")),
            "scrolled last group `{last_key}` not visible at {viewport}:\n{text}"
        );
    }
}

#[test]
fn usage_responsive_empty_stale_partial_and_failed_across_tiers() {
    let now = fixed_now();
    let truecolor = ColorCapability::TrueColor.native_theme();

    // Empty state at all three viewports.
    let empty_state = TelemetryState::default();
    for viewport in Viewport::TARGETS {
        for capability in [ColorCapability::Monochrome, ColorCapability::TrueColor] {
            let (frame, regions, _) =
                render_with_extents(&empty_state, &[], now, viewport, capability);
            frame.assert_bounds();
            frame.assert_color_capability(capability);
            frame.assert_footer_at(
                regions.footer.y,
                &["f Period/group", "Esc Back", "/ Menu", "? Help"],
            );
            let text = frame.single_spaced_text();
            assert!(text.contains("No telemetry samples recorded yet"), "{text}");
            assert!(!text.contains("▸ Period and grouping"), "{text}");
        }
    }

    // Stale, partial, and failed states retain distinct labels and semantic roles across tiers.
    let (mut state, statuses) = multi_day_fixture(now);
    state.set_updated_utc(now - Duration::minutes(12));
    for viewport in Viewport::TARGETS {
        let (frame, _, _) =
            render_with_extents(&state, &statuses, now, viewport, ColorCapability::TrueColor);
        frame.assert_bounds();
        frame.assert_text_role(
            "Stale telemetry (updated 12m ago)  press r to refresh",
            &truecolor,
            ThemeRole::Attention,
        );
    }

    state.set_updated_utc(now - Duration::minutes(1));
    state.set_partial(true);
    for viewport in Viewport::TARGETS {
        let (frame, _, _) =
            render_with_extents(&state, &statuses, now, viewport, ColorCapability::TrueColor);
        frame.assert_bounds();
        frame.assert_text_role(
            &format!(
                "Partial scan  latest {} sessions per account",
                toly_usage::DEFAULT_MAX_TELEMETRY_SESSIONS
            ),
            &truecolor,
            ThemeRole::Attention,
        );
    }

    state.mark_refresh_failed("probe timed out");
    for viewport in Viewport::TARGETS {
        let (frame, _, _) =
            render_with_extents(&state, &statuses, now, viewport, ColorCapability::TrueColor);
        frame.assert_bounds();
        frame.assert_text_role(
            "Refresh failed: probe timed out  showing cached data",
            &truecolor,
            ThemeRole::Failure,
        );
        assert!(frame.single_spaced_text().contains("claude-work"));
    }
}

#[test]
fn usage_detail_controls_and_cache_first_input_across_tiers() {
    let now = fixed_now();
    let (mut state, statuses) = scrollable_fixture(now);
    let second_key = state.prepared_overview(now).report.groups[1].key.clone();
    state.set_refreshing(true);

    // Cache-first input while refreshing: navigation & modal controls remain responsive.
    assert_eq!(
        state.handle_key(KeyCode::Down, KeyModifiers::NONE),
        TelemetryEffect::None
    );
    assert_eq!(state.selected_key.as_deref(), Some(second_key.as_str()));

    // Controls sheet (`f`) captures digits and renders two tracks at 120x40 and 200x55.
    state.handle_key(KeyCode::Char('f'), KeyModifiers::NONE);
    assert!(state.captures_digits());
    for viewport in Viewport::TARGETS {
        let (frame, regions, _) = render_with_extents(
            &state,
            &statuses,
            now,
            viewport,
            ColorCapability::Monochrome,
        );
        frame.assert_bounds();
        frame.assert_monochrome();
        frame.assert_footer_at(
            regions.footer.y,
            &["Up/Down Choose", "Enter Apply", "Esc Cancel"],
        );
        let text = frame.single_spaced_text();
        assert!(text.contains("Period"), "{text}");
        if viewport != Viewport::COMPACT {
            assert!(
                text.contains("Enter applies the highlighted choice"),
                "{text}"
            );
        }
    }
    state.handle_key(KeyCode::Esc, KeyModifiers::NONE);
    assert!(!state.captures_digits());

    // Help captures digits, Esc closes Help.
    state.handle_key(KeyCode::Char('?'), KeyModifiers::NONE);
    assert!(state.captures_digits());
    state.handle_key(KeyCode::Esc, KeyModifiers::NONE);
    assert!(!state.captures_digits());

    // Detail view renders cleanly at all 3 tiers and keeps `codex-home` across resize & scroll.
    state.handle_key(KeyCode::Enter, KeyModifiers::NONE);
    for viewport in Viewport::TARGETS {
        let (frame, regions, extents) = render_with_extents(
            &state,
            &statuses,
            now,
            viewport,
            ColorCapability::Monochrome,
        );
        frame.assert_bounds();
        frame.assert_monochrome();
        frame.assert_footer_at(
            regions.footer.y,
            &[
                "Up/Down Scroll",
                "r Refresh",
                "Esc Back",
                "/ Menu",
                "? Help",
            ],
        );
        let text = frame.single_spaced_text();
        assert!(text.contains(second_key.as_str()), "{text}");
        assert!(text.contains("Daily spend (USD)"), "{text}");
        assert!(text.contains("Recent sessions"), "{text}");
        if viewport != Viewport::COMPACT {
            frame.assert_body_density(
                regions.body,
                regions.tracks.map(|t| t.gutter),
                Some(&extents),
                false,
            );
        }
    }
}

#[test]
fn usage_table_of_sizes_invariants() {
    let now = fixed_now();
    let (finite_state, finite_statuses) = multi_day_fixture(now);
    let (scroll_state, scroll_statuses) = scrollable_fixture(now);

    for (w, h) in [
        (80u16, 24u16),
        (100, 30),
        (120, 40),
        (140, 45),
        (200, 55),
        (235, 55),
        (300, 60),
    ] {
        let viewport = Viewport::new(w, h);
        let (frame, regions, _) = render_with_extents(
            &finite_state,
            &finite_statuses,
            now,
            viewport,
            ColorCapability::Monochrome,
        );
        frame.assert_bounds();
        frame.assert_monochrome();
        frame.assert_unique_marker("▸ ");
        frame.assert_footer_at(h - 1, &["Enter Details", "Esc Back", "/ Menu", "? Help"]);
        assert!(!frame.text().contains('\u{00b7}'), "middot at {w}x{h}");

        if w >= 100 {
            assert!(regions.tracks.is_some(), "expected two tracks at {w}x{h}");
            let (_, heading_y) = frame.find_text("Daily tokens").expect("chart heading");
            let row = &frame.rows()[usize::from(heading_y + 4)];
            let last_bar = row
                .char_indices()
                .filter(|(_, ch)| matches!(ch, '▁'..='█'))
                .map(|(col, _)| col)
                .max()
                .expect("chart bars");
            let edge = usize::from(regions.primary.right().saturating_sub(1));
            assert!(
                edge.saturating_sub(last_bar) <= 2,
                "chart stops early at {w}x{h}: {last_bar} vs {edge}"
            );
        }

        if (w, h) == (200, 55) || (w, h) == (235, 55) {
            let (scroll_frame, scroll_regions, _) = render_with_extents(
                &scroll_state,
                &scroll_statuses,
                now,
                viewport,
                ColorCapability::Monochrome,
            );
            scroll_frame.assert_bounds();
            scroll_frame
                .assert_footer_at(h - 1, &["Enter Details", "Esc Back", "/ Menu", "? Help"]);
            assert!(
                scroll_regions.tracks.is_some(),
                "expected two tracks in scrollable view at {w}x{h}"
            );
            let scroll_text = scroll_frame.text();
            let visible_groups = (2..42usize)
                .filter(|idx| scroll_text.contains(&format!("team-acc-{idx:02}")))
                .count();
            assert!(
                visible_groups >= 8,
                "expected at least 8 visible account rows at {w}x{h} (got {visible_groups}):\n{scroll_text}"
            );
        }
    }
}

proptest::proptest! {
    #![proptest_config(proptest::test_runner::Config::with_cases(48))]

    #[test]
    fn usage_navigation_and_frame_invariants_hold(
        keys in proptest::collection::vec(0usize..16, 0..48),
        viewport_idx in 0usize..3,
    ) {
        let now = fixed_now();
        let (mut state, statuses) = multi_day_fixture(now);
        let palette = [
            KeyCode::Down,
            KeyCode::Up,
            KeyCode::Left,
            KeyCode::Right,
            KeyCode::Tab,
            KeyCode::BackTab,
            KeyCode::Enter,
            KeyCode::Esc,
            KeyCode::Char('f'),
            KeyCode::Char('p'),
            KeyCode::Char('g'),
            KeyCode::Char('r'),
            KeyCode::Char('?'),
            KeyCode::Home,
            KeyCode::End,
            KeyCode::PageDown,
        ];
        for idx in keys {
            let _ = state.handle_key(palette[idx], KeyModifiers::NONE);
        }
        proptest::prop_assert_eq!(
            state.handle_key(KeyCode::Char('c'), KeyModifiers::CONTROL),
            TelemetryEffect::Quit
        );
        let viewport = Viewport::TARGETS[viewport_idx];
        let frame = render_frame(
            &state,
            &statuses,
            now,
            viewport,
            ColorCapability::Monochrome,
        );
        frame.assert_bounds();
        frame.assert_monochrome();
        let text = frame.single_spaced_text();
        proptest::prop_assert!(!text.contains("Toly / Usage"));
    }
}

#[test]
fn usage_hides_empty_delta_dashes_and_shows_multi_group_agy_quota_used() {
    // Midday, so that activity ten minutes earlier still falls in "Today".
    let now = Utc::now()
        .date_naive()
        .and_hms_opt(12, 0, 0)
        .expect("midday")
        .and_utc();
    let id: AccountId = "agy-host".parse().expect("id");
    let mut summaries = sample_summaries(now);
    summaries[0].account_id = id.clone();
    summaries[0].provider = ProviderKind::Agy;

    let mut status = AccountStatus::empty(id);
    status.last_probed_at = Some(now);
    status.windows.push(QuotaWindow {
        bucket: "gemini".parse().expect("bucket"),
        window_name: "weekly".to_owned(),
        remaining: RemainingPercent::rounded_up(25.0),
        resets_at: Some(now + Duration::hours(4)),
        remaining_hundredths: None,
    });

    let mut state = TelemetryState::default();
    state.set_summaries(summaries, None);
    let rendered = screen(&state, &[status], now);
    assert!(
        rendered.contains("75%"),
        "expected QUOTA USED to show 75% for multi-group agy-host:\n{rendered}"
    );
    assert!(
        !rendered.contains("1 —"),
        "expected no trailing '—' placeholder when there is no comparison delta:\n{rendered}"
    );
}

#[test]
fn usage_detail_falls_back_to_min_active_window_across_buckets() {
    let now = fixed_now();
    let id: AccountId = "agy-host".parse().expect("id");
    let mut summaries = sample_summaries(now);
    summaries[0].account_id = id.clone();
    summaries[0].provider = ProviderKind::Agy;

    let mut status = AccountStatus::empty(id);
    status.last_probed_at = Some(now);
    status.windows.push(QuotaWindow {
        bucket: "gemini".parse().expect("bucket"),
        window_name: "5h".to_owned(),
        remaining: RemainingPercent::rounded_up(57.0),
        resets_at: Some(now + Duration::hours(3)),
        remaining_hundredths: None,
    });
    status.windows.push(QuotaWindow {
        bucket: "gemini".parse().expect("bucket"),
        window_name: "week".to_owned(),
        remaining: RemainingPercent::rounded_up(15.0),
        resets_at: Some(now + Duration::days(4)),
        remaining_hundredths: None,
    });
    status.windows.push(QuotaWindow {
        bucket: "claude".parse().expect("bucket"),
        window_name: "5h".to_owned(),
        remaining: RemainingPercent::rounded_up(5.0),
        resets_at: Some(now - Duration::minutes(10)),
        remaining_hundredths: None,
    });

    let mut state = TelemetryState::default();
    state.set_summaries(summaries, None);
    let rendered = render_frame(
        &state,
        &[status],
        now,
        Viewport::LAPTOP,
        ColorCapability::Monochrome,
    )
    .text();
    assert!(
        rendered.contains("15% left"),
        "expected minimum active window across buckets (15% left), ignoring expired 5%:\n{rendered}"
    );
    assert!(
        !rendered.contains("Quota           unknown"),
        "expected detail panel Quota not to say unknown:\n{rendered}"
    );
}

#[test]
fn daily_tokens_single_day_renders_concise_bar_without_empty_baseline() {
    let now = fixed_now();
    let summaries = vec![sample_summaries(now)[0].clone()];
    let mut state = TelemetryState::default();
    state.set_summaries(summaries, None);
    let rendered = render_frame(
        &state,
        &[],
        now,
        Viewport::LAPTOP,
        ColorCapability::Monochrome,
    )
    .text();
    assert!(rendered.contains("Daily tokens"), "{rendered}");
    assert!(
        rendered.contains("1 day in selected period"),
        "expected single-day label:\n{rendered}"
    );
    assert!(
        !rendered.contains("▁▁▁▁▁"),
        "expected no long empty baseline for 1-day chart:\n{rendered}"
    );
}
