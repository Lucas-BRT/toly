use super::*;
use crate::tui::snapshots::assert_snapshot;
use crate::tui::testing::{
    RenderedFrame, VIEWPORTS, Viewport, rows_drawn, rows_drawn_at, with_single_spaces,
};
use crate::tui::theme::Theme;

fn finding(level: CheckLevel, subject: &str, message: &str) -> CheckItem {
    CheckItem {
        level,
        subject: subject.to_owned(),
        message: message.to_owned(),
        advice: None,
    }
}

fn checked(findings: Vec<CheckItem>) -> DoctorState {
    let mut state = DoctorState::default();
    state.open();
    state.show(findings);
    state
}

fn press(state: &mut DoctorState, code: KeyCode) -> DoctorEffect {
    state.handle_key(code, KeyModifiers::NONE)
}

fn screen(state: &DoctorState) -> String {
    let theme = Theme::default();
    with_single_spaces(&rows_drawn(|frame| {
        DoctorFrame {
            state,
            theme: &theme,
        }
        .render(frame, frame.area());
    }))
}

fn wide_screen(state: &DoctorState) -> String {
    let theme = Theme::default();
    with_single_spaces(&rows_drawn_at(120, 40, |frame| {
        DoctorFrame {
            state,
            theme: &theme,
        }
        .render(frame, frame.area());
    }))
}

#[test]
fn problems_come_first_and_the_selected_one_is_shown_in_full_with_its_advice() {
    let long = format!("a finding that {}ends here", "goes on and ".repeat(8));
    let mut broken = finding(CheckLevel::Error, "work", &long);
    broken.advice = Some("Do this about it.");
    let state = checked(vec![
        finding(CheckLevel::Ok, "work", "binary found"),
        finding(CheckLevel::Warn, "profiles", "an orphan"),
        broken,
    ]);

    let shown = wide_screen(&state);

    assert!(shown.contains("▸ ✓ 1 checks passed"), "{shown}");
    assert!(
        !shown.lines().any(|line| line.trim() == "Doctor"),
        "{shown}"
    );
    let at = |text: &str| {
        shown
            .find(text)
            .unwrap_or_else(|| panic!("no `{text}`:\n{shown}"))
    };
    assert!(at("▸ error work") < at("warn profiles"));
    assert!(
        !shown.contains("ok work"),
        "passed checks should be collapsed:\n{shown}"
    );
    assert!(shown.contains("Checked"), "{shown}");
    assert!(shown.contains("ends here"), "{shown}");
    assert!(shown.contains("Do this about it."), "{shown}");

    let mut compact_state = state;
    press(&mut compact_state, KeyCode::Enter);
    let compact_detail = screen(&compact_state);
    assert!(compact_detail.contains("ends here"), "{compact_detail}");
    assert!(
        compact_detail.contains("Do this about it."),
        "{compact_detail}"
    );
}

#[test]
fn the_list_follows_the_selection_without_wrapping_and_can_check_again() {
    let mut state = checked(
        (0..30)
            .map(|number| finding(CheckLevel::Ok, &format!("account-{number:02}"), "fine"))
            .collect(),
    );
    press(&mut state, KeyCode::Up);
    assert_eq!(state.line, 0);
    press(&mut state, KeyCode::Enter);
    press(&mut state, KeyCode::End);
    press(&mut state, KeyCode::Down);

    let shown = screen(&state);

    assert!(shown.contains("▸ ok account-29"), "{shown}");
    assert!(!shown.contains("account-00"), "{shown}");
    assert_eq!(press(&mut state, KeyCode::Char('r')), DoctorEffect::Check);
    let refreshed = screen(&state);
    assert!(refreshed.contains("refreshing..."), "{refreshed}");
    assert!(refreshed.contains("▸ ok account-29"), "{refreshed}");
    assert_eq!(press(&mut state, KeyCode::Esc), DoctorEffect::Back);
}

#[test]
fn passed_checks_collapse_and_expand_as_one_enter_row() {
    let state = checked(vec![
        finding(CheckLevel::Warn, "mcp", "settings differ"),
        finding(CheckLevel::Ok, "permissions", "profile is accessible"),
        finding(CheckLevel::Ok, "binary", "binary found"),
    ]);
    let collapsed = screen(&state);
    assert!(collapsed.contains("▸ ✓ 2 checks passed"), "{collapsed}");
    assert!(!collapsed.contains("permissions"), "{collapsed}");

    let mut state = state;
    press(&mut state, KeyCode::Down);
    press(&mut state, KeyCode::Enter);
    let expanded = screen(&state);
    assert!(expanded.contains("▾ ✓ 2 checks passed"), "{expanded}");
    assert!(expanded.contains("permissions"), "{expanded}");
}

#[test]
fn doctor_matches_prototype_at_each_tier() {
    let state = checked(vec![
        finding(CheckLevel::Warn, "mcp", "settings differ"),
        finding(CheckLevel::Ok, "permissions", "profile is accessible"),
        finding(CheckLevel::Ok, "binary", "binary found"),
    ]);
    for (viewport, name) in [
        (Viewport::COMPACT, "doctor-80x24"),
        (Viewport::LAPTOP, "doctor-120x40"),
        (Viewport::FULL_SCREEN, "doctor-200x55"),
    ] {
        let theme = Theme::default();
        let frame = RenderedFrame::draw(viewport, |frame| {
            DoctorFrame {
                state: &state,
                theme: &theme,
            }
            .render(frame, frame.area());
        });
        assert_snapshot(name, &frame.text());
    }
}

#[test]
fn long_finding_detail_scrolls_smoothly_without_sticking_and_resets_on_selection_change() {
    let long_message = (0..18)
        .map(|i| {
            format!("detail-line-{i:02} with enough words to fill a full row in the detail box")
        })
        .collect::<Vec<_>>()
        .join("\n");
    let mut first = finding(CheckLevel::Error, "profile-perms", &long_message);
    first.advice = Some("FINAL-ADVICE-TOKEN: run chmod 600 on credentials.");
    let second = finding(CheckLevel::Ok, "binary", "ok");
    let mut state = checked(vec![first, second]);

    let initial = wide_screen(&state);
    assert!(initial.contains("detail-line-00"), "{initial}");
    assert!(!initial.contains("FINAL-ADVICE-TOKEN"), "{initial}");
    assert!(initial.contains("detail 1-"), "{initial}");

    // Scroll far past the end via PageDown / J, verify clamping prevents sticking on first Up.
    for _ in 0..20 {
        press(&mut state, KeyCode::PageDown);
    }
    let bottom = wide_screen(&state);
    assert!(bottom.contains("FINAL-ADVICE-TOKEN"), "{bottom}");
    let max_scroll = state.detail_max_scroll.get().expect("measured max scroll");
    assert!(max_scroll > 0);

    // One K / scroll up moves immediately back by 1 row (never stuck at oversized offset).
    press(&mut state, KeyCode::Char('K'));
    assert_eq!(state.detail_scroll.get(), max_scroll - 1);

    // Tab switches focus to detail pane so j/k and Home/End control detail scroll directly.
    press(&mut state, KeyCode::Tab);
    assert_eq!(state.focus, DoctorFocus::Detail);
    assert!(wide_screen(&state).contains("detail [focused]"));
    press(&mut state, KeyCode::Home);
    assert_eq!(state.detail_scroll.get(), 0);
    assert!(wide_screen(&state).contains("detail-line-00"));
    press(&mut state, KeyCode::End);
    assert!(wide_screen(&state).contains("FINAL-ADVICE-TOKEN"));

    // Tab back to list and move to next finding resets detail scroll.
    press(&mut state, KeyCode::Tab);
    assert_eq!(state.focus, DoctorFocus::List);
    press(&mut state, KeyCode::Down);
    assert_eq!(state.line, 1);
    assert_eq!(state.detail_scroll.get(), 0);
}

proptest::proptest! {
    #[test]
    fn doctor_detail_scroll_invariants_hold_for_arbitrary_findings_keys_and_sizes(
        actions in proptest::collection::vec(0u8..13, 1..40),
        paragraph_lines in 1usize..20,
        finding_count in 1usize..12,
        width in 80u16..140,
        height in 24u16..42,
    ) {
        let long_msg = (0..paragraph_lines)
            .map(|i| format!("row-{i:02}: diagnostic message explaining a check item in detail"))
            .collect::<Vec<_>>()
            .join("\n");
        let findings: Vec<CheckItem> = (0..finding_count)
            .map(|idx| CheckItem {
                level: match idx % 3 {
                    0 => CheckLevel::Error,
                    1 => CheckLevel::Warn,
                    _ => CheckLevel::Ok,
                },
                subject: format!("subject-{idx:02}"),
                message: long_msg.clone(),
                advice: Some("TAIL-ADVICE-MARKER"),
            })
            .collect();
        let mut state = checked(findings);
        let theme = Theme::default();

        for op in actions {
            let key = match op {
                0 => KeyCode::Down,
                1 => KeyCode::Up,
                2 => KeyCode::Char('j'),
                3 => KeyCode::Char('k'),
                4 => KeyCode::Char('J'),
                5 => KeyCode::Char('K'),
                6 => KeyCode::PageDown,
                7 => KeyCode::PageUp,
                8 => KeyCode::Tab,
                9 => KeyCode::Home,
                10 => KeyCode::End,
                11 => KeyCode::Char('?'),
                _ => KeyCode::Esc,
            };
            let effect = press(&mut state, key);
            if effect == DoctorEffect::Back {
                continue;
            }
            let frame = RenderedFrame::draw_at(width, height, |frame| {
                DoctorFrame {
                    state: &state,
                    theme: &theme,
                }
                .render(frame, frame.area());
            });
            frame.assert_bounds();
            frame.assert_footer_at(height - 1, &["r Recheck"]);
            if let Some(max) = state.detail_max_scroll.get() {
                assert!(state.detail_scroll.get() <= max);
            }
        }

        // Scrolling to End on any finding must always reveal the advice marker at every standard viewport.
        state.help = false;
        state.focus = DoctorFocus::Detail;
        for &(vw, vh) in &VIEWPORTS {
            press(&mut state, KeyCode::End);
            let frame = RenderedFrame::draw_at(vw, vh, |frame| {
                DoctorFrame {
                    state: &state,
                    theme: &theme,
                }
                .render(frame, frame.area());
            });
            frame.assert_bounds();
            let text = frame.single_spaced_text();
            assert!(text.contains("TAIL-ADVICE-MARKER"), "{text}");
        }
    }
}

#[test]
fn doctor_table_of_sizes_invariants() {
    use crate::tui::testing::SELECTION_MARKER;

    let mut warn = finding(CheckLevel::Warn, "mcp", "settings differ across profiles");
    warn.advice = Some("Sync MCP settings with toly doctor --fix.");
    let state = checked(vec![
        warn,
        finding(CheckLevel::Ok, "permissions", "profile is accessible"),
        finding(CheckLevel::Ok, "binary", "binary found"),
    ]);
    let theme = Theme::default();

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
            DoctorFrame {
                state: &state,
                theme: &theme,
            }
            .render(frame, frame.area());
        });
        frame.assert_bounds();
        frame.assert_unique_marker(SELECTION_MARKER);
        frame.assert_footer_at(h - 1, &["Enter Read finding", "r Recheck"]);
        let text = frame.text();
        assert!(
            !text.contains('╭'),
            "unexpected outer border at {w}x{h}:\n{text}"
        );
        assert!(
            !text.contains("[6 Doctor]"),
            "unexpected tab bar at {w}x{h}:\n{text}"
        );
        if w >= 100 {
            assert!(
                text.contains("Checked"),
                "expected side-by-side detail at {w}x{h}:\n{text}"
            );
        } else {
            assert!(
                !text.contains("Checked"),
                "expected list-only view before Enter at {w}x{h}:\n{text}"
            );
        }
    }
}
