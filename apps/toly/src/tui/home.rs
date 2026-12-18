//! The Launch (`Home`) screen: active route decision, scoped actions, and Menu search.

mod herd;
mod model;
#[cfg(test)]
mod tests;
mod view;

use crate::ops::sessions::ListedSession;
use crate::run::agents::AgentTarget;
use crate::tui::maintenance::MaintenanceStart;
use crate::tui::view::{TextInput, TextKeyOutcome};
use crossterm::event::{KeyCode, KeyModifiers};
use model::{Action, Entry, PALETTE_PREFIX};
use std::cell::Cell;
use std::time::Duration;
use toly_core::{AccountHealth, AccountId};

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
    /// Resume a specific recent session from the Launch recent-sessions column.
    ResumeSession(ListedSession),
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

/// Which interactive column/region owns focus on Launch (`Laptop` and `FullScreen`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(in crate::tui) enum LaunchFocus {
    #[default]
    Decision,
    Accounts,
    RecentAll,
    RecentSession,
}

/// Default recent-sessions limit before the first render.
const DEFAULT_RECENT_LIMIT: usize = 3;
/// Default recent-sessions row step before the first render.
const DEFAULT_RECENT_STEP: usize = 3;
/// Number of accounts at or below which Launch expands every quota window.
const EXPAND_ALL_WINDOWS_LIMIT: usize = 4;

/// What the user has typed and selected on Launch / Menu.
#[derive(Debug, Clone)]
pub(super) struct HomeState {
    query: TextInput,
    /// Menu / search find box owns keyboard input.
    typing: bool,
    selected: usize,
    /// Action the user deliberately highlighted, preserved across background refreshes.
    selected_action: Option<Action>,
    /// Active column/region on Launch (`Decision`, `Accounts`, `RecentAll`, `RecentSession`).
    focus: LaunchFocus,
    /// Stable account identity while the comparison list owns focus.
    focused_account: Option<AccountId>,
    /// Cached recent sessions in the current folder shown beside the Accounts table.
    recent_sessions: Vec<ListedSession>,
    /// Stable session identity while a recent session owns focus.
    focused_session: Option<(AccountId, String)>,
    /// Last rendered split state; narrow viewports keep accounts reachable via `Accounts (N)`.
    account_panel_available: Cell<bool>,
    /// Visible recent session count derived from the last rendered height.
    recent_limit: Cell<usize>,
    /// Row stride between recent session entries derived from the last rendered height.
    recent_step: Cell<usize>,
    /// Account row gap derived from the last rendered height (`0`, `1`, or `2` extra lines).
    account_gap_rows: Cell<usize>,
    /// Whether all quota windows were expanded in the last rendered accounts table.
    account_show_all: Cell<bool>,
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
            focus: LaunchFocus::Decision,
            focused_account: None,
            recent_sessions: Vec::new(),
            focused_session: None,
            account_panel_available: Cell::new(true),
            recent_limit: Cell::new(DEFAULT_RECENT_LIMIT),
            recent_step: Cell::new(DEFAULT_RECENT_STEP),
            account_gap_rows: Cell::new(1),
            account_show_all: Cell::new(false),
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
        if self.account_panel_available.get() {
            return model
                .launch_rows
                .iter()
                .filter(|entry| entry.section == "PRIMARY")
                .collect();
        }
        model.launch_rows.iter().collect()
    }

    /// Updates cached recent sessions shown in the Launch right column.
    pub(in crate::tui) fn set_recent_sessions(&mut self, sessions: Vec<ListedSession>) {
        self.recent_sessions = sessions;
    }

    /// Visible recent sessions capped for the current tier (`3` on Laptop, `4` on `FullScreen`).
    pub(super) fn visible_recent_sessions(&self) -> &[ListedSession] {
        let limit = self.recent_limit.get().min(self.recent_sessions.len());
        &self.recent_sessions[..limit]
    }

    /// Primary verb for the currently selected row, if any concrete row is focused.
    pub(super) fn selected_verb(&self, model: &HomeModel) -> Option<&'static str> {
        match self.focus {
            LaunchFocus::Accounts => self
                .focused_account
                .as_ref()
                .and_then(|id| model.account_panel.iter().find(|row| &row.id == id))
                .map(|row| {
                    if row.runnable() {
                        "Run account"
                    } else if row.health == AccountHealth::AuthRequired {
                        "Log in"
                    } else {
                        "Open account"
                    }
                }),
            LaunchFocus::RecentAll => Some("Open"),
            LaunchFocus::RecentSession => Some("Resume"),
            LaunchFocus::Decision => self
                .lines(model)
                .get(self.selected)
                .map(|entry| entry.action.enter_label()),
        }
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
        matches!(self.focus, LaunchFocus::Accounts)
    }

    pub(in crate::tui) const fn launch_focus(&self) -> LaunchFocus {
        self.focus
    }

    /// Whether a text input or overlay currently owns digit and shortcut keys.
    pub(in crate::tui) const fn captures_digits(&self) -> bool {
        self.typing || self.help
    }

    /// Keeps selection valid and preserves the focused row by identity across refreshes.
    pub(super) fn clamp(&mut self, model: &HomeModel, _now: Duration) {
        if !self.account_panel_available.get() && self.focus != LaunchFocus::Decision {
            self.focus = LaunchFocus::Decision;
            self.focused_account = None;
            self.focused_session = None;
        }
        match self.focus {
            LaunchFocus::Accounts => {
                if model.account_panel.is_empty() {
                    self.focus = LaunchFocus::Decision;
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
            LaunchFocus::RecentSession => {
                let visible = self.visible_recent_sessions();
                if let Some((account_id, session_id)) = &self.focused_session {
                    if !visible
                        .iter()
                        .any(|s| &s.account_id == account_id && s.session.id.as_str() == session_id)
                    {
                        self.focused_session = visible
                            .first()
                            .map(|s| (s.account_id.clone(), s.session.id.as_str().to_owned()));
                    }
                } else {
                    self.focused_session = visible
                        .first()
                        .map(|s| (s.account_id.clone(), s.session.id.as_str().to_owned()));
                }
                if self.focused_session.is_none() {
                    self.focus = LaunchFocus::RecentAll;
                }
            }
            LaunchFocus::Decision | LaunchFocus::RecentAll => {}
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
        if !self.typing && !self.account_panel_available.get() {
            // In Compact, `Sessions` sits in the right column beside `Accounts (N)`.
            // Up/Down stay within the active column; Left/Right cross between them.
            let sessions_idx = lines
                .iter()
                .position(|entry| matches!(entry.action, Action::Sessions(None)));
            if let Some(sess_idx) = sessions_idx {
                if self.selected == sess_idx {
                    return;
                }
                let left_end = sess_idx.saturating_sub(1);
                self.selected = if forward {
                    (self.selected + 1).min(left_end)
                } else {
                    self.selected.saturating_sub(1)
                };
                self.selected_action = lines.get(self.selected).map(|entry| entry.action.clone());
                return;
            }
        }
        if !self.typing
            && self.account_panel_available.get()
            && forward
            && self.selected + 1 >= count
            && !model.account_panel.is_empty()
        {
            self.focus_accounts_at(model, Some(0));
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

    pub(in crate::tui) fn open_help(&mut self) {
        self.typing = false;
        self.help = true;
        self.help_scroll = 0;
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
        if !self.account_panel_available.get() && self.focus != LaunchFocus::Decision {
            self.focus = LaunchFocus::Decision;
        }
        if modifiers.contains(KeyModifiers::CONTROL) {
            return HomeEffect::None;
        }
        match self.focus {
            LaunchFocus::Accounts => return self.handle_account_list_key(code, model),
            LaunchFocus::RecentAll | LaunchFocus::RecentSession => {
                return self.handle_recent_key(code, model);
            }
            LaunchFocus::Decision => {}
        }
        if !self.account_panel_available.get() {
            return self.handle_compact_key(code, model);
        }
        match code {
            KeyCode::Tab
                if self.account_panel_available.get() && !model.account_panel.is_empty() =>
            {
                self.focus_accounts_default(model);
            }
            KeyCode::Right => {
                self.focus = LaunchFocus::RecentAll;
                self.focused_session = None;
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

    fn handle_compact_key(&mut self, code: KeyCode, model: &HomeModel) -> HomeEffect {
        let lines = self.lines(model);
        let sessions_idx = lines
            .iter()
            .position(|entry| matches!(entry.action, Action::Sessions(None)));
        let on_sessions = sessions_idx.is_some_and(|idx| self.selected == idx);
        match code {
            KeyCode::Right | KeyCode::Tab => {
                if let Some(sess_idx) = sessions_idx {
                    self.selected = sess_idx;
                    self.selected_action = Some(lines[sess_idx].action.clone());
                }
            }
            KeyCode::Left => {
                if on_sessions && let Some(sess_idx) = sessions_idx {
                    let left_idx = sess_idx.saturating_sub(1);
                    self.selected = left_idx;
                    self.selected_action = lines.get(left_idx).map(|entry| entry.action.clone());
                }
            }
            KeyCode::BackTab => {
                if on_sessions && let Some(sess_idx) = sessions_idx {
                    let left_idx = sess_idx.saturating_sub(1);
                    self.selected = left_idx;
                    self.selected_action = lines.get(left_idx).map(|entry| entry.action.clone());
                } else {
                    self.move_selection(false, model);
                }
            }
            KeyCode::Down | KeyCode::Char('j') => self.move_selection(true, model),
            KeyCode::Up | KeyCode::Char('k') => self.move_selection(false, model),
            KeyCode::Home | KeyCode::PageUp => {
                if !on_sessions {
                    self.jump_edge(false, model);
                }
            }
            KeyCode::End | KeyCode::PageDown => {
                if let Some(sess_idx) = sessions_idx {
                    let left_end = sess_idx.saturating_sub(1);
                    if !on_sessions {
                        self.selected = left_end;
                        self.selected_action =
                            lines.get(left_end).map(|entry| entry.action.clone());
                    }
                } else {
                    self.jump_edge(true, model);
                }
            }
            KeyCode::Enter => {
                let action = lines.get(self.selected).map(|e| e.action.clone());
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

    fn focus_accounts_default(&mut self, model: &HomeModel) {
        self.focus = LaunchFocus::Accounts;
        self.focused_session = None;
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

    fn focus_accounts_at(&mut self, model: &HomeModel, index: Option<usize>) {
        if model.account_panel.is_empty() {
            self.focus = LaunchFocus::Decision;
            self.focused_account = None;
            return;
        }
        self.focus = LaunchFocus::Accounts;
        self.focused_session = None;
        let idx = index.unwrap_or(0).min(model.account_panel.len() - 1);
        self.focused_account = Some(model.account_panel[idx].id.clone());
    }

    fn account_row_y_offsets(&self, model: &HomeModel) -> Vec<usize> {
        let show_all =
            self.account_show_all.get() || model.account_panel.len() <= EXPAND_ALL_WINDOWS_LIMIT;
        let gap = self.account_gap_rows.get();
        let mut ys = Vec::with_capacity(model.account_panel.len());
        let mut row = 4usize;
        for acct in &model.account_panel {
            ys.push(row);
            let win_count = acct.status.as_ref().map_or(1, |st| {
                if st.windows.is_empty() {
                    1
                } else if show_all {
                    st.windows.len()
                } else {
                    1
                }
            });
            row += win_count + gap;
        }
        ys
    }

    fn recent_y_offset(&self, index: Option<usize>) -> usize {
        let step = self.recent_step.get().max(2);
        index.map_or(0, |idx| 3 + idx * step)
    }

    fn handle_account_list_key(&mut self, code: KeyCode, model: &HomeModel) -> HomeEffect {
        let current = self
            .focused_account
            .as_ref()
            .and_then(|id| model.account_panel.iter().position(|row| &row.id == id));
        match code {
            KeyCode::Tab | KeyCode::Esc | KeyCode::BackTab | KeyCode::Left => {
                self.focus = LaunchFocus::Decision;
                if matches!(code, KeyCode::Esc | KeyCode::BackTab | KeyCode::Tab) {
                    self.focused_account = None;
                }
            }
            KeyCode::Right => {
                let acct_idx = current.unwrap_or(0);
                let acct_y = self
                    .account_row_y_offsets(model)
                    .get(acct_idx)
                    .copied()
                    .unwrap_or(4);
                let visible = self.visible_recent_sessions();
                let mut best: Option<(usize, usize)> = None;
                for (idx, _) in visible.iter().enumerate() {
                    let dist = acct_y.abs_diff(self.recent_y_offset(Some(idx)));
                    if best.is_none_or(|(_, best_d)| dist < best_d) {
                        best = Some((idx, dist));
                    }
                }
                let all_dist = acct_y.abs_diff(self.recent_y_offset(None));
                if let Some((best_idx, best_d)) = best
                    && best_d < all_dist
                {
                    let target_session = (
                        visible[best_idx].account_id.clone(),
                        visible[best_idx].session.id.as_str().to_owned(),
                    );
                    self.focus = LaunchFocus::RecentSession;
                    self.focused_session = Some(target_session);
                } else {
                    self.focus = LaunchFocus::RecentAll;
                    self.focused_session = None;
                }
            }
            KeyCode::Down | KeyCode::Char('j') => {
                let next = current
                    .unwrap_or(0)
                    .saturating_add(1)
                    .min(model.account_panel.len().saturating_sub(1));
                self.focused_account = model.account_panel.get(next).map(|row| row.id.clone());
            }
            KeyCode::Up | KeyCode::Char('k') => {
                let cur = current.unwrap_or(0);
                if cur == 0 {
                    self.focus = LaunchFocus::Decision;
                    let lines = self.lines(model);
                    self.selected = lines.len().saturating_sub(1);
                    self.selected_action =
                        lines.get(self.selected).map(|entry| entry.action.clone());
                } else {
                    self.focused_account =
                        model.account_panel.get(cur - 1).map(|row| row.id.clone());
                }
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
                if row.health == AccountHealth::AuthRequired {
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
            KeyCode::Char('a') => return HomeEffect::Add,
            KeyCode::Char('i') => return HomeEffect::Import,
            KeyCode::Char('r') => return HomeEffect::Probe,
            KeyCode::Char('o') => return HomeEffect::Options(model.options_start()),
            _ => {}
        }
        HomeEffect::None
    }

    fn handle_recent_key(&mut self, code: KeyCode, model: &HomeModel) -> HomeEffect {
        let visible = self.visible_recent_sessions().to_vec();
        let current_idx = self.focused_session.as_ref().and_then(|(acct, sess)| {
            visible
                .iter()
                .position(|s| &s.account_id == acct && s.session.id.as_str() == sess)
        });
        match code {
            KeyCode::Esc | KeyCode::BackTab => {
                self.focus = LaunchFocus::Decision;
                self.focused_session = None;
            }
            KeyCode::Left => {
                if model.account_panel.is_empty() {
                    self.focus = LaunchFocus::Decision;
                    self.focused_session = None;
                    return HomeEffect::None;
                }
                let target_y = if self.focus == LaunchFocus::RecentAll {
                    self.recent_y_offset(None)
                } else {
                    self.recent_y_offset(current_idx.or(Some(0)))
                };
                let ys = self.account_row_y_offsets(model);
                let best_acct = ys
                    .iter()
                    .enumerate()
                    .min_by_key(|(_, y)| y.abs_diff(target_y))
                    .map_or(0, |(idx, _)| idx);
                self.focus_accounts_at(model, Some(best_acct));
            }
            KeyCode::Up | KeyCode::Char('k') => {
                if self.focus == LaunchFocus::RecentSession {
                    let cur = current_idx.unwrap_or(0);
                    if cur == 0 {
                        self.focus = LaunchFocus::RecentAll;
                        self.focused_session = None;
                    } else if let Some(prev) = visible.get(cur - 1) {
                        self.focused_session =
                            Some((prev.account_id.clone(), prev.session.id.as_str().to_owned()));
                    }
                }
            }
            KeyCode::Down | KeyCode::Char('j') => match self.focus {
                LaunchFocus::RecentAll => {
                    if let Some(first) = visible.first() {
                        self.focus = LaunchFocus::RecentSession;
                        self.focused_session = Some((
                            first.account_id.clone(),
                            first.session.id.as_str().to_owned(),
                        ));
                    }
                }
                LaunchFocus::RecentSession => {
                    let next = current_idx
                        .unwrap_or(0)
                        .saturating_add(1)
                        .min(visible.len().saturating_sub(1));
                    if let Some(row) = visible.get(next) {
                        self.focused_session =
                            Some((row.account_id.clone(), row.session.id.as_str().to_owned()));
                    }
                }
                _ => {}
            },
            KeyCode::Enter => match self.focus {
                LaunchFocus::RecentAll => return HomeEffect::Sessions(None),
                LaunchFocus::RecentSession => {
                    if let Some(idx) = current_idx
                        && let Some(listed) = visible.get(idx)
                    {
                        return HomeEffect::ResumeSession(listed.clone());
                    }
                }
                _ => {}
            },
            KeyCode::Char('/') => self.open_palette(),
            KeyCode::Char('?') => {
                self.help = true;
                self.help_scroll = 0;
            }
            KeyCode::Char('q') => return HomeEffect::Quit,
            KeyCode::Char('a') => return HomeEffect::Add,
            KeyCode::Char('i') => return HomeEffect::Import,
            KeyCode::Char('r') => return HomeEffect::Probe,
            KeyCode::Char('o') => return HomeEffect::Options(model.options_start()),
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
