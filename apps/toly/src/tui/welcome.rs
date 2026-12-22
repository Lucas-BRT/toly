//! First-run account import.

#[cfg(test)]
mod tests;
mod view;

use crate::ops::import::{ImportCandidate, Imported};
use crate::tui::accounts::import::{FormPicked, ImportList, Picked};
use crossterm::event::{KeyCode, KeyModifiers};
use toly_core::ProviderKind;

pub(super) use view::WelcomeFrame;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum WelcomeEffect {
    None,
    Quit,
    Import(Vec<ProviderKind>),
    Finish,
    Add,
    Retry,
}

#[derive(Debug, Clone)]
pub(super) struct WelcomeState {
    list: ImportList,
    notice: Option<String>,
    imported: Vec<Imported>,
    scan_failed: bool,
    failure_add: bool,
    refreshing: bool,
}

impl Default for WelcomeState {
    fn default() -> Self {
        Self::start()
    }
}

impl WelcomeState {
    pub(super) fn start() -> Self {
        Self {
            list: ImportList::for_accounts(),
            notice: None,
            imported: Vec::new(),
            scan_failed: false,
            failure_add: false,
            refreshing: false,
        }
    }

    pub(super) fn found(&mut self, candidates: Vec<ImportCandidate>) {
        self.list.found(candidates);
        self.scan_failed = false;
        self.refreshing = false;
    }

    pub(super) fn scan_failed(&mut self) {
        self.scan_failed = true;
        self.refreshing = false;
        self.failure_add = false;
        self.notice = Some("Discovery failed. Retry or add an account manually.".into());
    }

    pub(super) fn scanning(&mut self) {
        self.scan_failed = false;
        self.refreshing = true;
        self.notice = None;
    }

    pub(super) fn remember(&mut self, imported: Vec<Imported>) {
        for item in imported {
            if !self.imported.iter().any(|old| old.id == item.id) {
                self.imported.push(item);
            }
        }
    }

    pub(super) fn imported(&self) -> &[Imported] {
        &self.imported
    }

    pub(super) fn set_notice(&mut self, notice: impl Into<String>) {
        self.notice = Some(notice.into());
    }

    pub(super) fn handle_key(&mut self, code: KeyCode, modifiers: KeyModifiers) -> WelcomeEffect {
        if modifiers.contains(KeyModifiers::CONTROL) && code == KeyCode::Char('c')
            || code == KeyCode::Char('q')
        {
            return WelcomeEffect::Quit;
        }
        if code == KeyCode::Esc || code == KeyCode::Char('s') {
            return WelcomeEffect::Finish;
        }
        if code == KeyCode::Char('r') {
            return WelcomeEffect::Retry;
        }
        if self.scan_failed {
            return match code {
                KeyCode::Up | KeyCode::Down | KeyCode::Tab | KeyCode::BackTab => {
                    self.failure_add = !self.failure_add;
                    WelcomeEffect::None
                }
                KeyCode::Enter if self.failure_add => WelcomeEffect::Add,
                KeyCode::Enter => WelcomeEffect::Retry,
                _ => WelcomeEffect::None,
            };
        }
        if self.refreshing
            && (code == KeyCode::Enter
                && self.list.selected_form_row() == crate::tui::accounts::import::FormRow::Submit
                || modifiers.contains(KeyModifiers::CONTROL) && code == KeyCode::Char('g'))
        {
            self.set_notice("Still refreshing discovery; please wait.");
            return WelcomeEffect::None;
        }
        match self.list.handle_form_key(code, modifiers) {
            FormPicked::AddAccount => WelcomeEffect::Add,
            FormPicked::Picked(Picked::Import(providers)) => WelcomeEffect::Import(providers),
            FormPicked::Picked(Picked::Cancelled) => WelcomeEffect::Finish,
            FormPicked::Picked(Picked::Refused(why)) => {
                self.set_notice(why);
                WelcomeEffect::None
            }
            FormPicked::Picked(Picked::Open) => WelcomeEffect::None,
        }
    }
}
