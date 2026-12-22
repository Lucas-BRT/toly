//! Editing the name, label and priority of the account in detail.

use crate::tui::accounts::AccountsEffect;
use crate::tui::accounts::AccountsState;
use crossterm::event::{KeyCode, KeyModifiers};
use toly_core::{AccountConfig, AccountId, AccountLabel, Priority};

/// Digits of the highest priority.
const PRIORITY_DIGITS: usize = 3;

/// The field or action row focused in Edit.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(super) enum Field {
    #[default]
    Name,
    Label,
    Priority,
    Save,
    Cancel,
}

impl Field {
    const fn next(self) -> Self {
        match self {
            Self::Name => Self::Label,
            Self::Label => Self::Priority,
            Self::Priority => Self::Save,
            Self::Save => Self::Cancel,
            Self::Cancel => Self::Name,
        }
    }

    const fn prev(self) -> Self {
        match self {
            Self::Name => Self::Cancel,
            Self::Label => Self::Name,
            Self::Priority => Self::Label,
            Self::Save => Self::Priority,
            Self::Cancel => Self::Save,
        }
    }

    pub(super) const fn verb(self) -> &'static str {
        match self {
            Self::Cancel => "Cancel",
            Self::Name | Self::Label | Self::Priority | Self::Save => "Save",
        }
    }
}

/// The new values of an account. `None` leaves a value as it is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::tui) struct AccountChange {
    pub(in crate::tui) account: AccountId,
    pub(in crate::tui) new_id: Option<AccountId>,
    pub(in crate::tui) label: Option<AccountLabel>,
    pub(in crate::tui) priority: Option<Priority>,
}

/// What a key did to the form.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum Edited {
    Open,
    /// The form stays open; the text says why it cannot be saved.
    Refused(String),
    Cancelled,
    Saved(AccountChange),
}

/// The three fields as they are being typed.
#[derive(Debug, Clone)]
pub(super) struct EditForm {
    account: AccountId,
    pub(super) name: String,
    pub(super) label: String,
    pub(super) priority: String,
    pub(super) field: Field,
    /// The values the form opened with, so that only changes are saved.
    opened: (String, Priority),
}

impl EditForm {
    pub(super) fn new(account: &AccountConfig) -> Self {
        Self {
            account: account.id.clone(),
            name: account.id.to_string(),
            label: account.label.to_string(),
            priority: account.priority.to_string(),
            field: Field::default(),
            opened: (account.label.to_string(), account.priority),
        }
    }

    pub(super) fn handle_key(&mut self, code: KeyCode, modifiers: KeyModifiers) -> Edited {
        if modifiers.contains(KeyModifiers::CONTROL) {
            return if code == KeyCode::Char('g') {
                self.save()
            } else {
                Edited::Open
            };
        }
        match code {
            KeyCode::Esc => return Edited::Cancelled,
            KeyCode::Enter => {
                if self.field == Field::Cancel {
                    return Edited::Cancelled;
                }
                return self.save();
            }
            KeyCode::Tab | KeyCode::Down => self.field = self.field.next(),
            KeyCode::BackTab | KeyCode::Up => self.field = self.field.prev(),
            KeyCode::Backspace => {
                if let Some(text) = self.typed() {
                    text.pop();
                }
            }
            KeyCode::Char(typed) => match self.field {
                Field::Name => self.name.push(typed),
                Field::Label => self.label.push(typed),
                Field::Priority => {
                    if typed.is_ascii_digit() && self.priority.len() < PRIORITY_DIGITS {
                        self.priority.push(typed);
                    }
                }
                Field::Save | Field::Cancel => {}
            },
            _ => {}
        }
        Edited::Open
    }

    fn typed(&mut self) -> Option<&mut String> {
        match self.field {
            Field::Name => Some(&mut self.name),
            Field::Label => Some(&mut self.label),
            Field::Priority => Some(&mut self.priority),
            Field::Save | Field::Cancel => None,
        }
    }

    fn save(&self) -> Edited {
        let parsed_id: AccountId = match self.name.trim().parse() {
            Ok(id) => id,
            Err(error) => return Edited::Refused(format!("The name cannot be used: {error}")),
        };
        let Ok(priority) = self.priority.parse::<Priority>() else {
            return Edited::Refused("The priority is a number from 0 to 255.".to_owned());
        };
        let (label, opened_priority) = &self.opened;
        let Ok(typed) = self.label.parse::<AccountLabel>() else {
            return Edited::Refused("A label cannot have control characters.".to_owned());
        };
        let change = AccountChange {
            account: self.account.clone(),
            new_id: (parsed_id != self.account).then_some(parsed_id),
            label: (self.label != *label).then_some(typed),
            priority: (priority != *opened_priority).then_some(priority),
        };
        if change.new_id.is_none() && change.label.is_none() && change.priority.is_none() {
            return Edited::Cancelled;
        }
        Edited::Saved(change)
    }
}

impl AccountsState {
    pub(in crate::tui::accounts) fn start_edit(&mut self, account: &AccountConfig) {
        self.notice = None;
        self.edit = Some(EditForm::new(account));
    }

    /// Keeps selection and open detail on an account after its identifier changed.
    pub(in crate::tui) fn renamed(&mut self, old_id: &AccountId, new_id: &AccountId) {
        if self.selected.as_ref() == Some(old_id) {
            self.selected = Some(new_id.clone());
        }
        if self.detail.as_ref() == Some(old_id) {
            self.detail = Some(new_id.clone());
        }
    }

    /// Closes the open edit form after persistence succeeds and updates selection on rename.
    pub(in crate::tui) fn edited(&mut self, old_id: &AccountId, new_id: Option<&AccountId>) {
        self.edit = None;
        self.notice = None;
        if let Some(new_id) = new_id {
            self.renamed(old_id, new_id);
        }
    }

    /// A key typed into the open form, which every key is while it is open.
    pub(in crate::tui::accounts) fn handle_edit_key(
        &mut self,
        code: KeyCode,
        modifiers: KeyModifiers,
    ) -> AccountsEffect {
        let Some(form) = &mut self.edit else {
            return AccountsEffect::None;
        };
        let effect = match form.handle_key(code, modifiers) {
            Edited::Open => return AccountsEffect::None,
            Edited::Refused(why) => {
                self.notice = Some(why);
                return AccountsEffect::None;
            }
            Edited::Cancelled => AccountsEffect::None,
            // Keep the edit form open until the host saves (live-session refusal keeps draft).
            Edited::Saved(change) => return AccountsEffect::Edit(change),
        };
        self.edit = None;
        self.notice = None;
        effect
    }
}
