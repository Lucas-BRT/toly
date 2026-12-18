//! Interface-owned Menu and Help input layer.

use super::home;
use crate::tui::home::HomeEffect;
use crate::tui::run::Interface;
use crate::tui::run::screen::{MenuOrigin, Screen, Shown, Step};
use crossterm::event::{KeyCode, KeyModifiers};
use std::time::Duration;

pub(super) fn open(interface: &mut Interface, shown: Shown<'_>, help: bool) {
    interface.visits.sync_screen(interface.screen);
    let mut origin = interface.visits.current().clone();
    origin.subject = match interface.screen {
        Screen::Accounts => super::accounts::selected_subject(interface, shown.data),
        Screen::Home => home::subject(shown),
        _ => origin.subject,
    };
    interface.menu_origin = Some(MenuOrigin {
        origin,
        saved_home: interface.home.clone(),
    });
    interface.home.open_palette();
    if help {
        interface.home.open_help();
    }
}

pub(super) fn handle_key(
    interface: &mut Interface,
    code: KeyCode,
    modifiers: KeyModifiers,
    shown: Shown<'_>,
    elapsed: Duration,
) -> Step {
    let effect = interface.home.handle_key(
        code,
        modifiers,
        shown.model,
        elapsed,
        interface.mascot.motion.animates(),
    );
    if effect == HomeEffect::None && interface.home.captures_digits() {
        return Step::Stay;
    }
    if let Some(menu) = interface.menu_origin.take() {
        interface.home = menu.saved_home;
        interface.screen = menu.origin.screen;
    }
    if effect == HomeEffect::None {
        Step::Stay
    } else {
        home::on_effect(interface, effect, shown)
    }
}
