use super::*;
use crate::tui::snapshots::assert_snapshot;
use crate::tui::testing::fixtures::{IsolatedTestPaths, fixed_now};
use crate::tui::testing::{ColorCapability, RenderedFrame, VIEWPORTS, Viewport};
use crate::tui::theme::Theme;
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
        today_screen.contains("Today") && today_screen.contains("Daily spend (USD"),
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

#[test]
fn usage_summary_and_detail_accept_at_both_viewports_with_no_color() {
    let now = fixed_now();
    let (mut state, statuses) = multi_day_fixture(now);

    for viewport in Viewport::ALL {
        let frame = render_frame(
            &state,
            &statuses,
            now,
            viewport,
            ColorCapability::Monochrome,
        );
        let text = frame.assert_layout_invariants(
            ColorCapability::Monochrome,
            &[
                "Enter Details",
                "f Period/group",
                "Esc Back",
                "/ Menu",
                "? Help",
            ],
            "> ",
            &[
                "Toly / Usage",
                "Last 7 days",
                "By account",
                "Updated 2m ago",
                "Tokens",
                "Cache hit",
                "Spend (estimate)",
                "Sessions",
                "Daily spend (USD, est.)",
                "claude-work",
                "codex-home",
                "Period and grouping",
            ],
        );
        assert!(!text.contains("NaN"), "{text}");

        // Wide viewport (128x38) renders a passive preview with no selection marker or reverse video.
        if viewport == Viewport::WIDE {
            let preview_text = frame.text();
            assert!(
                preview_text.contains("account · claude-work")
                    || preview_text.contains("Spend (API-price estimate)"),
                "wide preview missing selected group details:\n{preview_text}"
            );
            let buffer = frame.buffer();
            for y in 3..viewport.rows.saturating_sub(3) {
                let mut right_row = String::new();
                for x in 72..viewport.columns {
                    let cell = &buffer[(x, y)];
                    assert!(
                        !cell.modifier.contains(Modifier::REVERSED),
                        "wide preview cell ({x},{y}) must not carry REVERSED"
                    );
                    right_row.push_str(cell.symbol());
                }
                assert!(
                    !right_row.contains("> "),
                    "wide preview row {y} must not contain selection marker: {right_row}"
                );
            }
        }
    }

    // Drill into row detail and verify both viewports under NO_COLOR.
    state.handle_key(KeyCode::Enter, KeyModifiers::NONE);
    for viewport in Viewport::ALL {
        let frame = render_frame(
            &state,
            &statuses,
            now,
            viewport,
            ColorCapability::Monochrome,
        );
        frame.assert_bounds();
        frame.assert_monochrome();
        frame.assert_reserved_footer(&["Esc Back", "/ Menu", "? Help"]);
        let text = frame.single_spaced_text();
        for expected in [
            "Toly / Usage / claude-work",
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

proptest::proptest! {
    #![proptest_config(proptest::test_runner::Config::with_cases(48))]

    #[test]
    fn usage_navigation_and_frame_invariants_hold(
        keys in proptest::collection::vec(0usize..16, 0..48),
        viewport_idx in 0usize..2,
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
        let (w, h) = VIEWPORTS[viewport_idx];
        let frame = render_frame(
            &state,
            &statuses,
            now,
            Viewport::new(w, h),
            ColorCapability::Monochrome,
        );
        frame.assert_bounds();
        frame.assert_monochrome();
        let text = frame.single_spaced_text();
        proptest::prop_assert!(text.contains("Toly / Usage"));
    }
}
