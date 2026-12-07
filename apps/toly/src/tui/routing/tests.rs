use super::*;
use crate::tui::testing::{rows_drawn, with_single_spaces};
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
    with_single_spaces(&rows_drawn(|frame| {
        RoutingFrame {
            state,
            theme: &theme,
        }
        .render(frame, frame.area());
    }))
}

fn on_first_chain() -> RoutingState {
    let mut state = opened();
    // Rows: ProjectPolicy(0), ProjectChain(1), GlobalPolicy(2), Preferred(3), Chain(4).
    for _ in 0..4 {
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
fn routing_shows_tab_bar_project_global_live_queue_and_inline_chains() {
    let shown = screen(&opened());

    for line in [
        "1 Home 2 Accounts 3 Sessions 4 Usage [5 Settings] 6 Doctor",
        "PROJECT (this folder) ~/Projects/demo",
        "writes .toly.toml: ~/Projects/demo/.toly.toml",
        "> policy ‹ inherit (most-quota) ›",
        "chain ‹ coding ›",
        "GLOBAL (every project · config.toml)",
        "global policy ‹ most-quota ›",
        "prefer claude ‹ work ›",
        "1 ★work 45% ──▶ 2 home 0% ✗",
    ] {
        assert!(shown.contains(line), "no `{line}` in:\n{shown}");
    }

    let on_chains = screen(&on_first_chain());
    for line in [
        "FALLBACK CHAINS (global · config.toml)",
        "> coding: codex ▶ claude:opus [ Edit ]",
        "all-priority: claude ▶ codex (built-in)",
        "all-quota: no enabled account (built-in)",
    ] {
        assert!(on_chains.contains(line), "no `{line}` in:\n{on_chains}");
    }
}

#[test]
fn the_settings_show_each_value_and_where_the_policy_comes_from() {
    // 1. Inherited from global (no project policy override): names global policy and .toly.toml.
    let inherited = screen(&opened());
    for expected in [
        "PROJECT (this folder) ~/Projects/demo",
        "writes .toly.toml: ~/Projects/demo/.toly.toml",
        "> policy ‹ inherit (most-quota) ›",
        "chain ‹ coding ›",
        "GLOBAL (every project · config.toml)",
        "global policy ‹ most-quota ›",
        "prefer claude ‹ work ›",
    ] {
        assert!(
            inherited.contains(expected),
            "no `{expected}` in:\n{inherited}"
        );
    }

    // 2. Explicit project override with new .toly.toml: distinguishes project vs global policy.
    let mut overridden = view();
    overridden.file_exists = false;
    overridden.project_policy = Some(SelectionPolicy::Priority);
    let mut state = RoutingState::default();
    state.open();
    state.show(overridden);
    let shown = screen(&state);
    for expected in [
        "creates .toly.toml: ~/Projects/demo/.toly.toml",
        "> policy ‹ priority ›",
        "GLOBAL (every project · config.toml)",
        "global policy ‹ most-quota ›",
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
    let mut pick = |rights: usize, lefts: usize| {
        press(&mut state, KeyCode::Enter);
        for _ in 0..lefts {
            press(&mut state, KeyCode::Left);
        }
        for _ in 0..rights {
            press(&mut state, KeyCode::Right);
        }
        let effect = press(&mut state, KeyCode::Enter);
        press(&mut state, KeyCode::Down);
        effect
    };

    assert_eq!(
        pick(1, 0),
        RoutingEffect::Save(RoutingChange::ProjectPolicy(Some(
            SelectionPolicy::MostQuota
        )))
    );
    assert_eq!(
        pick(0, 1),
        RoutingEffect::Save(RoutingChange::ProjectChain(None))
    );
    assert_eq!(
        pick(2, 0),
        RoutingEffect::Save(RoutingChange::GlobalPolicy(SelectionPolicy::SoonestReset))
    );
    assert_eq!(
        pick(1, 0),
        RoutingEffect::Save(RoutingChange::Preferred(
            ProviderKind::Claude,
            Some(id("home"))
        ))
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
    press(&mut state, KeyCode::Up);

    let shown = screen(&state);
    assert!(shown.contains("> chain-29: codex [ Edit ]"), "{shown}");
    assert!(!shown.contains("chain-00:"), "{shown}");
}

#[test]
fn a_long_list_of_accounts_scrolls_while_locked() {
    let mut many = view();
    many.preferences[0].choices = (0..30)
        .map(|number| id(&format!("account-{number:02}")))
        .collect();
    many.preferences[0].current = None;
    let mut state = RoutingState::default();
    state.show(many);
    // Row 3 = Preferred(0)
    for code in [
        KeyCode::Down,
        KeyCode::Down,
        KeyCode::Down,
        KeyCode::Enter,
        KeyCode::Up,
    ] {
        press(&mut state, code);
    }

    let shown = screen(&state);
    assert!(shown.contains("> account-29"), "{shown}");
    assert!(!shown.contains("account-00"), "{shown}");
}

#[test]
fn a_long_path_keeps_its_end_in_view() {
    let mut long = view();
    long.file_exists = false;
    long.file = format!("/{}/demo/.toly.toml", "deep".repeat(30));
    let mut state = RoutingState::default();
    state.show(long);

    let shown = screen(&state);
    assert!(shown.contains("creates .toly.toml: /"), "{shown}");
    assert!(shown.contains("…/.toly.toml"), "{shown}");
}

#[test]
fn targets_are_moved_removed_and_added_after_the_selected_one() {
    let mut state = on_first_chain();
    press(&mut state, KeyCode::Enter);
    assert!(screen(&state).contains("> 1 codex"));
    type_all(
        &mut state,
        &[KeyCode::Char('J'), KeyCode::Up, KeyCode::Char('a')],
    );
    let adding = screen(&state);
    assert!(adding.contains("Add a target"), "{adding}");
    assert!(
        adding.contains("> claude") && !adding.contains("> codex"),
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
    assert!(screen(&state).contains("name [q?_]"));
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
    assert!(screen(&state).contains("name [ax|b]"));
    state.handle_key(KeyCode::Char('u'), KeyModifiers::CONTROL);
    assert!(screen(&state).contains("name [_]"));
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
        use crate::tui::testing::{VIEWPORTS, assert_frame_invariants};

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
        assert_frame_invariants(w, h, &["Routing"], |frame| {
            RoutingFrame {
                state: &state,
                theme: &theme,
            }
            .render(frame, frame.area());
        });
    }
}
