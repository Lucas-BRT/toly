use super::*;
use crate::tui::testing::{VIEWPORTS, assert_frame_invariants, rows_drawn, with_single_spaces};
use crate::tui::theme::Theme;
use chrono::{Duration, Utc};
use toly_core::{
    AccountId, AccountStatus, ContextOccupancy, ModelBucket, ProviderKind, QuotaWindow,
    RemainingPercent, SessionTelemetrySummary, SessionTurnPoint, TokenUsage,
};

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

fn screen(state: &TelemetryState, statuses: &[AccountStatus], now: DateTime<Utc>) -> String {
    let theme = Theme::default();
    with_single_spaces(&rows_drawn(|frame| {
        TelemetryFrame {
            state,
            statuses,
            now,
            theme: &theme,
        }
        .render(frame, frame.area());
    }))
}

#[test]
fn usage_renders_period_bar_cards_sparkline_table_and_quota_bar() {
    let now = Utc::now();
    let mut state = TelemetryState::default();
    state.set_summaries(sample_summaries(now), None);
    let statuses = sample_statuses(now);

    let rendered = screen(&state, &statuses, now);
    for expected in [
        "1 Home 2 Accounts 3 Sessions [4 Usage] 5 Settings 6 Doctor",
        "[Today] 7d 30d All",
        "group ‹ account ›",
        "SPEND",
        "TOKENS",
        "CACHE HIT",
        "SESSIONS",
        "DAILY SPEND (API PRICES)",
        "ACCOUNT",
        "QUOTA USED",
        "claude-work",
        "55%",
    ] {
        assert!(
            rendered.contains(expected),
            "no `{expected}` in:\n{rendered}"
        );
    }
}

#[test]
fn period_and_group_selectors_support_shortcuts_and_lock_to_edit_restore() {
    let now = Utc::now();
    let mut state = TelemetryState::default();
    state.set_summaries(sample_summaries(now), None);

    // Direct shortcuts: `p` cycles period, `g` cycles group (`Account` -> `Model`).
    assert_eq!(state.period, UsagePeriod::Today);
    state.handle_key(KeyCode::Char('p'), KeyModifiers::NONE);
    assert_eq!(state.period, UsagePeriod::Days7);
    state.handle_key(KeyCode::Char('g'), KeyModifiers::NONE);
    assert_eq!(state.group_by, TelemetryGroupBy::Model);

    // Focus Period bar via Tab: unlocked arrows move focus to Group, NEVER mutate period.
    state.handle_key(KeyCode::Tab, KeyModifiers::NONE);
    assert_eq!(state.focus, UsageFocus::Period);
    state.handle_key(KeyCode::Right, KeyModifiers::NONE);
    assert_eq!(state.focus, UsageFocus::Group);
    assert_eq!(state.period, UsagePeriod::Days7);

    // Lock group selector -> cycle -> Esc restores original.
    state.handle_key(KeyCode::Enter, KeyModifiers::NONE);
    assert!(matches!(state.locked, Some(LockedControl::Group { .. })));
    let locked_screen = screen(&state, &[], now);
    assert!(locked_screen.contains("◀ [ model ] ▶"), "{locked_screen}");
    state.handle_key(KeyCode::Right, KeyModifiers::NONE);
    assert_eq!(state.group_by, TelemetryGroupBy::Day);
    state.handle_key(KeyCode::Esc, KeyModifiers::NONE);
    assert_eq!(state.group_by, TelemetryGroupBy::Model);
    assert!(state.locked.is_none());

    // Lock group selector -> cycle -> Enter confirms.
    state.handle_key(KeyCode::Enter, KeyModifiers::NONE);
    state.handle_key(KeyCode::Right, KeyModifiers::NONE);
    state.handle_key(KeyCode::Enter, KeyModifiers::NONE);
    assert_eq!(state.group_by, TelemetryGroupBy::Day);
    assert!(state.locked.is_none());
}

#[test]
fn enter_opens_row_details_and_esc_returns_to_table() {
    let now = Utc::now();
    let mut state = TelemetryState::default();
    state.set_summaries(sample_summaries(now), None);

    assert_eq!(state.focus, UsageFocus::Table);
    state.handle_key(KeyCode::Enter, KeyModifiers::NONE);
    assert_eq!(state.focus, UsageFocus::Detail);

    let detail = screen(&state, &[], now);
    for expected in [
        "account · claude-work",
        "Spend (API prices):",
        "RECENT SESSIONS",
        "claude-sonnet-5-5",
    ] {
        assert!(detail.contains(expected), "no `{expected}` in:\n{detail}");
    }

    assert_eq!(
        state.handle_key(KeyCode::Esc, KeyModifiers::NONE),
        TelemetryEffect::None
    );
    assert_eq!(state.focus, UsageFocus::Table);
    assert_eq!(
        state.handle_key(KeyCode::Esc, KeyModifiers::NONE),
        TelemetryEffect::Back
    );
}

#[test]
fn side_panel_lines_render_compact_summary() {
    let now = Utc::now();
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
}

#[test]
fn usage_handles_empty_single_day_and_negative_savings() {
    use toly_core::AutocompactMode;
    use toly_store::CompactionEventRecord;

    let now = Utc::now();
    // 1. Empty store across Today and All renders cleanly without panics or NaN.
    let mut state = TelemetryState::default();
    for period in UsagePeriod::ALL {
        state.period = period;
        let rendered = screen(&state, &[], now);
        assert!(rendered.contains("SPEND"), "{rendered}");
        assert!(rendered.contains("$0.00"), "{rendered}");
        assert!(!rendered.contains("NaN"), "{rendered}");
        assert!(!rendered.contains("+-"), "{rendered}");
    }

    // 2. Single day + negative compaction delta renders cleanly without panics or garbage.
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

    let now = Utc::now();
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

    let mut state = TelemetryState::default();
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
fn usage_cards_render_four_complete_bordered_boxes_with_all_corners() {
    let now = Utc::now();
    let mut state = TelemetryState::default();
    state.set_summaries(sample_summaries(now), None);
    let statuses = sample_statuses(now);
    let theme = Theme::default();
    let rows = rows_drawn(|frame| {
        TelemetryFrame {
            state: &state,
            statuses: &statuses,
            now,
            theme: &theme,
        }
        .render(frame, frame.area());
    });
    let joined = rows.join("\n");
    let top_row = rows
        .iter()
        .find(|line| line.matches('╭').count() == 4)
        .unwrap_or_else(|| panic!("expected 4 card top-left corners (╭) in:\n{joined}"));
    assert_eq!(top_row.matches('╮').count(), 4, "top row:\n{top_row}");
    assert!(
        !top_row.contains('┐'),
        "broken half-border corner:\n{top_row}"
    );

    let bottom_row = rows
        .iter()
        .find(|line| line.matches('╰').count() == 4)
        .unwrap_or_else(|| panic!("expected 4 card bottom-left corners (╰) in:\n{joined}"));
    assert_eq!(
        bottom_row.matches('╯').count(),
        4,
        "bottom row:\n{bottom_row}"
    );
}

proptest::proptest! {
    #![proptest_config(proptest::test_runner::Config::with_cases(48))]

    #[test]
    fn usage_navigation_and_frame_invariants_hold(
        keys in proptest::collection::vec(0usize..15, 0..48),
        viewport_idx in 0usize..2,
    ) {
        let now = Utc::now();
        let mut state = TelemetryState::default();
        state.set_summaries(sample_summaries(now), None);
        let statuses = sample_statuses(now);
        let palette = [
            KeyCode::Down,
            KeyCode::Up,
            KeyCode::Left,
            KeyCode::Right,
            KeyCode::Tab,
            KeyCode::BackTab,
            KeyCode::Enter,
            KeyCode::Char(' '),
            KeyCode::Esc,
            KeyCode::Char('p'),
            KeyCode::Char('g'),
            KeyCode::Char('r'),
            KeyCode::Char('?'),
            KeyCode::Home,
            KeyCode::End,
        ];
        for idx in keys {
            let _ = state.handle_key(palette[idx], KeyModifiers::NONE);
            proptest::prop_assert!(!(state.help && state.locked.is_some()));
        }
        proptest::prop_assert_eq!(
            state.handle_key(KeyCode::Char('c'), KeyModifiers::CONTROL),
            TelemetryEffect::Quit
        );
        let theme = Theme::default();
        let (w, h) = VIEWPORTS[viewport_idx];
        assert_frame_invariants(w, h, &["Usage"], |frame| {
            TelemetryFrame {
                state: &state,
                statuses: &statuses,
                now,
                theme: &theme,
            }
            .render(frame, frame.area());
        });
    }
}

#[test]
fn usage_hides_empty_delta_dashes_and_shows_multi_group_agy_quota_used() {
    let now = Utc::now();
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
