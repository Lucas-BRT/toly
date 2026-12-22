use super::*;
use crate::tui::testing::{RenderedFrame, Viewport};
use crate::tui::theme::Theme;

fn id(name: &str) -> AccountId {
    name.parse().expect("id")
}

fn view() -> RoutingView {
    let chain = |name: &str, built_in, targets: &[&str]| ChainSummary {
        name: name.parse().expect("chain"),
        built_in,
        targets: targets.iter().map(|target| (*target).to_owned()).collect(),
    };
    RoutingView {
        directory: "~/Projects/demo".to_owned(),
        file: "~/Projects/demo/.toly.toml".to_owned(),
        file_exists: true,
        project_policy: None,
        project_chain: Some("coding".parse().expect("chain")),
        preferences: vec![Preference {
            provider: ProviderKind::Claude,
            current: Some(id("work")),
            choices: vec![id("work"), id("home")],
        }],
        queues: vec![ProviderQueue {
            provider: ProviderKind::Claude,
            entries: vec![
                QueueEntry {
                    id: id("work"),
                    status: "45%".to_owned(),
                    available: true,
                    preferred: true,
                },
                QueueEntry {
                    id: id("home"),
                    status: "0% ✗".to_owned(),
                    available: false,
                    preferred: false,
                },
            ],
        }],
        global_policy: SelectionPolicy::MostQuota,
        known_targets: ["claude", "claude:opus", "codex"]
            .map(str::to_owned)
            .to_vec(),
        chains: vec![
            chain("coding", false, &["codex", "claude:opus"]),
            chain("all-priority", true, &["claude", "codex"]),
            chain("all-quota", true, &[]),
        ],
    }
}

fn opened() -> RoutingState {
    let mut state = RoutingState::default();
    state.open();
    state.show(view());
    state
}

fn press(state: &mut RoutingState, code: KeyCode) -> RoutingEffect {
    state.handle_key(code, KeyModifiers::NONE)
}

fn screen(state: &RoutingState) -> String {
    let theme = Theme::default();
    RenderedFrame::draw_at(120, 40, |frame| {
        RoutingFrame {
            state,
            theme: &theme,
        }
        .render(frame, frame.area());
    })
    .single_spaced_text()
}

fn on_first_chain() -> RoutingState {
    let mut state = opened();
    // Rows: ProjectPolicy(0), ProjectChain(1), Preferred(2), AddPreference(3), GlobalPolicy(4), Chain(5).
    for _ in 0..5 {
        press(&mut state, KeyCode::Down);
    }
    state
}

fn type_all(state: &mut RoutingState, codes: &[KeyCode]) -> RoutingEffect {
    codes
        .iter()
        .map(|code| press(state, *code))
        .last()
        .unwrap_or(RoutingEffect::None)
}

fn saved_chain(name: &str, targets: &[&str], new: bool) -> RoutingEffect {
    RoutingEffect::Save(RoutingChange::SaveChain {
        name: name.parse().expect("chain"),
        targets: targets.iter().map(|target| (*target).to_owned()).collect(),
        new,
    })
}

#[test]
fn routing_shows_project_global_live_queue_and_chains() {
    let shown = screen(&opened());

    for line in [
        "Project (.toly.toml)",
        "▸ Project policy ‹ inherit (most-quota) ›",
        "Default chain ‹ coding ›",
        "Preferred Claude Code account ‹ work ›",
        "+ Add preference",
        "Global (config.toml)",
        "Global policy ‹ most-quota ›",
        "Fallback chains",
        "coding",
        "all-priority (built-in)",
        "all-quota (built-in)",
        "Selection queue",
        "★ work",
        "45%",
        "× home",
        "0%",
    ] {
        assert!(shown.contains(line), "no `{line}` in:\n{shown}");
    }
    assert!(!shown.contains("1 Home"), "no top tab bar:\n{shown}");
}

#[test]
fn the_settings_show_each_value_and_where_the_policy_comes_from() {
    // 1. Inherited from global (no project policy override).
    let inherited = screen(&opened());
    for expected in [
        "Project (.toly.toml)",
        "▸ Project policy ‹ inherit (most-quota) ›",
        "Default chain ‹ coding ›",
        "Global (config.toml)",
        "Global policy ‹ most-quota ›",
        "Preferred Claude Code account ‹ work ›",
    ] {
        assert!(
            inherited.contains(expected),
            "no `{expected}` in:\n{inherited}"
        );
    }

    // 2. Explicit project override distinguishes project vs global policy.
    let mut overridden = view();
    overridden.file_exists = false;
    overridden.project_policy = Some(SelectionPolicy::Priority);
    let mut state = RoutingState::default();
    state.open();
    state.show(overridden);
    let shown = screen(&state);
    for expected in [
        "Project (.toly.toml)",
        "▸ Project policy ‹ priority ›",
        "Global (config.toml)",
        "Global policy ‹ most-quota ›",
    ] {
        assert!(shown.contains(expected), "no `{expected}` in:\n{shown}");
    }
}

#[test]
fn lock_to_edit_selector_requires_enter_and_restores_on_esc() {
    let mut state = opened();
    // Unlocked right arrow does NOT mutate the selector.
    assert_eq!(press(&mut state, KeyCode::Right), RoutingEffect::None);
    assert!(state.locked.is_none());

    // Enter locks the selector as ◀ [ value ] ▶ with options underneath.
    assert_eq!(press(&mut state, KeyCode::Enter), RoutingEffect::None);
    assert!(state.locked.is_some());
    let locked_view = screen(&state);
    assert!(
        locked_view.contains("◀ [ inherit (most-quota) ] ▶"),
        "{locked_view}"
    );

    // Cycle and press Esc: restores without saving.
    press(&mut state, KeyCode::Right);
    assert_eq!(press(&mut state, KeyCode::Esc), RoutingEffect::None);
    assert!(state.locked.is_none());

    // Lock, cycle twice, and Enter saves.
    press(&mut state, KeyCode::Enter);
    press(&mut state, KeyCode::Right);
    press(&mut state, KeyCode::Right);
    assert_eq!(
        press(&mut state, KeyCode::Enter),
        RoutingEffect::Save(RoutingChange::ProjectPolicy(Some(
            SelectionPolicy::Priority
        )))
    );
}

#[test]
fn every_selector_row_saves_and_project_ones_can_be_cleared() {
    let mut state = opened();
    let pick = |state: &mut RoutingState, rights: usize, lefts: usize| {
        press(state, KeyCode::Enter);
        for _ in 0..lefts {
            press(state, KeyCode::Left);
        }
        for _ in 0..rights {
            press(state, KeyCode::Right);
        }
        let effect = press(state, KeyCode::Enter);
        press(state, KeyCode::Down);
        effect
    };

    assert_eq!(
        pick(&mut state, 1, 0),
        RoutingEffect::Save(RoutingChange::ProjectPolicy(Some(
            SelectionPolicy::MostQuota
        )))
    );
    assert_eq!(
        pick(&mut state, 0, 1),
        RoutingEffect::Save(RoutingChange::ProjectChain(None))
    );
    assert_eq!(
        pick(&mut state, 1, 0),
        RoutingEffect::Save(RoutingChange::Preferred(
            ProviderKind::Claude,
            Some(id("home"))
        ))
    );
    // Skip AddPreference row to reach GlobalPolicy.
    press(&mut state, KeyCode::Down);
    assert_eq!(
        pick(&mut state, 2, 0),
        RoutingEffect::Save(RoutingChange::GlobalPolicy(SelectionPolicy::SoonestReset))
    );
}

#[test]
fn many_chains_scroll_with_the_selection() {
    let mut many = view();
    many.chains = (0..30)
        .map(|number| ChainSummary {
            name: format!("chain-{number:02}").parse().expect("chain"),
            built_in: false,
            targets: vec!["codex".to_owned()],
        })
        .collect();
    let mut state = RoutingState::default();
    state.show(many);
    press(&mut state, KeyCode::End);

    let theme = Theme::default();
    let shown = RenderedFrame::draw_at(80, 24, |frame| {
        RoutingFrame {
            state: &state,
            theme: &theme,
        }
        .render(frame, frame.area());
    })
    .single_spaced_text();
    assert!(shown.contains("▸ chain-29"), "{shown}");
    assert!(!shown.contains("chain-00"), "{shown}");
}

#[test]
fn a_long_list_of_accounts_scrolls_while_locked() {
    let mut many = view();
    many.preferences[0].choices = (0..30)
        .map(|number| id(&format!("account-{number:02}")))
        .collect();
    many.preferences[0].current = Some(id("account-00"));
    let mut state = RoutingState::default();
    state.show(many);
    // Row 2 = Preferred(0)
    for code in [
        KeyCode::Down,
        KeyCode::Down,
        KeyCode::Enter,
        KeyCode::Up,
        KeyCode::Up,
    ] {
        press(&mut state, code);
    }

    let shown = screen(&state);
    assert!(shown.contains("▸ account-29"), "{shown}");
    assert!(!shown.contains("account-00"), "{shown}");
}

#[test]
fn chain_editor_hides_title_row_and_starts_with_chain_name() {
    let mut state = on_first_chain();
    press(&mut state, KeyCode::Enter);
    let shown = screen(&state);
    assert!(shown.contains("Chain name coding"), "{shown}");
    assert!(shown.contains("Fallback order"), "{shown}");
    assert!(!shown.contains("Edit global chain"), "{shown}");
}

#[test]
fn targets_are_moved_removed_and_added_after_the_selected_one() {
    let mut state = on_first_chain();
    press(&mut state, KeyCode::Enter);
    assert!(screen(&state).contains("▸ 1 codex"));
    type_all(
        &mut state,
        &[KeyCode::Char('J'), KeyCode::Up, KeyCode::Char('a')],
    );
    let adding = screen(&state);
    assert!(adding.contains("Add a target"), "{adding}");
    assert!(
        adding.contains("▸ claude") && !adding.contains("▸ codex"),
        "{adding}"
    );
    press(&mut state, KeyCode::Enter);
    assert_eq!(
        press(&mut state, KeyCode::Enter),
        saved_chain("coding", &["claude:opus", "claude", "codex"], false)
    );
    assert!(state.editor.is_some());
    type_all(&mut state, &[KeyCode::Char('d'), KeyCode::Char('K')]);
    assert_eq!(
        press(&mut state, KeyCode::Enter),
        saved_chain("coding", &["codex", "claude:opus"], false)
    );
    state.saved(&RoutingChange::SaveChain {
        name: "coding".parse().expect("chain"),
        targets: Vec::new(),
        new: false,
    });
    assert!(state.editor.is_none());
}

#[test]
fn a_new_chain_takes_a_free_name_and_at_least_one_target() {
    let mut state = opened();
    press(&mut state, KeyCode::Char('n'));
    for letter in "q?".chars() {
        press(&mut state, KeyCode::Char(letter));
    }
    assert!(screen(&state).contains("Chain name: name [q?_]"));
    press(&mut state, KeyCode::Enter);
    assert!(
        state
            .notice
            .as_deref()
            .expect("why")
            .contains("letters, digits")
    );
    type_all(&mut state, &[KeyCode::Backspace, KeyCode::Backspace]);
    for letter in "all-quota".chars() {
        press(&mut state, KeyCode::Char(letter));
    }
    press(&mut state, KeyCode::Enter);
    assert!(
        state
            .notice
            .as_deref()
            .expect("why")
            .contains("already has")
    );
    press(&mut state, KeyCode::Char('2'));
    press(&mut state, KeyCode::Enter);

    assert_eq!(press(&mut state, KeyCode::Enter), RoutingEffect::None);
    assert!(
        state
            .notice
            .as_deref()
            .expect("why")
            .contains("needs a target")
    );
    type_all(
        &mut state,
        &[
            KeyCode::Char('a'),
            KeyCode::Down,
            KeyCode::Down,
            KeyCode::Enter,
        ],
    );
    assert_eq!(
        press(&mut state, KeyCode::Enter),
        saved_chain("all-quota2", &["codex"], true)
    );
    assert_eq!(press(&mut state, KeyCode::Esc), RoutingEffect::None);
    assert!(state.editor.is_none());
}

#[test]
fn deleting_a_chain_starts_on_cancel_and_warns_when_the_project_uses_it() {
    let mut state = on_first_chain();
    press(&mut state, KeyCode::Char('d'));
    assert!(screen(&state).contains("This project uses it"));
    assert_eq!(press(&mut state, KeyCode::Enter), RoutingEffect::None);
    assert!(state.deletion.is_none());

    assert_eq!(
        type_all(
            &mut state,
            &[KeyCode::Char('d'), KeyCode::Down, KeyCode::Enter]
        ),
        RoutingEffect::Save(RoutingChange::DeleteChain("coding".parse().expect("chain")))
    );
}

#[test]
fn a_built_in_chain_is_not_edited_or_deleted() {
    let mut state = on_first_chain();
    press(&mut state, KeyCode::Down);

    for code in [KeyCode::Enter, KeyCode::Char('d')] {
        assert_eq!(press(&mut state, code), RoutingEffect::None);
        assert!(state.editor.is_none() && state.deletion.is_none());
        assert!(state.notice.as_deref().expect("why").contains("built-in"));
    }
}

#[test]
fn saved_notices_distinguish_project_and_global_files() {
    assert!(
        RoutingChange::ProjectPolicy(Some(SelectionPolicy::Priority))
            .saved_notice()
            .contains(".toly.toml")
    );
    assert!(
        RoutingChange::GlobalPolicy(SelectionPolicy::SoonestReset)
            .saved_notice()
            .contains("config.toml")
    );
    assert!(
        RoutingChange::SaveChain {
            name: "coding".parse().expect("chain"),
            targets: vec!["codex".to_owned()],
            new: true,
        }
        .saved_notice()
        .contains("config.toml")
    );
    assert!(
        RoutingChange::DeleteChain("coding".parse().expect("chain"))
            .saved_notice()
            .contains("config.toml")
    );
}

#[test]
fn chain_name_editing_supports_cursor_navigation_and_clear() {
    let mut state = opened();
    press(&mut state, KeyCode::Char('n'));
    for ch in "ab".chars() {
        press(&mut state, KeyCode::Char(ch));
    }
    press(&mut state, KeyCode::Left);
    press(&mut state, KeyCode::Char('x'));
    assert!(screen(&state).contains("Chain name: name [ax|b]"));
    state.handle_key(KeyCode::Char('u'), KeyModifiers::CONTROL);
    assert!(screen(&state).contains("Chain name: name [_]"));
    for ch in "fast".chars() {
        press(&mut state, KeyCode::Char(ch));
    }
    press(&mut state, KeyCode::Enter);
    assert!(
        state
            .editor
            .as_ref()
            .is_some_and(|ed| !ed.naming && ed.name.as_str() == "fast")
    );
}

proptest::proptest! {
    #![proptest_config(proptest::test_runner::Config::with_cases(48))]

    #[test]
    fn routing_navigation_editing_focus_and_frame_invariants_hold(
        keys in proptest::collection::vec(0usize..19, 0..48),
        viewport_idx in 0usize..2,
    ) {
        use crate::tui::testing::VIEWPORTS;

        let mut state = opened();
        let palette = [
            (KeyCode::Down, KeyModifiers::NONE),
            (KeyCode::Up, KeyModifiers::NONE),
            (KeyCode::Home, KeyModifiers::NONE),
            (KeyCode::End, KeyModifiers::NONE),
            (KeyCode::Char(' '), KeyModifiers::NONE),
            (KeyCode::Char('h'), KeyModifiers::NONE),
            (KeyCode::Char('l'), KeyModifiers::NONE),
            (KeyCode::Enter, KeyModifiers::NONE),
            (KeyCode::Char('a'), KeyModifiers::NONE),
            (KeyCode::Char('n'), KeyModifiers::NONE),
            (KeyCode::Char('d'), KeyModifiers::NONE),
            (KeyCode::Char('J'), KeyModifiers::NONE),
            (KeyCode::Char('K'), KeyModifiers::NONE),
            (KeyCode::Char('?'), KeyModifiers::NONE),
            (KeyCode::Esc, KeyModifiers::NONE),
            (KeyCode::Left, KeyModifiers::NONE),
            (KeyCode::Right, KeyModifiers::NONE),
            (KeyCode::Backspace, KeyModifiers::NONE),
            (KeyCode::Char('u'), KeyModifiers::CONTROL),
        ];
        for idx in keys {
            let (code, mods) = palette[idx];
            let _ = state.handle_key(code, mods);

            let active_overlays = usize::from(state.editor.is_some())
                + usize::from(state.deletion.is_some())
                + usize::from(state.locked.is_some())
                + usize::from(state.adding_preference.is_some())
                + usize::from(state.help);
            proptest::prop_assert!(active_overlays <= 1, "overlapping overlays: {active_overlays}");

            if let Some(view) = &state.view {
                proptest::prop_assert!(state.cursor < view.rows().len());
                if let Some((name, _)) = &state.deletion {
                    let is_built_in = view
                        .chains
                        .iter()
                        .find(|c| &c.name == name)
                        .is_some_and(|c| c.built_in);
                    proptest::prop_assert!(!is_built_in, "built-in chain entered deletion");
                }
            }
            if let Some(locked) = &state.locked {
                proptest::prop_assert!(locked.cursor < locked.choices.len());
            }
            if let Some(editor) = &state.editor {
                proptest::prop_assert!(editor.name.cursor() <= editor.name.len_chars());
                if editor.targets.is_empty() {
                    proptest::prop_assert_eq!(editor.cursor, 0);
                } else {
                    proptest::prop_assert!(editor.cursor < editor.targets.len());
                }
                if let Some(add_cursor) = editor.adding {
                    proptest::prop_assert!(add_cursor < editor.addable().len());
                }
            }
        }

        proptest::prop_assert_eq!(
            state.handle_key(KeyCode::Char('c'), KeyModifiers::CONTROL),
            RoutingEffect::Quit
        );

        let theme = Theme::default();
        let (w, h) = VIEWPORTS[viewport_idx];
        let frame = RenderedFrame::draw_at(w, h, |frame| {
            RoutingFrame {
                state: &state,
                theme: &theme,
            }
            .render(frame, frame.area());
        });
        frame.assert_bounds();
        let text = frame.single_spaced_text();
        assert!(!text.contains('\u{00b7}'), "no middot:\n{text}");
        assert!(text.contains("Esc") || text.contains("Type"), "{text}");
    }
}

fn prototype_routing_view() -> RoutingView {
    let mut rv = view();
    rv.preferences.push(Preference {
        provider: ProviderKind::Codex,
        current: None,
        choices: vec![id("codex-host")],
    });
    rv.queues.push(ProviderQueue {
        provider: ProviderKind::Codex,
        entries: vec![
            QueueEntry {
                id: id("codex-host"),
                status: "69%".to_owned(),
                available: true,
                preferred: false,
            },
            QueueEntry {
                id: id("copilot-dev"),
                status: "login needed ✗".to_owned(),
                available: false,
                preferred: false,
            },
            QueueEntry {
                id: id("opencode-home"),
                status: "off ✗".to_owned(),
                available: false,
                preferred: false,
            },
            QueueEntry {
                id: id("claude-lab"),
                status: "unmeasured ✗".to_owned(),
                available: false,
                preferred: false,
            },
        ],
    });
    rv
}

#[test]
fn routing_snapshots_match_prototype() {
    use crate::tui::testing::{RenderedFrame, SELECTION_MARKER, Viewport};

    let mut state = RoutingState::default();
    state.open();
    state.show(prototype_routing_view());
    let theme = Theme::default();

    for (viewport, golden) in [
        (Viewport::COMPACT, "routing-80x24"),
        (Viewport::LAPTOP, "routing-120x40"),
        (Viewport::FULL_SCREEN, "routing-200x55"),
    ] {
        let frame = RenderedFrame::draw(viewport, |frame| {
            RoutingFrame {
                state: &state,
                theme: &theme,
            }
            .render(frame, frame.area());
        });
        frame.assert_bounds();
        frame.assert_unique_marker(SELECTION_MARKER);
        let text = frame.text();
        assert!(!text.contains('\u{00b7}'), "no middot:\n{text}");
        assert!(!text.contains("1 Home"), "no top tab bar:\n{text}");
        assert!(
            text.contains("Project (.toly.toml)"),
            "missing Project (.toly.toml) heading:\n{text}"
        );
        assert!(
            text.contains("Global (config.toml)"),
            "missing Global (config.toml) heading:\n{text}"
        );
        assert!(
            text.contains("+ Add preference"),
            "missing + Add preference row:\n{text}"
        );
        assert!(
            !text.contains("Preferred Codex account") && !text.contains("prefer codex"),
            "unconfigured provider must not be listed directly:\n{text}"
        );
        assert!(
            !text.contains("New global chain"),
            "no in-body New chain row:\n{text}"
        );
        assert!(
            text.contains("all-priority  (built-in)"),
            "missing built-in mark:\n{text}"
        );
        if viewport != Viewport::COMPACT {
            assert!(
                text.contains("Login required") && text.contains("Disabled"),
                "missing state word when unmeasured:\n{text}"
            );
            assert!(
                text.contains("━━━━"),
                "missing 10-cell meter for measured queue entry:\n{text}"
            );
        }
        frame.assert_snapshot(golden);
    }

    // Chain editor snapshot at 120x40.
    let mut editor_state = state.clone();
    // Navigate to `coding` chain and open editor.
    for _ in 0..5 {
        press(&mut editor_state, KeyCode::Down);
    }
    press(&mut editor_state, KeyCode::Enter);
    let ed_frame = RenderedFrame::draw(Viewport::LAPTOP, |frame| {
        RoutingFrame {
            state: &editor_state,
            theme: &theme,
        }
        .render(frame, frame.area());
    });
    assert!(!ed_frame.text().contains('\u{00b7}'), "no middot in editor");
    ed_frame.assert_snapshot("routing-chain-editor-120x40");
}

#[test]
fn add_preference_row_selects_agent_and_account_and_n_opens_chain_editor() {
    let mut rv = view();
    rv.preferences.push(Preference {
        provider: ProviderKind::Codex,
        current: None,
        choices: vec![id("codex-host")],
    });
    let mut state = RoutingState::default();
    state.open();
    state.show(rv);

    // Rows with active Claude preference: ProjectPolicy(0), ProjectChain(1), Preferred(Claude)(2), AddPreference(3), GlobalPolicy(4), Chain(5..).
    for _ in 0..3 {
        press(&mut state, KeyCode::Down);
    }
    press(&mut state, KeyCode::Enter);
    let shown = screen(&state);
    assert!(
        shown.contains("codex") || shown.contains("Codex"),
        "expected agent chooser from + Add preference:\n{shown}"
    );
    // Pick Codex (either first unpreferred or move to it) and pick codex-host.
    press(&mut state, KeyCode::Enter);
    let effect = press(&mut state, KeyCode::Enter);
    assert!(
        matches!(
            effect,
            RoutingEffect::Save(RoutingChange::Preferred(_, Some(_)))
        ),
        "expected saving new provider preference, got {effect:?}"
    );
}

#[test]
fn routing_table_of_sizes_invariants() {
    use crate::tui::testing::{RenderedFrame, SELECTION_MARKER, Viewport};

    let mut state = RoutingState::default();
    state.open();
    state.show(prototype_routing_view());
    let theme = Theme::default();

    let mut meter_len_120 = 0usize;
    let mut meter_len_200 = 0usize;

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
            RoutingFrame {
                state: &state,
                theme: &theme,
            }
            .render(frame, frame.area());
        });
        frame.assert_bounds();
        frame.assert_unique_marker(SELECTION_MARKER);
        frame.assert_footer_at(h - 1, &["Enter Change", "Esc Back", "? Help"]);
        let text = frame.text();
        assert!(text.contains("Project (.toly.toml)"), "{w}x{h}:\n{text}");
        if w >= 100 {
            assert!(text.contains("Selection queue"), "{w}x{h}:\n{text}");
            assert!(text.contains("Login required"), "{w}x{h}:\n{text}");
        }
        if w >= 120 {
            let rows = frame.rows();
            let heading_row = rows
                .iter()
                .find(|r| r.contains("Selection queue"))
                .expect("selection queue heading");
            let entry_row = rows
                .iter()
                .find(|r| r.contains("★ work"))
                .expect("work entry row");
            let heading_right = heading_row.trim_end().chars().count();
            let entry_right = entry_row.trim_end().chars().count();
            assert!(
                heading_right.abs_diff(entry_right) <= 2,
                "selection queue right edge mismatch at {w}x{h}: heading={heading_right} entry={entry_right}\n{heading_row}\n{entry_row}"
            );
            let blocks = entry_row
                .chars()
                .filter(|c| matches!(c, '━' | '╸' | '─'))
                .count();
            if w == 120 {
                meter_len_120 = blocks;
            } else if w == 200 {
                meter_len_200 = blocks;
            }
        }
    }
    assert!(
        meter_len_200 > meter_len_120,
        "expected queue meter to grow from 120 ({meter_len_120}) to 200 ({meter_len_200})"
    );
}

#[test]
fn project_and_global_targets_are_distinct() {
    let mut state = opened();
    let theme = Theme::default();
    let wide = RenderedFrame::draw(Viewport::LAPTOP, |frame| {
        RoutingFrame {
            state: &state,
            theme: &theme,
        }
        .render(frame, frame.area());
    });
    wide.assert_bounds();
    let text = wide.text();
    assert!(text.contains("Project (.toly.toml)"), "{text}");
    assert!(text.contains("Global (config.toml)"), "{text}");
    wide.assert_snapshot("routing-scope");

    // Locking a project setting warns that rewriting .toly.toml drops comments and offers Save project.
    press(&mut state, KeyCode::Enter);
    let locked_project = RenderedFrame::draw(Viewport::LAPTOP, |frame| {
        RoutingFrame {
            state: &state,
            theme: &theme,
        }
        .render(frame, frame.area());
    })
    .single_spaced_text();
    assert!(locked_project.contains("Save project"), "{locked_project}");
    assert!(
        locked_project.contains(".toly.toml") && locked_project.contains("comments"),
        "expected .toly.toml comment warning:\n{locked_project}"
    );
    press(&mut state, KeyCode::Esc);

    // Global policy shows Save global instead of Save project.
    while !matches!(
        state
            .view
            .as_ref()
            .and_then(|v| v.rows().get(state.cursor).copied()),
        Some(RoutingRow::GlobalPolicy)
    ) {
        press(&mut state, KeyCode::Down);
    }
    press(&mut state, KeyCode::Enter);
    let locked_global = RenderedFrame::draw(Viewport::LAPTOP, |frame| {
        RoutingFrame {
            state: &state,
            theme: &theme,
        }
        .render(frame, frame.area());
    })
    .single_spaced_text();
    assert!(locked_global.contains("Save global"), "{locked_global}");
}

#[test]
fn queue_explains_skipped_account() {
    let mut rv = prototype_routing_view();
    rv.queues[0].entries.push(QueueEntry {
        id: id("claude-cool"),
        status: "cooldown 1h30m ✗".to_owned(),
        available: false,
        preferred: false,
    });
    rv.queues[0].entries.push(QueueEntry {
        id: id("opencode-host"),
        status: "unknown".to_owned(),
        available: true,
        preferred: false,
    });
    let mut state = RoutingState::default();
    state.open();
    state.show(rv);

    let theme = Theme::default();
    let text = RenderedFrame::draw(Viewport::LAPTOP, |frame| {
        RoutingFrame {
            state: &state,
            theme: &theme,
        }
        .render(frame, frame.area());
    })
    .single_spaced_text();
    for expected in [
        "Login required",
        "Disabled",
        "Never checked",
        "Unknown",
        "Cooldown 1h30m",
        "home",
        "0%",
    ] {
        assert!(text.contains(expected), "missing `{expected}`:\n{text}");
    }
    let opencode_line = text
        .lines()
        .find(|line| line.contains("opencode-host"))
        .expect("opencode-host line");
    assert!(
        opencode_line.contains("○") && opencode_line.contains("Unknown"),
        "expected muted Unknown row, got: {opencode_line}"
    );
    assert!(
        !opencode_line.contains("Ready"),
        "unknown row must not claim Ready: {opencode_line}"
    );
}

#[test]
fn discard_restores_chain_order() {
    let mut state = on_first_chain();
    press(&mut state, KeyCode::Enter);
    let theme = Theme::default();
    let initial = RenderedFrame::draw(Viewport::LAPTOP, |frame| {
        RoutingFrame {
            state: &state,
            theme: &theme,
        }
        .render(frame, frame.area());
    });
    initial.assert_bounds();
    initial.assert_snapshot("routing-chain");

    // Reorder in draft (`1 codex`, `2 claude:opus` -> `1 claude:opus`, `2 codex`).
    press(&mut state, KeyCode::Char('J'));
    assert!(
        screen(&state).contains("1 claude:opus"),
        "{}",
        screen(&state)
    );

    // A failed save surfaces notice without discarding the draft.
    assert_eq!(
        state.handle_key(KeyCode::Char('g'), KeyModifiers::CONTROL),
        saved_chain("coding", &["claude:opus", "codex"], false)
    );
    state.set_notice("disk full");
    assert!(state.editor.is_some());
    assert!(screen(&state).contains("disk full"));

    // Discarding with Esc drops the draft and re-opening restores saved order.
    assert_eq!(press(&mut state, KeyCode::Esc), RoutingEffect::None);
    assert!(state.editor.is_none());
    press(&mut state, KeyCode::Enter);
    assert!(screen(&state).contains("▸ 1 codex"), "{}", screen(&state));
}

#[test]
fn builtins_cannot_be_deleted() {
    let mut state = on_first_chain();
    press(&mut state, KeyCode::Down);
    assert_eq!(press(&mut state, KeyCode::Char('x')), RoutingEffect::None);
    assert!(state.deletion.is_none());
    assert!(
        state
            .notice
            .as_deref()
            .is_some_and(|n| n.contains("built-in"))
    );
}

#[test]
fn chain_delete_starts_on_cancel() {
    let mut state = on_first_chain();
    assert_eq!(press(&mut state, KeyCode::Char('x')), RoutingEffect::None);
    assert!(state.deletion.is_some());
    let prompt = screen(&state);
    assert!(prompt.contains("▸ Cancel"), "{prompt}");
    assert_eq!(press(&mut state, KeyCode::Enter), RoutingEffect::None);
    assert!(state.deletion.is_none());
}
