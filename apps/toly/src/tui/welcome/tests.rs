use super::*;
use crate::ops::import::ImportSource;
use crate::tui::testing::rows_drawn;
use crate::tui::theme::Theme;
use std::time::Duration;
use toly_mascot::{Appearance, ColorMode, Mascot, Motion};

fn press(state: &mut WelcomeState, code: KeyCode) -> WelcomeEffect {
    state.handle_key(code, KeyModifiers::NONE)
}

fn screen(state: &WelcomeState, appearance: Appearance) -> String {
    let theme = Theme::default();
    let mut mascot = Mascot::new(Motion::Off, ColorMode::TrueColor);
    mascot.appearance = appearance;
    rows_drawn(|frame| {
        WelcomeFrame {
            state,
            theme: &theme,
            mascot,
            elapsed: Duration::ZERO,
        }
        .render(frame, frame.area());
    })
    .join("\n")
}

fn candidate(source: ImportSource) -> ImportCandidate {
    ImportCandidate {
        provider: ProviderKind::Claude,
        id: "claude-host".parse().expect("id"),
        source,
        replaces_login: false,
    }
}

#[test]
fn the_first_step_lists_the_logins_to_import() {
    let mut state = WelcomeState::start();
    // Still looking: enter does not skip what has not been shown.
    assert_eq!(press(&mut state, KeyCode::Enter), WelcomeEffect::None);
    let looking = screen(&state, Appearance::Armadillo);
    assert!(looking.contains("step 1 of 4"), "{looking}");
    state.found(vec![candidate(ImportSource::Files(1))]);
    assert_eq!(
        press(&mut state, KeyCode::Enter),
        WelcomeEffect::Import(vec![ProviderKind::Claude])
    );
    press(&mut state, KeyCode::Char(' '));
    assert_eq!(press(&mut state, KeyCode::Enter), WelcomeEffect::None);
    assert!(state.notice.as_deref().expect("how").contains("press s"));
}

#[test]
fn sharing_is_offered_after_the_import_and_says_what_it_sends() {
    let mut state = WelcomeState::start();
    state.found(Vec::new());
    press(&mut state, KeyCode::Enter);
    let share = screen(&state, Appearance::Armadillo);
    assert!(share.contains("step 2 of 4"), "{share}");
    assert!(share.contains("Share anonymous usage"), "{share}");
    assert!(share.contains("Never sent: prompts"), "{share}");
    assert_eq!(
        press(&mut state, KeyCode::Enter),
        WelcomeEffect::Share { share: true }
    );
    press(&mut state, KeyCode::Down);
    assert_eq!(
        press(&mut state, KeyCode::Enter),
        WelcomeEffect::Share { share: false }
    );
}

#[test]
fn the_armadillo_comes_third_and_draws_as_chosen() {
    let mut state = WelcomeState::start();
    state.imported(Vec::new());
    state.go_to_armadillo();
    let drawn = screen(&state, Appearance::Armadillo);
    assert!(drawn.contains("step 3 of 4"), "{drawn}");
    // The armadillo is made of block characters.
    assert!(
        drawn
            .chars()
            .any(|c| ('\u{2580}'..='\u{259f}').contains(&c)),
        "{drawn}"
    );
    let text = screen(&state, Appearance::TextOnly);
    assert!(
        !text.chars().any(|c| ('\u{2580}'..='\u{259f}').contains(&c)),
        "{text}"
    );
    assert_eq!(
        press(&mut state, KeyCode::Enter),
        WelcomeEffect::Choose { text_only: false }
    );
    press(&mut state, KeyCode::Down);
    assert_eq!(
        press(&mut state, KeyCode::Enter),
        WelcomeEffect::Choose { text_only: true }
    );
}

#[test]
fn each_step_can_be_skipped_down_to_the_summary_which_lists_the_import() {
    let mut state = WelcomeState::start();
    state.found(vec![candidate(ImportSource::Files(1))]);
    // Skipping the import.
    assert_eq!(press(&mut state, KeyCode::Char('s')), WelcomeEffect::None);
    assert!(screen(&state, Appearance::Armadillo).contains("step 2 of 4"));
    // Skipping sharing leaves it off, then skipping the armadillo keeps it.
    assert_eq!(press(&mut state, KeyCode::Char('s')), WelcomeEffect::None);
    assert!(screen(&state, Appearance::Armadillo).contains("step 3 of 4"));
    assert_eq!(press(&mut state, KeyCode::Char('s')), WelcomeEffect::None);
    let summary = screen(&state, Appearance::Armadillo);
    assert!(
        summary.contains("step 4 of 4") && summary.contains("Nothing was imported"),
        "{summary}"
    );
    assert_eq!(press(&mut state, KeyCode::Enter), WelcomeEffect::Finish);

    let mut state = WelcomeState::start();
    state.imported(vec![Imported {
        id: "claude-host".parse().expect("id"),
        needs_login: true,
    }]);
    state.go_to_armadillo();
    state.go_to_summary();
    let summary = screen(&state, Appearance::Armadillo);
    assert!(
        summary.contains("! claude-host — needs login before running"),
        "{summary}"
    );
    assert!(
        summary.contains("[ Log in to claude-host now ]"),
        "{summary}"
    );
    assert!(summary.contains("[ Go to Home ]"), "{summary}");
    assert_eq!(
        press(&mut state, KeyCode::Enter),
        WelcomeEffect::Login("claude-host".parse().expect("id"))
    );
    press(&mut state, KeyCode::Right);
    assert_eq!(press(&mut state, KeyCode::Enter), WelcomeEffect::Finish);
}

#[test]
fn with_nothing_to_import_enter_goes_on_and_escape_leaves_the_setup() {
    let mut state = WelcomeState::start();
    state.found(Vec::new());
    let empty_import = screen(&state, Appearance::Armadillo);
    assert!(
        empty_import.contains("Press enter or s to continue"),
        "{empty_import}"
    );
    assert!(empty_import.contains("install one"), "{empty_import}");
    assert!(
        empty_import.contains("enter next"),
        "empty import footer should show enter next:\n{empty_import}"
    );
    press(&mut state, KeyCode::Enter);
    assert!(screen(&state, Appearance::Armadillo).contains("step 2 of 4"));

    for step in [WelcomeState::start(), state] {
        let mut step = step;
        assert_eq!(press(&mut step, KeyCode::Esc), WelcomeEffect::Finish);
    }
}

fn candidates_for(kind: usize) -> Vec<ImportCandidate> {
    match kind {
        0 => Vec::new(),
        1 => vec![candidate(ImportSource::Files(1))],
        2 => vec![candidate(ImportSource::Registered)],
        _ => vec![
            candidate(ImportSource::Files(2)),
            ImportCandidate {
                provider: ProviderKind::Codex,
                id: "codex-host".parse().expect("id"),
                source: ImportSource::Nothing,
                replaces_login: false,
            },
        ],
    }
}

proptest::proptest! {
    #![proptest_config(proptest::test_runner::Config::with_cases(32))]

    #[test]
    fn welcome_flow_invariants_hold_for_arbitrary_keys_and_candidates(
        keys in proptest::collection::vec(0usize..8, 0..24),
        candidate_kind in 0usize..4,
        viewport_idx in 0usize..2,
    ) {
        use crate::tui::testing::{VIEWPORTS, assert_frame_invariants};

        let mut state = WelcomeState::start();
        state.found(candidates_for(candidate_kind));
        let palette = [
            KeyCode::Down,
            KeyCode::Up,
            KeyCode::Char(' '),
            KeyCode::Char('s'),
            KeyCode::Enter,
            KeyCode::Char('j'),
            KeyCode::Char('k'),
            KeyCode::Char('x'),
        ];
        for idx in keys {
            match press(&mut state, palette[idx]) {
                WelcomeEffect::Choose { .. } => state.go_to_summary(),
                WelcomeEffect::Share { .. } => state.go_to_armadillo(),
                WelcomeEffect::Import(providers) => {
                    let imported = providers
                        .into_iter()
                        .map(|provider| Imported {
                            id: format!("{provider}-host").parse().expect("id"),
                            needs_login: false,
                        })
                        .collect();
                    state.imported(imported);
                }
                WelcomeEffect::Finish | WelcomeEffect::Login(_) => break,
                WelcomeEffect::None | WelcomeEffect::Quit => {}
            }
        }
        proptest::prop_assert_eq!(
            state.handle_key(KeyCode::Char('c'), KeyModifiers::CONTROL),
            WelcomeEffect::Quit
        );
        let theme = Theme::default();
        let mascot = Mascot::new(Motion::Off, ColorMode::TrueColor);
        let (w, h) = VIEWPORTS[viewport_idx];
        assert_frame_invariants(w, h, &["Welcome to toly"], |frame| {
            WelcomeFrame {
                state: &state,
                theme: &theme,
                mascot,
                elapsed: Duration::ZERO,
            }
            .render(frame, frame.area());
        });
    }
}
