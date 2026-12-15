//! The Launch (`Home`) screen: active route decision, scoped actions, and Menu search.

mod herd;
mod model;
#[cfg(test)]
mod tests;
mod view;

use crate::run::agents::AgentTarget;
use crate::tui::maintenance::MaintenanceStart;
use crate::tui::view::{TextInput, TextKeyOutcome};
use crossterm::event::{KeyCode, KeyModifiers};
use model::{Action, Entry, PALETTE_PREFIX};
use std::cell::Cell;
use std::time::Duration;
use toly_core::AccountId;

pub(super) use model::{HomeData, HomeModel};
pub(super) use view::HomeFrame;

/// Page step for PgUp/PgDn in Menu results and Help scrolling.
const PAGE_STEP: usize = 8;

/// What a key on Launch or Menu asks the event loop to do.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum HomeEffect {
    None,
    /// Return to Launch (`Home`).
    Home,
    /// Pop / stay at root Launch when Esc is pressed.
    FocusTabs,
    Quit,
    Probe,
    Accounts(Option<AccountId>),
    /// Open the form that adds an account.
    Add,
    /// Open the checklist of logins to import.
    Import,
    /// Open the routing settings.
    Routing,
    /// Open the global preferences.
    Settings,
    /// Open the checks of binaries, profiles and permissions.
    Doctor,
    /// Open the maintenance screen (updates, setup, or read-only uninstall preview).
    Maintenance(MaintenanceStart),
    /// Open the run options.
    Options(OptionsStart),
    /// Run an agent, which takes the terminal.
    Run(AgentTarget),
    /// Run one account's agent on that account.
    RunOn(AccountId),
    /// Open the sessions browser, optionally filtered to one account.
    Sessions(Option<AccountId>),
    /// Open the telemetry observer, optionally focused on one account.
    Telemetry(Option<AccountId>),
    /// Continue the most recent session of one account in the current folder.
    ResumeLast(AccountId),
    /// Log an account in, which takes the terminal.
    Login(AccountId),
}

/// What the run options start on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum OptionsStart {
    /// The recommended agent.
    Recommended,
    Agent(AgentTarget),
    Account(AccountId),
}

/// What the user has typed and selected on Launch / Menu.
#[derive(Debug, Clone)]
pub(super) struct HomeState {
    query: TextInput,
    /// Menu / search find box owns keyboard input.
    typing: bool,
    selected: usize,
    /// Action the user deliberately highlighted, preserved across background refreshes.
    selected_action: Option<Action>,
    /// Stable account identity while the comparison list owns focus.
    focused_account: Option<AccountId>,
    /// Whether Tab has moved focus from the decision to the comparison list.
    account_list_focused: bool,
    /// Last rendered shell tier; compact keeps the account list reachable through Accounts rows.
    account_panel_available: Cell<bool>,
    /// Answer to the last choice or feedback notice.
    notice: Option<String>,
    help: bool,
    help_scroll: usize,
}

impl Default for HomeState {
    fn default() -> Self {
        Self {
            query: TextInput::default(),
            typing: false,
            selected: 0,
            selected_action: None,
            focused_account: None,
            account_list_focused: false,
            account_panel_available: Cell::new(true),
            notice: None,
            help: false,
            help_scroll: 0,
        }
    }
}

impl HomeState {
    fn lines<'a>(&self, model: &'a HomeModel) -> Vec<&'a Entry> {
        if self.typing {
            return model.search(self.query.as_str());
        }
        model.launch_rows.iter().collect()
    }

    /// Primary verb for the currently selected row, if any concrete row is focused.
    pub(super) fn selected_verb(&self, model: &HomeModel) -> Option<&'static str> {
        if self.account_list_focused {
            return self
                .focused_account
                .as_ref()
                .and_then(|id| model.account_panel.iter().find(|row| &row.id == id))
                .map(|row| {
                    if row.runnable() {
                        "Run account"
                    } else {
                        "Open account"
                    }
                });
        }
        self.lines(model)
            .get(self.selected)
            .map(|entry| entry.action.enter_label())
    }

    /// Replaces the answer to the last choice.
    pub(super) fn set_notice(&mut self, notice: impl Into<String>) {
        self.notice = Some(notice.into());
    }

    /// Whether the Menu / search find field currently owns input.
    pub(in crate::tui) const fn is_typing(&self) -> bool {
        self.typing
    }

    /// Whether the contextual Help sheet is open.
    pub(in crate::tui) const fn is_help(&self) -> bool {
        self.help
    }

    pub(in crate::tui) const fn account_list_focused(&self) -> bool {
        self.account_list_focused
    }

    /// Whether a text input or overlay currently owns digit and shortcut keys.
    pub(in crate::tui) const fn captures_digits(&self) -> bool {
        self.typing || self.help
    }

    /// Keeps selection valid and preserves the focused row by identity across refreshes.
    pub(super) fn clamp(&mut self, model: &HomeModel, _now: Duration) {
        if self.account_list_focused {
            if model.account_panel.is_empty() {
                self.account_list_focused = false;
                self.focused_account = None;
            } else if self
                .focused_account
                .as_ref()
                .is_none_or(|id| !model.account_panel.iter().any(|row| &row.id == id))
            {
                self.focused_account = model
                    .account_panel
                    .get(self.selected)
                    .or_else(|| model.account_panel.first())
                    .map(|row| row.id.clone());
            }
        }
        let lines = self.lines(model);
        if let Some(wanted) = &self.selected_action {
            if let Some(pos) = lines.iter().position(|entry| &entry.action == wanted) {
                self.selected = pos;
            } else {
                self.selected = self.selected.min(lines.len().saturating_sub(1));
                self.selected_action = lines.get(self.selected).map(|entry| entry.action.clone());
            }
        } else {
            self.selected = self.selected.min(lines.len().saturating_sub(1));
        }
    }

    fn move_selection(&mut self, forward: bool, model: &HomeModel) {
        let lines = self.lines(model);
        let count = lines.len();
        if count == 0 {
            self.selected = 0;
            self.selected_action = None;
            return;
        }
        self.selected = if forward {
            (self.selected + 1).min(count - 1)
        } else {
            self.selected.saturating_sub(1)
        };
        self.selected_action = lines.get(self.selected).map(|entry| entry.action.clone());
    }

    fn step_selection(&mut self, delta: isize, model: &HomeModel) {
        let lines = self.lines(model);
        let count = lines.len();
        if count == 0 {
            self.selected = 0;
            self.selected_action = None;
            return;
        }
        let target = if delta < 0 {
            self.selected.saturating_sub(delta.unsigned_abs())
        } else {
            self.selected
                .saturating_add(delta.unsigned_abs())
                .min(count - 1)
        };
        self.selected = target;
        self.selected_action = lines.get(self.selected).map(|entry| entry.action.clone());
    }

    fn jump_edge(&mut self, to_end: bool, model: &HomeModel) {
        let lines = self.lines(model);
        let count = lines.len();
        if count == 0 {
            self.selected = 0;
            self.selected_action = None;
            return;
        }
        self.selected = if to_end { count - 1 } else { 0 };
        self.selected_action = lines.get(self.selected).map(|entry| entry.action.clone());
    }

    /// Opens the `/` Menu on Home with an empty query (showing destinations first).
    pub(in crate::tui) fn open_palette(&mut self) {
        self.help = false;
        self.help_scroll = 0;
        self.type_text(String::new());
    }

    fn type_text(&mut self, query: String) {
        self.query = TextInput::from_text(query);
        self.typing = true;
        self.selected = 0;
        self.selected_action = None;
        self.notice = None;
    }

    fn close_prompt(&mut self) {
        self.query = TextInput::default();
        self.typing = false;
        self.selected = 0;
        self.selected_action = None;
        self.notice = None;
    }

    fn activate(&mut self, action: Action) -> HomeEffect {
        let effect = match action {
            Action::Home => HomeEffect::Home,
            Action::Search(query) => {
                self.type_text(query);
                return HomeEffect::None;
            }
            Action::Explain(reason) => {
                self.notice = Some(reason);
                return HomeEffect::None;
            }
            Action::Help => {
                self.help = true;
                self.help_scroll = 0;
                HomeEffect::None
            }
            Action::Quit => HomeEffect::Quit,
            Action::Probe => HomeEffect::Probe,
            Action::Accounts(id) => HomeEffect::Accounts(id),
            Action::Add => HomeEffect::Add,
            Action::Import => HomeEffect::Import,
            Action::Routing => HomeEffect::Routing,
            Action::Settings => HomeEffect::Settings,
            Action::Doctor => HomeEffect::Doctor,
            Action::Maintenance(start) => HomeEffect::Maintenance(start),
            Action::Run(target) => HomeEffect::Run(target),
            Action::RunOn(id) => HomeEffect::RunOn(id),
            Action::Sessions(id) => HomeEffect::Sessions(id),
            Action::Telemetry(id) => HomeEffect::Telemetry(id),
            Action::ResumeLast(id) => HomeEffect::ResumeLast(id),
            Action::Options(id) => HomeEffect::Options(OptionsStart::Account(id)),
            Action::OptionsTarget(Some(target)) => HomeEffect::Options(OptionsStart::Agent(target)),
            Action::OptionsTarget(None) => HomeEffect::Options(OptionsStart::Recommended),
            Action::Login(id) => HomeEffect::Login(id),
        };
        if self.typing {
            self.close_prompt();
        }
        effect
    }

    /// Handles one key at `now`.
    pub(super) fn handle_key(
        &mut self,
        code: KeyCode,
        modifiers: KeyModifiers,
        model: &HomeModel,
        _now: Duration,
        _animate: bool,
    ) -> HomeEffect {
        if modifiers.contains(KeyModifiers::CONTROL) && code == KeyCode::Char('c') {
            return HomeEffect::Quit;
        }
        if self.help {
            return self.handle_help_key(code);
        }
        if self.typing {
            return self.handle_typing_key(code, modifiers, model);
        }
        if !self.account_panel_available.get() {
            self.account_list_focused = false;
        }
        if modifiers.contains(KeyModifiers::CONTROL) {
            return HomeEffect::None;
        }
        if self.account_list_focused {
            return self.handle_account_list_key(code, model);
        }
        match code {
            KeyCode::Tab
                if self.account_panel_available.get() && !model.account_panel.is_empty() =>
            {
                self.account_list_focused = true;
                self.focused_account = self
                    .focused_account
                    .as_ref()
                    .filter(|id| model.account_panel.iter().any(|row| &row.id == *id))
                    .cloned()
                    .or_else(|| {
                        model
                            .displayed_account()
                            .filter(|id| model.account_panel.iter().any(|row| &row.id == *id))
                            .cloned()
                            .or_else(|| model.account_panel.first().map(|row| row.id.clone()))
                    });
            }
            KeyCode::Down | KeyCode::Char('j') | KeyCode::Tab => {
                self.move_selection(true, model);
            }
            KeyCode::Up | KeyCode::Char('k') | KeyCode::BackTab => {
                self.move_selection(false, model);
            }
            KeyCode::Home | KeyCode::PageUp => self.jump_edge(false, model),
            KeyCode::End | KeyCode::PageDown => self.jump_edge(true, model),
            KeyCode::Enter => {
                let action = self
                    .lines(model)
                    .get(self.selected)
                    .map(|e| e.action.clone());
                if let Some(action) = action {
                    return self.activate(action);
                }
            }
            KeyCode::Esc => {
                self.close_prompt();
                return HomeEffect::FocusTabs;
            }
            KeyCode::Char(PALETTE_PREFIX) => self.open_palette(),
            KeyCode::Char('?') => {
                self.help = true;
                self.help_scroll = 0;
            }
            KeyCode::Char('q') => return HomeEffect::Quit,
            KeyCode::Char('a') => return HomeEffect::Add,
            KeyCode::Char('i') => return HomeEffect::Import,
            KeyCode::Char('r') => return HomeEffect::Probe,
            KeyCode::Char('o') => return HomeEffect::Options(model.options_start()),
            KeyCode::Char('c') => {
                if let Some(id) = model.displayed_account() {
                    return HomeEffect::ResumeLast(id.clone());
                }
            }
            KeyCode::Char('l') => {
                if let Some(id) = model.login_problem_account() {
                    return HomeEffect::Login(id.clone());
                }
            }
            _ => {}
        }
        HomeEffect::None
    }

    fn handle_account_list_key(&mut self, code: KeyCode, model: &HomeModel) -> HomeEffect {
        let current = self
            .focused_account
            .as_ref()
            .and_then(|id| model.account_panel.iter().position(|row| &row.id == id));
        match code {
            KeyCode::Tab | KeyCode::Esc | KeyCode::BackTab => {
                self.account_list_focused = false;
                self.focused_account = None;
            }
            KeyCode::Down | KeyCode::Char('j') => {
                let next = current
                    .unwrap_or(0)
                    .saturating_add(1)
                    .min(model.account_panel.len().saturating_sub(1));
                self.focused_account = model.account_panel.get(next).map(|row| row.id.clone());
            }
            KeyCode::Up | KeyCode::Char('k') => {
                let previous = current.unwrap_or(0).saturating_sub(1);
                self.focused_account = model.account_panel.get(previous).map(|row| row.id.clone());
            }
            KeyCode::Enter => {
                let Some(row) = self
                    .focused_account
                    .as_ref()
                    .and_then(|id| model.account_panel.iter().find(|row| &row.id == id))
                else {
                    return HomeEffect::None;
                };
                if row.runnable() {
                    return HomeEffect::RunOn(row.id.clone());
                }
                if row.health == toly_core::AccountHealth::AuthRequired {
                    return HomeEffect::Login(row.id.clone());
                }
                return HomeEffect::Accounts(Some(row.id.clone()));
            }
            KeyCode::Char('/') => self.open_palette(),
            KeyCode::Char('?') => {
                self.help = true;
                self.help_scroll = 0;
            }
            KeyCode::Char('q') => return HomeEffect::Quit,
            _ => {}
        }
        HomeEffect::None
    }

    fn handle_help_key(&mut self, code: KeyCode) -> HomeEffect {
        match code {
            KeyCode::Char('?' | 'q') | KeyCode::Esc => {
                self.help = false;
                self.help_scroll = 0;
            }
            KeyCode::Down | KeyCode::Char('j') => {
                self.help_scroll = self.help_scroll.saturating_add(1);
            }
            KeyCode::Up | KeyCode::Char('k') => {
                self.help_scroll = self.help_scroll.saturating_sub(1);
            }
            KeyCode::PageDown => {
                self.help_scroll = self.help_scroll.saturating_add(PAGE_STEP);
            }
            KeyCode::PageUp => {
                self.help_scroll = self.help_scroll.saturating_sub(PAGE_STEP);
            }
            KeyCode::Home => self.help_scroll = 0,
            KeyCode::End => self.help_scroll = usize::MAX,
            _ => {}
        }
        HomeEffect::None
    }

    fn handle_typing_key(
        &mut self,
        code: KeyCode,
        modifiers: KeyModifiers,
        model: &HomeModel,
    ) -> HomeEffect {
        match code {
            KeyCode::Down => self.move_selection(true, model),
            KeyCode::Up => self.move_selection(false, model),
            KeyCode::PageDown => {
                self.step_selection(isize::try_from(PAGE_STEP).unwrap_or(8), model);
            }
            KeyCode::PageUp => {
                self.step_selection(-isize::try_from(PAGE_STEP).unwrap_or(8), model);
            }
            KeyCode::Enter => {
                let action = self
                    .lines(model)
                    .get(self.selected)
                    .map(|e| e.action.clone());
                if let Some(action) = action {
                    return self.activate(action);
                }
            }
            KeyCode::Esc => self.close_prompt(),
            KeyCode::Tab if self.query.as_str().starts_with(PALETTE_PREFIX) => {
                let label = self
                    .lines(model)
                    .get(self.selected)
                    .map(|e| e.label.clone());
                if let Some(label) = label {
                    self.type_text(label);
                }
            }
            _ => {
                if self.query.handle_key(code, modifiers) == TextKeyOutcome::Changed {
                    self.selected = 0;
                    self.selected_action = None;
                    self.notice = None;
                }
            }
        }
        HomeEffect::None
    }
}
