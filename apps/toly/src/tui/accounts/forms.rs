//! Isolated dispatch and legacy rendering for account add, import, edit, and removal forms.

use super::{AccountsEffect, AccountsFrame, AccountsState};
use crate::tui::view::{MainTab, panel, render_footer, render_tab_bar};
use crossterm::event::KeyCode;
use ratatui::Frame;
use ratatui::layout::{Alignment, Constraint, Layout, Rect};
use ratatui::text::Line;
use ratatui::widgets::{Paragraph, Wrap};
use toly_core::AccountConfig;

/// Rows reserved for the form validation/outcome notice.
const NOTICE_ROWS: u16 = 2;
/// Rows reserved for the footer divider and key hints.
const BOTTOM_ROWS: u16 = 2;

impl AccountsState {
    /// Whether any account form or confirmation sheet is currently open.
    pub(in crate::tui::accounts) const fn has_open_form(&self) -> bool {
        self.edit.is_some() || self.import.is_some() || self.add.is_some() || self.removal.is_some()
    }

    /// Dispatches a key to whichever legacy form or confirmation sheet is open.
    pub(in crate::tui::accounts) fn handle_form_key(
        &mut self,
        code: KeyCode,
    ) -> Option<AccountsEffect> {
        if self.edit.is_some() {
            return Some(self.handle_edit_key(code));
        }
        if self.import.is_some() {
            return Some(self.handle_import_key(code));
        }
        if self.add.is_some() {
            return Some(self.handle_add_key(code));
        }
        if self.removal.is_some() {
            return Some(self.handle_removal_key(code));
        }
        None
    }
}

impl AccountsFrame<'_> {
    /// Renders an open legacy form (`add`, `import`, `edit`, or `remove`) when active.
    pub(super) fn try_render_form(
        &self,
        frame: &mut Frame<'_>,
        area: Rect,
        detail: Option<&AccountConfig>,
    ) -> bool {
        if !self.state.has_open_form() {
            return false;
        }
        if self.state.edit.is_some() && detail.is_none() {
            return false;
        }
        if self.state.removal.is_some() && detail.is_none() {
            return false;
        }

        let title = match detail {
            _ if self.state.add.is_some() => " Accounts > add ".to_owned(),
            _ if self.state.import.is_some() => " Accounts > import ".to_owned(),
            Some(account) => format!(" Accounts > {} ", account.id),
            None => " Accounts ".to_owned(),
        };
        let count = format!(" {} accounts ", self.data.accounts.len());
        let block = panel(title, true, self.theme)
            .title(Line::raw(count).alignment(Alignment::Right))
            .border_style(self.theme.line());
        let inner = render_tab_bar(frame, block.inner(area), MainTab::Accounts, self.theme);
        frame.render_widget(block, area);
        let [body, notice, bottom] = Layout::vertical([
            Constraint::Min(0),
            Constraint::Length(NOTICE_ROWS),
            Constraint::Length(BOTTOM_ROWS),
        ])
        .areas(inner);

        let keys: Vec<(&str, &str)> = if let Some(list) = &self.state.import {
            self.render_import(frame, body, list);
            vec![
                ("↑↓", "move"),
                ("space", "mark"),
                ("enter", "import"),
                ("esc", "cancel"),
            ]
        } else if let Some(form) = &self.state.add {
            self.render_add(frame, body, form);
            vec![
                ("↑↓/tab", "field"),
                ("space/←→", "change"),
                ("enter", "add"),
                ("esc", "cancel"),
            ]
        } else if let Some((account, form)) = detail.zip(self.state.edit.as_ref()) {
            self.render_edit(frame, body, account, form);
            vec![("tab", "next field"), ("enter", "save"), ("esc", "cancel")]
        } else if let Some((account, form)) = detail.zip(self.state.removal.as_ref()) {
            self.render_removal(frame, body, account, form);
            if form.typed.is_some() {
                vec![("enter", "delete"), ("esc", "back")]
            } else {
                vec![("↑↓", "choose"), ("enter", "select"), ("esc", "cancel")]
            }
        } else {
            Vec::new()
        };

        if let Some(text) = self.state.notice.as_deref().or(self.status) {
            let paragraph = Paragraph::new(Line::styled(text.to_owned(), self.theme.ink()))
                .wrap(Wrap { trim: true });
            let padded = Rect::new(
                notice.x + 1,
                notice.y,
                notice.width.saturating_sub(2),
                notice.height,
            );
            frame.render_widget(paragraph, padded);
        }
        render_footer(frame, bottom, &keys, self.theme);
        true
    }
}
