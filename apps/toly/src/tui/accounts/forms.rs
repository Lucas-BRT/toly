//! Dispatch and responsive rendering for account add, import, edit, and removal forms.

use super::{AccountsEffect, AccountsFrame, AccountsState};
use crossterm::event::{KeyCode, KeyModifiers};
use ratatui::Frame;
use ratatui::layout::Rect;
use toly_core::AccountConfig;

impl AccountsState {
    /// Whether any account form or confirmation sheet is currently open.
    pub(in crate::tui::accounts) const fn has_open_form(&self) -> bool {
        self.edit.is_some() || self.import.is_some() || self.add.is_some() || self.removal.is_some()
    }

    /// Dispatches a key to whichever form or confirmation sheet is open.
    pub(in crate::tui::accounts) fn handle_form_key(
        &mut self,
        code: KeyCode,
        modifiers: KeyModifiers,
    ) -> Option<AccountsEffect> {
        if self.edit.is_some() {
            return Some(self.handle_edit_key(code, modifiers));
        }
        if self.import.is_some() {
            return Some(self.handle_import_key(code, modifiers));
        }
        if self.add.is_some() {
            return Some(self.handle_add_key(code, modifiers));
        }
        if self.removal.is_some() {
            return Some(self.handle_removal_key(code));
        }
        None
    }
}

impl AccountsFrame<'_> {
    /// Renders an open form (`add`, `import`, `edit`, or `remove`) when active.
    pub(super) fn try_render_form(
        &self,
        frame: &mut Frame<'_>,
        area: Rect,
        detail: Option<&AccountConfig>,
    ) -> bool {
        if !self.state.has_open_form() {
            return false;
        }
        if let Some(list) = &self.state.import {
            self.render_import(frame, area, list);
            return true;
        }
        if let Some(form) = &self.state.add {
            self.render_add(frame, area, form);
            return true;
        }
        if let Some((account, form)) = detail.zip(self.state.edit.as_ref()) {
            self.render_edit(frame, area, account, form);
            return true;
        }
        if let Some((account, form)) = detail.zip(self.state.removal.as_ref()) {
            self.render_removal(frame, area, account, form);
            return true;
        }
        false
    }
}
