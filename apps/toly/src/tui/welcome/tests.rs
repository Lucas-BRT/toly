use super::*;
use crate::ops::import::ImportSource;
use crate::tui::testing::{RenderedFrame, Viewport};
use crate::tui::theme::{Palette, Theme};
use std::time::Duration;
use toly_mascot::{ColorMode, Mascot, Motion};

fn candidate(
    provider: ProviderKind,
    source: ImportSource,
    replaces_login: bool,
) -> ImportCandidate {
    ImportCandidate {
        provider,
        id: format!("{provider}-host").parse().expect("id"),
        source,
        replaces_login,
    }
}
fn imported(id: &str, needs_login: bool) -> Imported {
    Imported {
        id: id.parse().expect("id"),
        needs_login,
    }
}
fn press(state: &mut WelcomeState, code: KeyCode) -> WelcomeEffect {
    state.handle_key(code, KeyModifiers::NONE)
}
fn draw(state: &WelcomeState, w: u16, h: u16, mode: ColorMode) -> RenderedFrame {
    let theme = Theme::new(Palette::DARK, mode);
    let mascot = Mascot::new(Motion::Off, mode);
    RenderedFrame::draw(Viewport::new(w, h), |frame| {
        WelcomeFrame {
            state,
            theme: &theme,
            mascot,
            elapsed: Duration::ZERO,
        }
        .render(frame, frame.area());
    })
}
fn fixture() -> WelcomeState {
    let mut state = WelcomeState::start();
    state.found(vec![
        candidate(ProviderKind::Claude, ImportSource::Files(1), false),
        candidate(ProviderKind::Codex, ImportSource::Files(1), true),
    ]);
    state
}

#[test]
fn first_safe_import_reaches_launch_in_one_enter() {
    let mut state = fixture();
    assert_eq!(
        press(&mut state, KeyCode::Enter),
        WelcomeEffect::Import(vec![ProviderKind::Claude])
    );
    assert_eq!(state.list.marked_count(), 1);
    assert!(
        draw(&state, 120, 40, ColorMode::Monochrome)
            .text()
            .contains("replaces saved login")
    );
}
#[test]
fn empty_setup_can_add() {
    let mut state = WelcomeState::start();
    state.found(Vec::new());
    assert_eq!(press(&mut state, KeyCode::Enter), WelcomeEffect::Add);
    assert!(
        draw(&state, 80, 24, ColorMode::Monochrome)
            .text()
            .contains("Add account manually")
    );
}
#[test]
fn skip_marks_done_but_quit_does_not() {
    let mut state = WelcomeState::start();
    assert_eq!(press(&mut state, KeyCode::Esc), WelcomeEffect::Finish);
    assert_eq!(press(&mut state, KeyCode::Char('q')), WelcomeEffect::Quit);
    assert_eq!(
        state.handle_key(KeyCode::Char('c'), KeyModifiers::CONTROL),
        WelcomeEffect::Quit
    );
}
#[test]
fn partial_import_names_ids_and_next_login() {
    let mut state = fixture();
    state.remember(vec![imported("claude-host", true)]);
    state.set_notice("Could not import remaining: codex");
    let text = draw(&state, 120, 40, ColorMode::Monochrome).text();
    assert!(
        text.contains("claude-host") && text.contains("login"),
        "{text}"
    );
    assert_eq!(state.imported()[0].id.as_str(), "claude-host");
}
#[test]
fn welcome_does_not_write_privacy_or_mascot() {
    let mut state = fixture();
    for key in [
        KeyCode::Down,
        KeyCode::Char(' '),
        KeyCode::Enter,
        KeyCode::Esc,
    ] {
        assert!(!matches!(press(&mut state, key), WelcomeEffect::Retry));
    }
}
#[test]
fn consent_and_ctrl_g() {
    let mut state = fixture();
    assert_eq!(
        state.handle_key(KeyCode::Char('g'), KeyModifiers::CONTROL),
        WelcomeEffect::Import(vec![ProviderKind::Claude])
    );
    press(&mut state, KeyCode::Down);
    press(&mut state, KeyCode::Down);
    press(&mut state, KeyCode::Char(' '));
    assert_eq!(
        state.handle_key(KeyCode::Char('g'), KeyModifiers::CONTROL),
        WelcomeEffect::Import(vec![ProviderKind::Claude, ProviderKind::Codex])
    );
}
#[test]
fn failed_scan_offers_retry_and_add() {
    let mut state = WelcomeState::start();
    state.scan_failed();
    assert_eq!(press(&mut state, KeyCode::Enter), WelcomeEffect::Retry);
    press(&mut state, KeyCode::Down);
    assert_eq!(press(&mut state, KeyCode::Enter), WelcomeEffect::Add);
}
#[test]
fn responsive_and_snapshots() {
    let import = fixture();
    let mut empty = WelcomeState::start();
    empty.found(Vec::new());
    let mut partial = fixture();
    partial.remember(vec![imported("claude-host", true)]);
    partial.set_notice("Could not import remaining: codex");
    for (w, h) in [
        (80, 24),
        (100, 30),
        (120, 40),
        (140, 45),
        (200, 55),
        (235, 55),
        (300, 60),
    ] {
        for mode in [ColorMode::TrueColor, ColorMode::Monochrome] {
            for state in [&import, &empty, &partial] {
                let frame = draw(state, w, h, mode);
                frame.assert_bounds();
                frame.assert_footer_at(h - 1, &["Esc Skip"]);
                assert!(!frame.text().contains('·'));
            }
        }
    }
    for (state, w, h, name) in [
        (&import, 120, 40, "welcome-import"),
        (&empty, 120, 40, "welcome-empty"),
        (&partial, 120, 40, "welcome-partial"),
        (&import, 80, 24, "welcome-80x24"),
        (&import, 120, 40, "welcome-120x40"),
    ] {
        draw(state, w, h, ColorMode::TrueColor).assert_snapshot(name);
    }
}
