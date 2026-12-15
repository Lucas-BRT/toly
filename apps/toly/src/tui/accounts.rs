//! The accounts screens: the list, one account in detail, filters, and probe progress.

mod add;
mod add_view;
mod detail;
mod edit;
mod forms;
pub(in crate::tui) mod import;
mod list;
mod modes;
mod progress;
mod remove;
#[cfg(test)]
mod tests;
mod view;

use crate::tui::quota::account_state;
use chrono::{DateTime, Utc};
use crossterm::event::{KeyCode, KeyModifiers};
use std::cell::{Cell, RefCell};
use toly_core::{AccountConfig, AccountId, AccountStatus, ModelBucket, ProviderKind, StatusLookup};

pub(crate) use add::AddPreview;
pub(in crate::tui) use add::Addition;
pub(in crate::tui) use detail::{DetailColumn, DetailTab};
pub(in crate::tui) use edit::AccountChange;
pub(in crate::tui) use list::{FiltersDraft, ListAction};
pub(in crate::tui) use modes::{AccountState, FilterMode, SortMode};
pub(crate) use remove::FolderSize;
pub(in crate::tui) use remove::Removal;
pub(in crate::tui) use view::AccountsFrame;

/// Most quota or model lines shown at once in legacy detail paging.
#[cfg(test)]
pub(in crate::tui) const QUOTA_PAGE_SIZE: usize = 5;
/// Lines scrolled per PageUp/PageDown in Help or read-only detail subviews.
const HELP_PAGE_STEP: usize = 8;

/// What a key on these screens asks the event loop to do.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::tui) enum AccountsEffect {
    None,
    /// Return to the previous screen on the visit stack.
    Back,
    Quit,
    Probe,
    /// Run the agent of the account on it.
    Run(AccountId),
    /// Sign the account in.
    Login(AccountId),
    SetEnabled(AccountId, bool),
    Edit(AccountChange),
    /// Measure the profile folder, to show it with the removal question.
    MeasureProfile(AccountId),
    Remove(Removal),
    /// Read what the add form says about the account it would add.
    PreviewAdd(ProviderKind, Option<AccountId>),
    Add(Addition),
    /// Look for the installed CLIs to import.
    ReadImport,
    Import(Vec<ProviderKind>),
    /// Load local telemetry for one account's stats view or optional side panel.
    LoadTelemetry(AccountId),
    /// Open the full telemetry observer focused on `AccountId`.
    OpenTelemetry(AccountId),
    /// Open run options pre-selected to `AccountId`.
    Options(AccountId),
    /// Open the sessions browser scoped to `AccountId`.
    OpenSessions(AccountId),
}

/// The accounts and what is known about them at one instant.
#[derive(Debug, Clone, Copy)]
pub(in crate::tui) struct AccountsData<'a> {
    pub(in crate::tui) accounts: &'a [AccountConfig],
    pub(in crate::tui) statuses: &'a [AccountStatus],
    pub(in crate::tui) now: DateTime<Utc>,
}

impl<'a> AccountsData<'a> {
    pub(in crate::tui::accounts) fn status(
        &self,
        account: &AccountConfig,
    ) -> Option<&'a AccountStatus> {
        self.statuses.status_for(&account.id)
    }

    pub(in crate::tui::accounts) fn state_of(&self, account: &AccountConfig) -> AccountState {
        account_state(
            account,
            self.status(account),
            &ModelBucket::default_bucket(),
            self.now,
        )
    }
}

/// What the user has chosen on the accounts screens. The selection follows an account ID,
/// not a row index, so a background probe that reorders the list keeps the same account.
#[derive(Debug, Clone, Default)]
#[allow(clippy::struct_excessive_bools)]
pub(in crate::tui) struct AccountsState {
    selected: Option<AccountId>,
    /// Last focused account ID, used to pick the next surviving neighbor after removal.
    last_account: Option<AccountId>,
    /// Implicit initial account ID pinned before the user moves or after refresh.
    pinned_selected: RefCell<Option<AccountId>>,
    /// Last rendered visible account order for neighbor selection after removal.
    last_order: RefCell<Vec<AccountId>>,
    /// Focused non-account action row in the list, if any.
    list_action: Option<ListAction>,
    /// Open Filters and sort sheet, holding pre-edit values for Esc restore.
    filters: Option<FiltersDraft>,
    /// The account whose detail is open.
    detail: Option<AccountId>,
    /// Active column inside Account Detail (`Left` tab/pane vs `Actions`).
    detail_column: DetailColumn,
    /// Focused item inside the left column of Account Detail (`0` = tab bar, `1+` = pane action).
    detail_left_cursor: usize,
    /// Focused action index inside `Account actions` (`0..7`).
    detail_actions_cursor: usize,
    /// Vertical scroll offset inside a detail tab pane (e.g., long Models catalog).
    subview_scroll: usize,
    /// Maximum scroll offset observed in the last rendered detail pane.
    last_subview_max_scroll: Cell<usize>,
    /// The progress of a probe covers the screen.
    progress: bool,
    /// Focused action row inside Probe progress (`0` = Back, `1` = Retry if failed).
    progress_cursor: usize,
    /// Vertical scroll offset inside Probe progress.
    progress_scroll: usize,
    sort: SortMode,
    filter: FilterMode,
    provider_filter: Option<ProviderKind>,
    detail_tab: DetailTab,
    quota_page: usize,
    show_models: bool,
    scope_index: usize,
    show_telemetry: bool,
    help: bool,
    help_scroll: usize,
    /// The open edit of the account in detail.
    edit: Option<edit::EditForm>,
    /// The open question about removing the account in detail.
    removal: Option<remove::RemoveForm>,
    /// The open form that adds an account.
    add: Option<add::AddForm>,
    /// The open checklist of logins to import.
    import: Option<import::ImportList>,
    /// Answer to the last choice.
    notice: Option<String>,
}

impl AccountsState {
    /// Sets whether the optional side-by-side telemetry panel is shown in detail view.
    pub(in crate::tui) fn set_show_telemetry(&mut self, enabled: bool) {
        self.show_telemetry = enabled;
    }

    /// Whether the side-by-side telemetry panel is enabled in detail view.
    pub(in crate::tui) const fn shows_telemetry_panel(&self) -> bool {
        self.show_telemetry
    }

    /// Whether Account detail is currently open.
    pub(in crate::tui) const fn in_detail(&self) -> bool {
        self.detail.is_some()
    }

    /// Currently active tab in Account detail.
    #[cfg(test)]
    pub(in crate::tui) const fn active_detail_tab(&self) -> DetailTab {
        self.detail_tab
    }

    /// Opens the list, or the detail of `account` when one is named.
    pub(in crate::tui) fn open(&mut self, account: Option<AccountId>) {
        self.progress = false;
        self.progress_cursor = 0;
        self.progress_scroll = 0;
        self.help = false;
        self.help_scroll = 0;
        self.filters = None;
        self.list_action = None;
        self.edit = None;
        self.removal = None;
        self.add = None;
        self.import = None;
        self.notice = None;
        if let Some(account) = account {
            self.open_detail(account);
        } else {
            self.detail = None;
            self.detail_column = DetailColumn::Left;
            self.detail_left_cursor = 0;
            self.detail_actions_cursor = 0;
            self.subview_scroll = 0;
            self.last_account = None;
            *self.pinned_selected.borrow_mut() = None;
        }
    }

    fn open_detail(&mut self, account: AccountId) {
        self.selected = Some(account.clone());
        self.last_account = Some(account.clone());
        *self.pinned_selected.borrow_mut() = Some(account.clone());
        self.list_action = None;
        self.detail = Some(account);
        self.detail_tab = DetailTab::Quota;
        self.detail_column = DetailColumn::Left;
        self.detail_left_cursor = 0;
        self.detail_actions_cursor = 0;
        self.subview_scroll = 0;
        self.quota_page = 0;
        self.show_models = false;
        self.scope_index = 0;
    }

    /// Shows the progress of a probe over the current screen.
    pub(in crate::tui) fn show_progress(&mut self) {
        self.progress = true;
        self.progress_cursor = 0;
        self.progress_scroll = 0;
        self.help = false;
        self.notice = None;
    }

    /// Replaces the answer to the last choice.
    pub(in crate::tui) fn set_notice(&mut self, notice: impl Into<String>) {
        self.notice = Some(notice.into());
    }

    /// Current status/validation notice, if any.
    #[cfg(test)]
    pub(in crate::tui) fn notice(&self) -> Option<&str> {
        self.notice.as_deref()
    }

    /// Whether a form, overlay, filter sheet, or probe screen currently owns digit keys.
    pub(in crate::tui) const fn captures_digits(&self) -> bool {
        self.has_open_form() || self.filters.is_some() || self.help || self.progress
    }

    /// Whether the active state captures text literals (text edit fields or typed purge prompt).
    pub(in crate::tui) fn is_text_edit(&self) -> bool {
        self.edit.is_some()
            || self.add.is_some()
            || self
                .removal
                .as_ref()
                .is_some_and(|form| form.typed.is_some())
    }

    /// Returns the active account ID for visit-stack identity and Menu origin tracking.
    pub(in crate::tui) fn selected_account_id(&self, data: AccountsData<'_>) -> Option<AccountId> {
        if let Some(id) = &self.detail {
            return data
                .accounts
                .iter()
                .find(|account| &account.id == id)
                .map(|account| account.id.clone());
        }
        let visible = self.visible(data);
        self.resolve_selected_account(&visible)
            .map(|account| account.id.clone())
    }

    /// Handles one key.
    pub(in crate::tui) fn handle_key(
        &mut self,
        code: KeyCode,
        modifiers: KeyModifiers,
        data: AccountsData<'_>,
    ) -> AccountsEffect {
        if modifiers.contains(KeyModifiers::CONTROL) {
            if code == KeyCode::Char('c') {
                return AccountsEffect::Quit;
            }
            if code == KeyCode::Char('g')
                && let Some(effect) = self.handle_form_key(code, modifiers)
            {
                return effect;
            }
            return AccountsEffect::None;
        }
        if let Some(effect) = self.handle_form_key(code, modifiers) {
            return effect;
        }
        if self.help {
            return self.handle_help_key(code);
        }
        if self.progress {
            return self.handle_progress_key(code, data);
        }
        if self.filters.is_some() {
            return self.handle_filters_key(code, data);
        }
        if code == KeyCode::Char('q') {
            return AccountsEffect::Quit;
        }
        if self.detail.is_some() {
            return self.handle_open_detail_key(code, modifiers, data);
        }
        self.handle_list_key(code, data)
    }

    fn handle_help_key(&mut self, code: KeyCode) -> AccountsEffect {
        match code {
            KeyCode::Esc | KeyCode::Char('q' | '?') => {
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
                self.help_scroll = self.help_scroll.saturating_add(HELP_PAGE_STEP);
            }
            KeyCode::PageUp => {
                self.help_scroll = self.help_scroll.saturating_sub(HELP_PAGE_STEP);
            }
            KeyCode::Home => self.help_scroll = 0,
            _ => {}
        }
        AccountsEffect::None
    }
}
