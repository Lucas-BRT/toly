//! The accounts screens: the list, one account in detail and the progress of a probe.
mod modes;

mod add;

mod add_view;

mod detail;

mod edit;

pub(in crate::tui) mod import;

mod list;

mod progress;

mod remove;

#[cfg(test)]
mod tests;

mod view;

use crate::tui::quota::account_state;
use chrono::{DateTime, Utc};
use crossterm::event::{KeyCode, KeyModifiers};
use std::cell::Cell;
use toly_core::{AccountConfig, AccountId, AccountStatus, ModelBucket, ProviderKind, StatusLookup};

pub(crate) use add::AddPreview;
pub(in crate::tui) use add::Addition;
pub(in crate::tui) use detail::DetailTab;
pub(in crate::tui) use edit::AccountChange;
pub(in crate::tui) use modes::{AccountState, FilterMode, SortMode};
pub(crate) use remove::FolderSize;
pub(in crate::tui) use remove::Removal;
pub(in crate::tui) use view::AccountsFrame;

/// Most quota or model lines shown at once in the detail of an account.
pub(in crate::tui) const QUOTA_PAGE_SIZE: usize = 5;

/// What a key on these screens asks the event loop to do.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::tui) enum AccountsEffect {
    None,
    /// Return to the home.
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
    /// Load local telemetry for one account's optional side panel.
    LoadTelemetry(AccountId),
    /// Open the full telemetry observer focused on `AccountId`.
    OpenTelemetry(AccountId),
}

/// The accounts and what is known about them at one instant.
#[derive(Debug, Clone, Copy)]
pub(in crate::tui) struct AccountsData<'a> {
    pub(in crate::tui) accounts: &'a [AccountConfig],
    pub(in crate::tui) statuses: &'a [AccountStatus],
    pub(in crate::tui) now: DateTime<Utc>,
}

impl<'a> AccountsData<'a> {
    fn status(&self, account: &AccountConfig) -> Option<&'a AccountStatus> {
        self.statuses.status_for(&account.id)
    }

    fn state_of(&self, account: &AccountConfig) -> AccountState {
        account_state(
            account,
            self.status(account),
            &ModelBucket::default_bucket(),
            self.now,
        )
    }
}

/// What the user has chosen on the accounts screens. The selection follows an account,
/// not a row, so that a probe that reorders the list does not move it elsewhere.
#[derive(Debug, Clone, Default)]
#[allow(clippy::struct_excessive_bools)]
pub(in crate::tui) struct AccountsState {
    selected: Option<AccountId>,
    /// The account whose detail is open.
    detail: Option<AccountId>,
    /// The progress of a probe covers the screen.
    progress: bool,
    sort: SortMode,
    filter: FilterMode,
    provider_filter: Option<ProviderKind>,
    detail_tab: DetailTab,
    quota_page: usize,
    /// The last page of the quota as last drawn, which depends on the rows left for it.
    last_quota_page: Cell<usize>,
    show_models: bool,
    scope_index: usize,
    show_telemetry: bool,
    help: bool,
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

    /// Opens the list, or the detail of `account` when one is named.
    pub(in crate::tui) fn open(&mut self, account: Option<AccountId>) {
        self.progress = false;
        self.help = false;
        self.edit = None;
        self.removal = None;
        self.add = None;
        self.import = None;
        self.notice = None;
        if let Some(account) = account {
            self.open_detail(account);
        } else {
            self.detail = None;
        }
    }

    fn open_detail(&mut self, account: AccountId) {
        self.selected = Some(account.clone());
        self.detail = Some(account);
        self.detail_tab = DetailTab::Quota;
        self.quota_page = 0;
        self.show_models = false;
        self.scope_index = 0;
    }

    /// Shows the progress of a probe over the current screen.
    pub(in crate::tui) fn show_progress(&mut self) {
        self.progress = true;
        self.notice = None;
    }

    /// Replaces the answer to the last choice.
    pub(in crate::tui) fn set_notice(&mut self, notice: impl Into<String>) {
        self.notice = Some(notice.into());
    }

    /// Whether a form, overlay, or probe screen currently owns digit keys.
    pub(in crate::tui) const fn captures_digits(&self) -> bool {
        self.edit.is_some()
            || self.add.is_some()
            || self.import.is_some()
            || self.removal.is_some()
            || self.help
            || self.progress
    }

    /// Handles one key.
    pub(in crate::tui) fn handle_key(
        &mut self,
        code: KeyCode,
        modifiers: KeyModifiers,
        data: AccountsData<'_>,
    ) -> AccountsEffect {
        if modifiers.contains(KeyModifiers::CONTROL) {
            return if code == KeyCode::Char('c') {
                AccountsEffect::Quit
            } else {
                AccountsEffect::None
            };
        }
        if self.edit.is_some() {
            return self.handle_edit_key(code);
        }
        if self.import.is_some() {
            return self.handle_import_key(code);
        }
        if self.add.is_some() {
            return self.handle_add_key(code);
        }
        if self.removal.is_some() {
            return self.handle_removal_key(code);
        }
        let closes = matches!(code, KeyCode::Char('q') | KeyCode::Esc);
        if self.help {
            self.help = !(closes || code == KeyCode::Char('?'));
            return AccountsEffect::None;
        }
        if self.progress {
            // The probe goes on behind the screen that is returned to.
            self.progress = !closes;
            return AccountsEffect::None;
        }
        if code == KeyCode::Char('q') {
            return AccountsEffect::Quit;
        }
        let current = self.current(data);
        if self.detail.is_some() {
            return self.handle_open_detail_key(code, current, data);
        }
        match code {
            KeyCode::Down | KeyCode::Char('j') => self.step(true, data),
            KeyCode::Up | KeyCode::Char('k') => self.step(false, data),
            KeyCode::Char('?') => self.help = true,
            KeyCode::Char('r') => return AccountsEffect::Probe,
            KeyCode::Char('l') => {
                if let Some(account) = current {
                    return AccountsEffect::Login(account.id.clone());
                }
            }
            KeyCode::Esc | KeyCode::Left | KeyCode::Char('h') => {
                self.notice = None;
                return AccountsEffect::Back;
            }
            KeyCode::Right | KeyCode::Enter => {
                if let Some(account) = current {
                    self.notice = None;
                    self.open_detail(account.id.clone());
                }
            }
            _ => return self.handle_list_key(code, current, data),
        }
        AccountsEffect::None
    }

    fn handle_open_detail_key(
        &mut self,
        code: KeyCode,
        current: Option<&AccountConfig>,
        data: AccountsData<'_>,
    ) -> AccountsEffect {
        match code {
            KeyCode::Down | KeyCode::Char('j') => self.step(true, data),
            KeyCode::Up | KeyCode::Char('k') => self.step(false, data),
            KeyCode::Char('?') => self.help = true,
            KeyCode::Char('r') => return AccountsEffect::Probe,
            KeyCode::Char('l') => {
                if let Some(account) = current {
                    return AccountsEffect::Login(account.id.clone());
                }
            }
            KeyCode::Esc => {
                self.notice = None;
                self.detail = None;
            }
            KeyCode::Left | KeyCode::Char('h') => {
                self.notice = None;
                if self.detail_tab == DetailTab::Quota {
                    self.detail = None;
                } else {
                    self.detail_tab = self.detail_tab.step(false);
                }
            }
            KeyCode::Right | KeyCode::Tab => return self.step_detail_tab(true, current),
            KeyCode::BackTab => return self.step_detail_tab(false, current),
            KeyCode::Enter => {
                if let Some(account) = current {
                    return if account.enabled {
                        AccountsEffect::Run(account.id.clone())
                    } else {
                        self.notice = Some("Enable the account before running on it.".to_owned());
                        AccountsEffect::None
                    };
                }
            }
            KeyCode::Char('e') => {
                if let Some(account) = current {
                    self.start_edit(account);
                }
            }
            KeyCode::Char('d' | ' ') => {
                if let Some(account) = current {
                    return Self::toggle(account);
                }
            }
            KeyCode::Char('x') => {
                if let Some(account) = current {
                    self.notice = None;
                    self.removal = Some(remove::RemoveForm::new(account.id.clone()));
                    return AccountsEffect::MeasureProfile(account.id.clone());
                }
            }
            KeyCode::Char('t') => {
                self.detail_tab = if self.detail_tab == DetailTab::Stats {
                    DetailTab::Quota
                } else {
                    DetailTab::Stats
                };
                self.show_telemetry = self.detail_tab == DetailTab::Stats;
                if self.detail_tab == DetailTab::Stats
                    && let Some(account) = current
                {
                    return AccountsEffect::LoadTelemetry(account.id.clone());
                }
            }
            KeyCode::Char('T') => {
                if let Some(account) = current {
                    return AccountsEffect::OpenTelemetry(account.id.clone());
                }
            }
            _ => self.handle_detail_key(code),
        }
        AccountsEffect::None
    }

    fn step_detail_tab(
        &mut self,
        forward: bool,
        current: Option<&AccountConfig>,
    ) -> AccountsEffect {
        self.detail_tab = self.detail_tab.step(forward);
        if matches!(self.detail_tab, DetailTab::Sessions | DetailTab::Stats)
            && let Some(account) = current
        {
            return AccountsEffect::LoadTelemetry(account.id.clone());
        }
        AccountsEffect::None
    }

    fn handle_list_key(
        &mut self,
        code: KeyCode,
        current: Option<&AccountConfig>,
        data: AccountsData<'_>,
    ) -> AccountsEffect {
        match code {
            KeyCode::Char(' ') => {
                if let Some(account) = current {
                    return Self::toggle(account);
                }
            }
            KeyCode::Home => self.select_row(0, data),
            KeyCode::End => {
                let last = self.visible(data).len().saturating_sub(1);
                self.select_row(last, data);
            }
            KeyCode::Char('s') => self.sort = self.sort.next(),
            KeyCode::Char('f') => {
                self.filter = self.filter.next();
                self.selected = None;
            }
            KeyCode::Char('p') => self.next_provider(data.accounts),
            KeyCode::Char('a') => return self.start_add(),
            KeyCode::Char('i') => return self.start_import(),
            _ => {}
        }
        AccountsEffect::None
    }
}
