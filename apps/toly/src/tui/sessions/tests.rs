use super::*;
use crate::tui::testing::fixtures::{
    SAMPLE_COMBINING_TEXT, SAMPLE_LONG_PATH, SAMPLE_WIDE_TEXT, fixed_now,
};
use crate::tui::testing::{ColorCapability, RenderedFrame, SELECTION_MARKER, Viewport};
use chrono::{Duration, Utc};
use std::path::Path;
use toly_core::{ProviderKind, ResumeMode};
use toly_providers::{ProviderSession, SessionState};

fn sample_report_at(now: DateTime<Utc>) -> SessionScanReport {
    SessionScanReport {
        sessions: vec![
            ListedSession {
                account_id: "codex-work".parse().expect("id"),
                provider: ProviderKind::Codex,
                session: ProviderSession {
                    id: "01a2343b-7a3b-7bf0-a1cc-4d02cf6075e5".parse().expect("sid"),
                    title: Some("Fix MCP auth".to_owned()),
                    directory: Some(PathBuf::from("/repo/toly")),
                    updated_at: now - Duration::minutes(5),
                    state: SessionState::Active,
                },
                account_active_pids: 1,
            },
            ListedSession {
                account_id: "agy-work".parse().expect("id"),
                provider: ProviderKind::Agy,
                session: ProviderSession {
                    id: "fadf08ab-de3a-4f14-bb6f-dd741dbc1d99".parse().expect("sid"),
                    title: Some("Investigate locks".to_owned()),
                    directory: None,
                    updated_at: now - Duration::minutes(10),
                    state: SessionState::LikelyActive,
                },
                account_active_pids: 1,
            },
            ListedSession {
                account_id: "claude-main".parse().expect("id"),
                provider: ProviderKind::Claude,
                session: ProviderSession {
                    id: "52b5f9f1-87f7-41c9-a126-08096f396a66".parse().expect("sid"),
                    title: Some("Refactor routing".to_owned()),
                    directory: Some(PathBuf::from("/repo/toly")),
                    updated_at: now - Duration::hours(2),
                    state: SessionState::Saved,
                },
                account_active_pids: 0,
            },
        ],
        warnings: vec![],
    }
}

fn sample_report() -> SessionScanReport {
    sample_report_at(Utc::now())
}

fn populated_report(now: DateTime<Utc>, count: usize) -> SessionScanReport {
    let sessions = (0..count)
        .map(|index| ListedSession {
            account_id: "codex-work".parse().expect("id"),
            provider: ProviderKind::Codex,
            session: ProviderSession {
                id: format!("00000000-0000-0000-0000-{index:012x}")
                    .parse()
                    .expect("sid"),
                title: Some(format!("Cached conversation {index:03}")),
                directory: Some(PathBuf::from(format!("/repo/folder-{:02}", index / 8))),
                updated_at: now - Duration::minutes(i64::try_from(index).expect("minutes")),
                state: SessionState::Saved,
            },
            account_active_pids: 0,
        })
        .collect();
    SessionScanReport {
        sessions,
        warnings: vec![],
    }
}

fn assert_local_snapshot(name: &str, actual: &str) {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("src/tui/snapshots")
        .join(format!("{name}.txt"));
    if std::env::var_os("UPDATE_SNAPSHOTS").is_some() {
        std::fs::write(&path, actual).expect("write snapshot");
    }
    let expected = std::fs::read_to_string(&path).expect("read snapshot");
    assert_eq!(actual, expected, "snapshot {name} changed");
}

fn render_mono(state: &SessionsState, viewport: Viewport) -> RenderedFrame {
    render_capability(state, viewport, ColorCapability::Monochrome)
}

fn render_capability(
    state: &SessionsState,
    viewport: Viewport,
    capability: ColorCapability,
) -> RenderedFrame {
    let theme = capability.native_theme();
    RenderedFrame::draw(viewport, |frame| {
        SessionsFrame {
            state,
            theme: &theme,
        }
        .render(frame, frame.area());
    })
}

#[track_caller]
fn assert_responsive_invariants(
    frame: &RenderedFrame,
    capability: ColorCapability,
    footer_hints: &[&str],
    marker: &str,
    required: &[&str],
) -> String {
    frame.assert_bounds();
    frame.assert_color_capability(capability);
    let footer_y = frame.viewport().footer_row();
    frame.assert_footer_at(footer_y, footer_hints);
    frame.assert_unique_marker(marker);
    let text = frame.single_spaced_text();
    for needle in required {
        assert!(
            text.contains(needle),
            "missing `{needle}` at {} in:\n{text}",
            frame.viewport()
        );
    }
    text
}

fn screen(state: &SessionsState) -> String {
    render_mono(state, Viewport::MINIMUM).single_spaced_text()
}

#[test]
fn renders_active_and_open_sessions_and_filters_with_f() {
    let now = fixed_now();
    let mut state = SessionsState::new(
        PathBuf::from("/repo/toly"),
        SessionFilter::for_directory(Some(PathBuf::from("/repo/toly"))),
        vec![],
    );
    state.set_test_clock(now, None);
    let loading = screen(&state);
    assert!(loading.contains("Scanning provider profiles"));

    state.set_report(sample_report_at(now));
    state.set_test_clock(now, Some(12));
    let rendered = screen(&state);
    assert!(rendered.contains("▾ /repo/toly"));
    assert!(rendered.contains("Fix MCP auth"));
    assert!(rendered.contains("codex-work"));
    assert!(rendered.contains("active, 5m ago"));
    assert!(rendered.contains("Refactor routing"));
    assert!(rendered.contains("claude-main"));
    assert!(rendered.contains("2h ago"));
    // Current-folder mode collapses other folders below as `▸ <folder>   <count>`.
    let raw_rendered = render_mono(&state, Viewport::MINIMUM).text();
    assert!(
        raw_rendered.contains("▸ other / no folder   1"),
        "{raw_rendered}"
    );
    assert!(!rendered.contains("Investigate locks"));

    // Move down to the collapsed other folder and press Enter to expand to all folders.
    state.handle_key(KeyCode::Down, KeyModifiers::NONE);
    state.handle_key(KeyCode::Down, KeyModifiers::NONE);
    assert_eq!(
        state.handle_key(KeyCode::Enter, KeyModifiers::NONE),
        SessionsEffect::Reload
    );
    assert!(state.filter().directory.is_none());
    let all_folders = screen(&state);
    assert!(all_folders.contains("▾ other / no folder"));
    assert!(all_folders.contains("Investigate locks"));

    // Press `f` to enter Find mode, filter for "Refactor", and accept with Enter.
    assert_eq!(
        state.handle_key(KeyCode::Char('f'), KeyModifiers::NONE),
        SessionsEffect::None
    );
    for ch in "Refactor".chars() {
        state.handle_key(KeyCode::Char(ch), KeyModifiers::NONE);
    }
    state.handle_key(KeyCode::Enter, KeyModifiers::NONE);
    let filtered = screen(&state);
    assert!(filtered.contains("Find Refactor (1 of 3)"));
    assert!(filtered.contains("Refactor routing"));
    assert!(!filtered.contains("Fix MCP auth"));

    let SessionsEffect::Launch(boxed) = state.handle_key(KeyCode::Enter, KeyModifiers::NONE) else {
        panic!("expected Launch");
    };
    let (_, req) = *boxed;
    assert_eq!(
        req.resume,
        Some(ResumeMode::Id(
            "52b5f9f1-87f7-41c9-a126-08096f396a66".parse().expect("sid")
        ))
    );
}

#[test]
fn toggles_scope_between_folder_and_all() {
    let mut state = SessionsState::new(
        PathBuf::from("/repo/toly"),
        SessionFilter::for_directory(Some(PathBuf::from("/repo/toly"))),
        vec![],
    );
    assert_eq!(
        state.handle_key(KeyCode::Char('a'), KeyModifiers::NONE),
        SessionsEffect::Reload
    );
    assert!(state.filter().directory.is_none());
    assert_eq!(
        state.handle_key(KeyCode::Char('a'), KeyModifiers::NONE),
        SessionsEffect::Reload
    );
    assert_eq!(
        state.filter().directory.as_deref(),
        Some(Path::new("/repo/toly"))
    );
}

#[test]
fn load_more_raises_recent_cap_and_clear_scope_resets_filters() {
    let mut state = SessionsState::new(
        PathBuf::from("/repo/toly"),
        SessionFilter {
            provider: Some(ProviderKind::Claude),
            account: Some("claude-main".parse().expect("id")),
            directory: Some(PathBuf::from("/repo/toly")),
            limit_per_account: DEFAULT_SESSION_LIMIT,
        },
        vec![],
    );
    state.set_report(sample_report());
    let rendered = screen(&state);
    assert!(!rendered.contains('·'), "no middot allowed:\n{rendered}");

    // Pressing `m` first reveals any extra cached sessions (or raises cap & reloads when all shown).
    let effect = state.handle_key(KeyCode::Char('m'), KeyModifiers::NONE);
    if effect == SessionsEffect::None {
        assert_eq!(
            state.handle_key(KeyCode::Char('m'), KeyModifiers::NONE),
            SessionsEffect::Reload
        );
    }
    assert_eq!(
        state.filter().limit_per_account,
        DEFAULT_SESSION_LIMIT + LOAD_MORE_STEP
    );
    state.set_report(sample_report());

    // Clear scope drops folder, provider, account, and active query.
    state.handle_key(KeyCode::Char('f'), KeyModifiers::NONE);
    state.handle_key(KeyCode::Char('x'), KeyModifiers::NONE);
    state.handle_key(KeyCode::Enter, KeyModifiers::NONE);
    assert_eq!(
        state.handle_key(KeyCode::Char('c'), KeyModifiers::NONE),
        SessionsEffect::Reload
    );
    assert!(state.filter().directory.is_none());
    assert!(state.filter().provider.is_none());
    assert!(state.filter().account.is_none());
    assert!(state.query.is_empty());
    assert!(!state.has_scope_restriction());
}

#[test]
fn ctrl_c_quits_even_while_help_or_search_is_open() {
    let mut state = SessionsState::default();
    state.handle_key(KeyCode::Char('?'), KeyModifiers::NONE);
    assert_eq!(
        state.handle_key(KeyCode::Char('c'), KeyModifiers::CONTROL),
        SessionsEffect::Quit
    );
    state.handle_key(KeyCode::Char('q'), KeyModifiers::NONE);
    assert!(!state.help);

    state.handle_key(KeyCode::Char('f'), KeyModifiers::NONE);
    assert_eq!(
        state.handle_key(KeyCode::Char('c'), KeyModifiers::CONTROL),
        SessionsEffect::Quit
    );
}

#[test]
fn find_allows_up_down_pick_and_esc_restores_previous_query() {
    let now = fixed_now();
    let mut state = SessionsState::new(
        PathBuf::from("/repo/toly"),
        SessionFilter::for_directory(Some(PathBuf::from("/repo/toly"))),
        vec![],
    );
    state.set_report(sample_report_at(now));

    // Apply initial filter matching both sessions in /repo/toly via folder/repo text.
    state.handle_key(KeyCode::Char('f'), KeyModifiers::NONE);
    for ch in "toly".chars() {
        state.handle_key(KeyCode::Char(ch), KeyModifiers::NONE);
    }
    state.handle_key(KeyCode::Enter, KeyModifiers::NONE);
    assert_eq!(state.query_text(), "toly");

    // Re-enter Find, edit query, then Esc restores previous "toly" query.
    state.handle_key(KeyCode::Char('f'), KeyModifiers::NONE);
    state.handle_key(KeyCode::Char('z'), KeyModifiers::NONE);
    assert_eq!(state.query_text(), "tolyz");
    state.handle_key(KeyCode::Esc, KeyModifiers::NONE);
    assert!(!state.is_searching());
    assert_eq!(state.query_text(), "toly");

    // Enter Find again, move Down to pick the second matching session, Enter keeps that pick.
    state.handle_key(KeyCode::Char('f'), KeyModifiers::NONE);
    state.handle_key(KeyCode::Down, KeyModifiers::NONE);
    state.handle_key(KeyCode::Enter, KeyModifiers::NONE);
    let SessionsEffect::Launch(boxed) = state.handle_key(KeyCode::Enter, KeyModifiers::NONE) else {
        panic!("expected Launch on picked search result");
    };
    assert_eq!(
        boxed.1.resume,
        Some(ResumeMode::Id(
            "52b5f9f1-87f7-41c9-a126-08096f396a66".parse().expect("sid")
        ))
    );
}

#[test]
fn empty_current_folder_offers_all_folders_and_activates_on_enter() {
    let mut state = SessionsState::new(
        PathBuf::from("/repo/empty"),
        SessionFilter::for_directory(Some(PathBuf::from("/repo/empty"))),
        vec![],
    );
    state.set_report(SessionScanReport::default());
    let frame = render_mono(&state, Viewport::MINIMUM);
    frame.assert_layout_invariants(
        ColorCapability::Monochrome,
        &["Enter All folders", "Esc Back", "/ Menu", "? Help"],
        SELECTION_MARKER,
        &["No sessions in current folder.", "Show all folders"],
    );

    // Default focused row in empty current folder is "Show all folders".
    assert_eq!(
        state.handle_key(KeyCode::Enter, KeyModifiers::NONE),
        SessionsEffect::Reload
    );
    assert!(state.filter().directory.is_none());
}

#[test]
fn partial_scan_error_shows_warning_while_keeping_sessions() {
    let now = fixed_now();
    let mut report = sample_report_at(now);
    report.warnings.push((
        "codex-home".parse().expect("id"),
        "profile directory missing".to_owned(),
    ));
    let mut state = SessionsState::new(
        PathBuf::from("/repo/toly"),
        SessionFilter::for_directory(Some(PathBuf::from("/repo/toly"))),
        vec![],
    );
    state.set_test_clock(now, Some(5));
    state.set_report(report);

    let text = screen(&state);
    assert!(text.contains("Fix MCP auth"));
    assert!(text.contains("codex-home: profile directory missing"));
}

#[test]
fn help_renders_here_and_everywhere_and_closes_on_esc_q_or_question() {
    let mut state = SessionsState::new(
        PathBuf::from("/repo/toly"),
        SessionFilter::for_directory(Some(PathBuf::from("/repo/toly"))),
        vec![],
    );
    state.set_report(sample_report());
    state.handle_key(KeyCode::Char('?'), KeyModifiers::NONE);
    assert!(state.is_help());

    for viewport in Viewport::ALL {
        let text = render_mono(&state, viewport).single_spaced_text();
        assert!(text.contains("Here"), "{text}");
        assert!(text.contains("Everywhere"), "{text}");
    }

    state.handle_key(KeyCode::Esc, KeyModifiers::NONE);
    assert!(!state.is_help());
    state.handle_key(KeyCode::Char('?'), KeyModifiers::NONE);
    state.handle_key(KeyCode::Char('?'), KeyModifiers::NONE);
    assert!(!state.is_help());
}

#[test]
fn accept_at_80x24_and_128x38_with_no_color_including_wide_and_long_paths() {
    let now = fixed_now();
    let long_dir = PathBuf::from(SAMPLE_LONG_PATH);
    let mut state = SessionsState::new(
        long_dir.clone(),
        SessionFilter::for_directory(Some(long_dir.clone())),
        vec!["--model".to_owned(), "opus".to_owned()],
    );
    state.set_test_clock(now, Some(12));
    state.set_report(SessionScanReport {
        sessions: vec![ListedSession {
            account_id: "claude-work".parse().expect("id"),
            provider: ProviderKind::Claude,
            session: ProviderSession {
                id: "52b5f9f1-87f7-41c9-a126-08096f396a66".parse().expect("sid"),
                title: Some(format!("{SAMPLE_WIDE_TEXT} {SAMPLE_COMBINING_TEXT}")),
                directory: Some(long_dir),
                updated_at: now - Duration::minutes(4),
                state: SessionState::Active,
            },
            account_active_pids: 1,
        }],
        warnings: vec![],
    });

    for viewport in Viewport::ALL {
        let frame = render_mono(&state, viewport);
        let text = assert_responsive_invariants(
            &frame,
            ColorCapability::Monochrome,
            &["Enter Resume", "Esc Back", "/ Menu", "? Help"],
            SELECTION_MARKER,
            &["claude-work", "subscription_renewal.rs"],
        );
        assert!(!text.contains('·'), "no middot allowed:\n{text}");
        assert!(
            !text.contains("Selected session"),
            "prototype sessions list is single-column without passive preview:\n{text}"
        );
    }
}

#[test]
fn sessions_list_and_sessions_empty_goldens() {
    let now = fixed_now();
    let cwd = PathBuf::from("/repo/demo");
    let mut list_state = SessionsState::new(
        cwd.clone(),
        SessionFilter::for_directory(Some(cwd.clone())),
        vec![],
    );
    list_state.set_test_clock(now, Some(12));
    list_state.set_report(SessionScanReport {
        sessions: vec![
            ListedSession {
                account_id: "claude-work".parse().expect("id"),
                provider: ProviderKind::Claude,
                session: ProviderSession {
                    id: "52b5f9f1-87f7-41c9-a126-08096f396a66".parse().expect("sid"),
                    title: Some("Fix reset display".to_owned()),
                    directory: Some(cwd.clone()),
                    updated_at: "2026-01-14T16:40:00Z".parse().expect("ts"),
                    state: SessionState::Saved,
                },
                account_active_pids: 0,
            },
            ListedSession {
                account_id: "codex-home".parse().expect("id"),
                provider: ProviderKind::Codex,
                session: ProviderSession {
                    id: "01a2343b-7a3b-7bf0-a1cc-4d02cf6075e5".parse().expect("sid"),
                    title: Some("Review defaults".to_owned()),
                    directory: Some(cwd.clone()),
                    updated_at: "2026-01-12T09:10:00Z".parse().expect("ts"),
                    state: SessionState::Saved,
                },
                account_active_pids: 0,
            },
        ],
        warnings: vec![],
    });
    let list_frame = render_mono(&list_state, Viewport::MINIMUM);
    list_frame.assert_layout_invariants(
        ColorCapability::Monochrome,
        &[
            "Enter Resume",
            "f Find",
            "a All folders",
            "Esc Back",
            "/ Menu",
            "? Help",
        ],
        SELECTION_MARKER,
        &[
            "▾ /repo/demo",
            "Fix reset display",
            "claude-work",
            "Yesterday 16:40",
            "Review defaults",
            "codex-home",
            "Mon 09:10",
        ],
    );
    assert_local_snapshot("sessions-list", &list_frame.text());

    let mut empty_state =
        SessionsState::new(cwd.clone(), SessionFilter::for_directory(Some(cwd)), vec![]);
    empty_state.set_test_clock(now, Some(12));
    empty_state.set_report(SessionScanReport::default());
    let empty_frame = render_mono(&empty_state, Viewport::MINIMUM);
    empty_frame.assert_layout_invariants(
        ColorCapability::Monochrome,
        &["Enter All folders", "Esc Back", "/ Menu", "? Help"],
        SELECTION_MARKER,
        &["No sessions in current folder.", "Show all folders"],
    );
    assert_local_snapshot("sessions-empty", &empty_frame.text());
}

proptest::proptest! {
    #![proptest_config(proptest::test_runner::Config::with_cases(48))]

    #[test]
    fn sessions_navigation_filter_scope_and_focus_invariants_hold(
        keys in proptest::collection::vec(0usize..20, 0..48),
        viewport_idx in 0usize..2,
        scoped_account in proptest::bool::ANY,
    ) {
        let filter = if scoped_account {
            SessionFilter {
                provider: Some(ProviderKind::Codex),
                account: Some("codex-work".parse().expect("id")),
                directory: Some(PathBuf::from("/repo/toly")),
                limit_per_account: DEFAULT_SESSION_LIMIT,
            }
        } else {
            SessionFilter::for_directory(Some(PathBuf::from("/repo/toly")))
        };
        let mut state = SessionsState::new(PathBuf::from("/repo/toly"), filter, vec![]);
        state.set_report(sample_report());
        let palette = [
            (KeyCode::Down, KeyModifiers::NONE),
            (KeyCode::Up, KeyModifiers::NONE),
            (KeyCode::Home, KeyModifiers::NONE),
            (KeyCode::End, KeyModifiers::NONE),
            (KeyCode::PageUp, KeyModifiers::NONE),
            (KeyCode::PageDown, KeyModifiers::NONE),
            (KeyCode::Tab, KeyModifiers::NONE),
            (KeyCode::BackTab, KeyModifiers::NONE),
            (KeyCode::Char('j'), KeyModifiers::NONE),
            (KeyCode::Char('k'), KeyModifiers::NONE),
            (KeyCode::Char('a'), KeyModifiers::NONE),
            (KeyCode::Char('c'), KeyModifiers::NONE),
            (KeyCode::Char('m'), KeyModifiers::NONE),
            (KeyCode::Char('f'), KeyModifiers::NONE),
            (KeyCode::Char('r'), KeyModifiers::NONE),
            (KeyCode::Char('?'), KeyModifiers::NONE),
            (KeyCode::Esc, KeyModifiers::NONE),
            (KeyCode::Enter, KeyModifiers::NONE),
            (KeyCode::Backspace, KeyModifiers::NONE),
            (KeyCode::Char('u'), KeyModifiers::CONTROL),
        ];
        for idx in keys {
            let (code, mods) = palette[idx];
            let effect = state.handle_key(code, mods);
            if effect == SessionsEffect::Reload {
                state.set_report(sample_report());
            }
            // Focus exclusivity: help and search are never open simultaneously.
            proptest::prop_assert!(!(state.help && state.searching));
            // Cap bounds.
            proptest::prop_assert!(state.filter().limit_per_account >= DEFAULT_SESSION_LIMIT);
            proptest::prop_assert!(state.filter().limit_per_account <= MAX_SESSION_LIMIT);
            // Cursor bounds against visible folder + session + action display rows.
            let rows = state.display_rows();
            if rows.is_empty() {
                proptest::prop_assert_eq!(state.cursor, 0);
            } else {
                proptest::prop_assert!(state.cursor < rows.len());
            }
            // Query cursor invariant.
            proptest::prop_assert!(state.query.cursor() <= state.query.len_chars());
        }

        // Ctrl+C always quits regardless of state.
        proptest::prop_assert_eq!(
            state.handle_key(KeyCode::Char('c'), KeyModifiers::CONTROL),
            SessionsEffect::Quit
        );

        let viewport = Viewport::ALL[viewport_idx];
        let captured = render_mono(&state, viewport);
        captured.assert_bounds();
        captured.assert_monochrome();
        let footer_y = viewport.footer_row();
        if state.is_help() {
            captured.assert_footer_at(footer_y, &["Esc Close"]);
        } else {
            captured.assert_unique_marker(SELECTION_MARKER);
            captured.assert_footer_at(footer_y, &["Esc"]);
        }
    }
}

#[test]
fn resume_keeps_owner_and_forwarded_arguments() {
    let forwarded = vec![
        "--model".to_owned(),
        "claude-opus-4".to_owned(),
        "--verbose".to_owned(),
    ];
    let mut state = SessionsState::new(
        PathBuf::from("/repo/toly"),
        SessionFilter::for_directory(Some(PathBuf::from("/repo/toly"))),
        forwarded.clone(),
    );
    state.set_report(sample_report());

    let frame = render_mono(&state, Viewport::MINIMUM);
    let text = frame.single_spaced_text();
    assert!(
        !text.contains("Toly / Sessions"),
        "unexpected title:\n{text}"
    );
    assert!(text.contains("▾ "), "missing collapsible folder:\n{text}");
    assert!(
        text.contains("claude-main"),
        "owner must be visible before Enter:\n{text}"
    );
    assert!(
        text.contains("Refactor routing"),
        "title must be visible before Enter:\n{text}"
    );

    // Move to the second session in /repo/toly (claude-main) and press Enter.
    state.handle_key(KeyCode::Down, KeyModifiers::NONE);
    let SessionsEffect::Launch(boxed) = state.handle_key(KeyCode::Enter, KeyModifiers::NONE) else {
        panic!("expected Launch on session row");
    };
    let (asked, req) = *boxed;
    assert_eq!(asked, "claude (claude-main)");
    assert_eq!(req.account, Some("claude-main".parse().expect("id")));
    assert_eq!(req.provider, Some(ProviderKind::Claude));
    assert_eq!(
        req.resume,
        Some(ResumeMode::Id(
            "52b5f9f1-87f7-41c9-a126-08096f396a66".parse().expect("sid")
        ))
    );
    assert_eq!(req.args, forwarded);
}

#[test]
fn owner_and_folder_visible_at_each_tier() {
    let now = fixed_now();
    let mut state = SessionsState::new(
        PathBuf::from("/repo/demo"),
        SessionFilter::for_directory(None),
        vec![],
    );
    state.set_test_clock(now, Some(12));
    state.set_report(sample_report_at(now));

    for viewport in Viewport::TARGETS {
        let text = render_mono(&state, viewport).single_spaced_text();
        assert!(
            text.contains("claude-main"),
            "owner missing at {viewport}:\n{text}"
        );
        assert!(
            text.contains("/repo/toly"),
            "folder missing at {viewport}:\n{text}"
        );
        assert!(
            text.contains("Refactor routing"),
            "title missing at {viewport}:\n{text}"
        );
    }
}

#[test]
fn responsive_sessions_goldens_cover_all_target_tiers() {
    let now = fixed_now();
    let mut state = SessionsState::new(
        PathBuf::from("/repo/folder-00"),
        SessionFilter::for_directory(None),
        vec!["--model".to_owned(), "opus".to_owned()],
    );
    state.set_test_clock(now, Some(12));
    state.set_report(populated_report(now, 32));

    for viewport in Viewport::TARGETS {
        for capability in [ColorCapability::Monochrome, ColorCapability::TrueColor] {
            let frame = render_capability(&state, viewport, capability);
            frame.assert_bounds();
            frame.assert_color_capability(capability);
            let text = frame.single_spaced_text();
            assert!(
                text.contains("codex-work"),
                "owner missing at {viewport}:\n{text}"
            );
            assert!(
                text.contains("/repo/folder-00"),
                "folder missing at {viewport}:\n{text}"
            );
            if capability == ColorCapability::Monochrome {
                assert_local_snapshot(&format!("sessions-responsive-{viewport}"), &frame.text());
            }
        }
    }
}

#[test]
fn resize_keeps_collapsed_folders_and_selected_session() {
    let now = fixed_now();
    let cwd = PathBuf::from("/repo/demo");
    let filter = SessionFilter::for_directory(None);
    let mut state = SessionsState::new(cwd.clone(), filter.clone(), vec![]);
    state.set_test_clock(now, Some(12));
    state.set_report(populated_report(now, 24));

    // Collapse folder 1 (in all-folders mode) after revealing all cached sessions.
    state.handle_key(KeyCode::Char('m'), KeyModifiers::NONE);
    for _ in 0..8 {
        state.handle_key(KeyCode::Down, KeyModifiers::NONE);
    }
    state.handle_key(KeyCode::Enter, KeyModifiers::NONE); // collapse folder 1
    state.handle_key(KeyCode::Down, KeyModifiers::NONE); // folder 2
    state.handle_key(KeyCode::Down, KeyModifiers::NONE); // first session in folder 2
    let selected = state.selected_key();
    let before = render_mono(&state, Viewport::LAPTOP).single_spaced_text();

    let cached = (state.report.clone(), Instant::now());
    state.open_cached(cwd, filter, vec![], Some(cached));
    let after = render_mono(&state, Viewport::FULL_SCREEN).single_spaced_text();

    assert_eq!(state.selected_key(), selected);
    assert!(before.contains("Cached conversation 016"));
    assert!(after.contains("Cached conversation 016"));
    assert!(state.display_rows().iter().any(|row| matches!(
        row,
        DisplayRow::Folder {
            key: Some(path),
            expanded: false,
            ..
        } if path == Path::new("/repo/folder-01")
    )));
}

#[test]
fn overflow_reaches_last_cached_session() {
    let now = fixed_now();
    let mut state = SessionsState::new(
        PathBuf::from("/repo/demo"),
        SessionFilter::for_directory(None),
        vec![],
    );
    state.set_report(populated_report(now, 48));

    // Before `m`, each tier caps visible sessions by height and offers a muted `<n> more` row.
    let min_text = render_mono(&state, Viewport::COMPACT).single_spaced_text();
    assert!(
        min_text.contains("42 more"),
        "expected `42 more` at 80x24:\n{min_text}"
    );
    let full_text = render_mono(&state, Viewport::FULL_SCREEN).single_spaced_text();
    assert!(
        full_text.contains("27 more"),
        "expected `27 more` at 200x55:\n{full_text}"
    );

    // Expanding `<n> more` (via `m`) lets End reach the last cached session.
    state.handle_key(KeyCode::Char('m'), KeyModifiers::NONE);
    state.handle_key(KeyCode::End, KeyModifiers::NONE);

    for viewport in Viewport::TARGETS {
        let text = render_mono(&state, viewport).single_spaced_text();
        assert!(
            text.contains("Cached conversation 047"),
            "last cached session missing at {viewport}:\n{text}"
        );
    }
}

#[test]
fn cached_session_selection_survives_refresh() {
    let cwd = PathBuf::from("/repo/toly");
    let filter = SessionFilter::for_directory(Some(cwd.clone()));
    let cached_at = Instant::now()
        .checked_sub(std::time::Duration::from_secs(30))
        .unwrap_or_else(Instant::now);
    let mut state = SessionsState::default();
    state.open_cached(cwd, filter, vec![], Some((sample_report(), cached_at)));
    assert!(state.is_refreshing());
    let cached_view = screen(&state);
    assert!(cached_view.contains("Fix MCP auth"));

    // Select the second session (claude-main) while cached results are refreshing.
    state.handle_key(KeyCode::Down, KeyModifiers::NONE);
    let target_sid = "52b5f9f1-87f7-41c9-a126-08096f396a66";

    // A fresh scan adds a newer session at the top, shifting claude-main down.
    let mut refreshed = sample_report();
    refreshed.sessions.insert(
        0,
        ListedSession {
            account_id: "codex-home".parse().expect("id"),
            provider: ProviderKind::Codex,
            session: ProviderSession {
                id: "aaaaaaaa-bbbb-4ccc-8ddd-eeeeeeeeeeee".parse().expect("sid"),
                title: Some("Newest session".to_owned()),
                directory: Some(PathBuf::from("/repo/toly")),
                updated_at: Utc::now(),
                state: SessionState::Saved,
            },
            account_active_pids: 0,
        },
    );
    state.set_report(refreshed);
    assert!(!state.is_refreshing());

    // A subsequent failed scan retains prior results, cached age, selection, and error notice.
    state.set_report(SessionScanReport {
        sessions: vec![],
        warnings: vec![(
            "codex-work".parse().expect("id"),
            "scan timed out".to_owned(),
        )],
    });
    assert!(
        !state.visible().is_empty(),
        "failed refresh must retain prior cached sessions"
    );
    assert!(
        state
            .notice
            .as_deref()
            .is_some_and(|n| n.contains("scan timed out")),
        "failed refresh must retain error cause"
    );
    let SessionsEffect::Launch(boxed) = state.handle_key(KeyCode::Enter, KeyModifiers::NONE) else {
        panic!("selection must stay on claude-main session");
    };
    assert_eq!(
        boxed.1.resume,
        Some(ResumeMode::Id(target_sid.parse().expect("sid")))
    );
}

#[test]
fn late_filter_result_cannot_replace_scope() {
    let cwd = PathBuf::from("/repo/toly");
    let current_filter = SessionFilter::for_directory(Some(cwd.clone()));
    let mut state = SessionsState::new(cwd, current_filter.clone(), vec![]);
    state.set_report(sample_report());

    // User switches scope to all folders (`a`), triggering a new scan.
    assert_eq!(
        state.handle_key(KeyCode::Char('a'), KeyModifiers::NONE),
        SessionsEffect::Reload
    );
    assert!(state.filter().directory.is_none());

    // Late response for the previous current-folder filter must be rejected.
    let stale_report = SessionScanReport {
        sessions: vec![],
        warnings: vec![("codex-work".parse().expect("id"), "stale".to_owned())],
    };
    assert!(
        !state.apply_report_for(&current_filter, stale_report),
        "stale filter result must be rejected"
    );
    assert!(state.filter().directory.is_none());
    assert!(state.is_refreshing());
    assert!(state.notice.is_none());
}

fn sessions_across_two_folders(cwd: &Path, now: chrono::DateTime<Utc>) -> Vec<ListedSession> {
    let mut sessions = Vec::new();
    for idx in 0..18 {
        sessions.push(ListedSession {
            account_id: "viviane".parse().expect("id"),
            provider: ProviderKind::Agy,
            session: ProviderSession {
                id: format!("11111111-1111-4111-8111-{idx:012}")
                    .parse()
                    .expect("sid"),
                title: Some(format!("Toly session {idx:02}")),
                directory: Some(cwd.to_path_buf()),
                updated_at: now - Duration::minutes(i64::from(idx)),
                state: SessionState::Saved,
            },
            account_active_pids: 0,
        });
    }
    for idx in 0..2 {
        sessions.push(ListedSession {
            account_id: "claude-work".parse().expect("id"),
            provider: ProviderKind::Claude,
            session: ProviderSession {
                id: format!("22222222-2222-4222-8222-{idx:012}")
                    .parse()
                    .expect("sid"),
                title: Some(format!("Dotfiles session {idx:02}")),
                directory: Some(PathBuf::from("/repo/dotfiles")),
                updated_at: now - Duration::hours(1 + i64::from(idx)),
                state: SessionState::Saved,
            },
            account_active_pids: 0,
        });
    }
    sessions
}

#[test]
fn prototype_sessions_layout_height_collapsed_folders_and_more() {
    let now = fixed_now();
    let cwd = PathBuf::from("/repo/toly");
    let sessions = sessions_across_two_folders(&cwd, now);

    let mut state =
        SessionsState::new(cwd.clone(), SessionFilter::for_directory(Some(cwd)), vec![]);
    state.set_test_clock(now, Some(5));
    state.set_report(SessionScanReport {
        sessions,
        warnings: vec![],
    });

    // At 80x24: capped at 6 sessions -> "12 more"; footer hides p/u/c/m/r.
    let compact = render_mono(&state, Viewport::COMPACT);
    let compact_text = assert_responsive_invariants(
        &compact,
        ColorCapability::Monochrome,
        &[
            "Enter Resume",
            "Esc Back",
            "f Find",
            "a All folders",
            "/ Menu",
            "? Help",
        ],
        SELECTION_MARKER,
        &["▾ /repo/toly", "12 more", "▸ /repo/dotfiles 2"],
    );
    assert!(
        compact.text().contains("▸ /repo/dotfiles   2"),
        "{}",
        compact.text()
    );
    assert!(!compact_text.contains("Conversations"), "{compact_text}");
    assert!(!compact_text.contains('·'), "{compact_text}");
    assert!(
        !compact_text.contains("c Clear")
            && !compact_text.contains("m More")
            && !compact_text.contains("r Reload"),
        "{compact_text}"
    );

    // At 120x40: grows with height -> 14 sessions -> "4 more", and footer adds p Provider & u Account.
    let laptop = render_mono(&state, Viewport::LAPTOP);
    let laptop_text = assert_responsive_invariants(
        &laptop,
        ColorCapability::Monochrome,
        &[
            "Enter Resume",
            "Esc Back",
            "f Find",
            "a All folders",
            "p Provider",
            "u Account",
            "/ Menu",
            "? Help",
        ],
        SELECTION_MARKER,
        &[
            "▾ /repo/toly",
            "Toly session 13",
            "4 more",
            "▸ /repo/dotfiles 2",
        ],
    );
    assert!(
        laptop.text().contains("▸ /repo/dotfiles   2"),
        "{}",
        laptop.text()
    );
    assert!(!laptop_text.contains("Toly session 14"), "{laptop_text}");
    assert!(!laptop_text.contains("Load more"), "{laptop_text}");
    assert!(!laptop_text.contains("Selected session"), "{laptop_text}");

    // At 200x55: grows to show all 18 sessions without "<n> more".
    let full = render_mono(&state, Viewport::FULL_SCREEN);
    let full_text = full.single_spaced_text();
    assert!(full_text.contains("Toly session 17"), "{full_text}");
    assert!(!full_text.contains(" more"), "{full_text}");
    assert!(
        full.text().contains("▸ /repo/dotfiles   2"),
        "{}",
        full.text()
    );
}

#[test]
fn p_and_u_open_provider_and_account_filters() {
    let now = fixed_now();
    let mut state = SessionsState::new(
        PathBuf::from("/repo/toly"),
        SessionFilter::for_directory(Some(PathBuf::from("/repo/toly"))),
        vec![],
    );
    state.set_report(sample_report_at(now));

    // `p` opens Provider filter sheet.
    assert_eq!(
        state.handle_key(KeyCode::Char('p'), KeyModifiers::NONE),
        SessionsEffect::None
    );
    let provider_frame = render_mono(&state, Viewport::COMPACT);
    let provider_text = provider_frame.assert_layout_invariants(
        ColorCapability::Monochrome,
        &["Up/Down Choose", "Enter Apply", "Esc Cancel"],
        SELECTION_MARKER,
        &["Agent", "All (current)", "Claude Code", "Codex"],
    );
    assert!(!provider_text.contains('·'), "{provider_text}");

    // Esc cancels without setting provider filter.
    assert_eq!(
        state.handle_key(KeyCode::Esc, KeyModifiers::NONE),
        SessionsEffect::None
    );
    assert_eq!(state.filter().provider, None);

    // Open `p`, move to Antigravity (index 1), press Enter -> applies provider filter and reloads.
    state.handle_key(KeyCode::Char('p'), KeyModifiers::NONE);
    state.handle_key(KeyCode::Down, KeyModifiers::NONE);
    assert_eq!(
        state.handle_key(KeyCode::Enter, KeyModifiers::NONE),
        SessionsEffect::Reload
    );
    assert_eq!(state.filter().provider, Some(ProviderKind::Agy));

    // `u` opens Account filter sheet.
    assert_eq!(
        state.handle_key(KeyCode::Char('u'), KeyModifiers::NONE),
        SessionsEffect::None
    );
    let account_frame = render_mono(&state, Viewport::COMPACT);
    account_frame.assert_layout_invariants(
        ColorCapability::Monochrome,
        &["Up/Down Choose", "Enter Apply", "Esc Cancel"],
        SELECTION_MARKER,
        &["Account", "All (current)", "claude-main", "codex-work"],
    );

    // Move to first account and press Enter -> applies account filter and reloads.
    state.handle_key(KeyCode::Down, KeyModifiers::NONE);
    assert_eq!(
        state.handle_key(KeyCode::Enter, KeyModifiers::NONE),
        SessionsEffect::Reload
    );
    assert!(state.filter().account.is_some());
}

#[test]
fn sessions_table_of_sizes_invariants() {
    let now = fixed_now();
    let cwd = PathBuf::from("/repo/folder-00");
    let mut state = SessionsState::new(cwd, SessionFilter::for_directory(None), vec![]);
    state.set_test_clock(now, Some(5));
    state.set_report(populated_report(now, 32));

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
        let frame = render_mono(&state, viewport);
        frame.assert_bounds();
        frame.assert_monochrome();
        frame.assert_unique_marker(SELECTION_MARKER);
        frame.assert_footer_at(h - 1, &["Enter Resume", "Esc Back", "/ Menu", "? Help"]);

        let rows = frame.rows();
        assert!(
            !frame.text().contains('\u{00b7}'),
            "middot forbidden at {w}x{h}"
        );
        if w >= 120 {
            let session_row = rows
                .iter()
                .find(|r| r.contains("Cached conversation 000"))
                .expect("first session row");
            let right_edge = session_row.trim_end().chars().count();
            assert!(
                right_edge + 2 >= usize::from(w - 2),
                "session row right edge {right_edge} short of {} at {w}x{h}:\n{session_row}",
                w - 2
            );
        }
        if (w, h) == (200, 55) || (w, h) == (235, 55) {
            let body_rows = &rows[1..usize::from(h - 1)];
            let last_non_blank = body_rows
                .iter()
                .rposition(|r| !r.trim().is_empty())
                .unwrap_or(0);
            assert!(
                last_non_blank * 10 >= body_rows.len() * 7,
                "sessions list stops too high at {w}x{h}: {last_non_blank}/{}",
                body_rows.len()
            );
        }
    }
}
