//! The routing screen: live per-provider selection queues, project/global policy selectors,
//! and inline fallback chains.

mod editor;
#[cfg(test)]
mod tests;
mod view;

use crate::tui::view::{SELECTION_POLICIES, is_ctrl_c, policy_description, stepped};
use crossterm::event::{KeyCode, KeyModifiers};
use toly_core::{AccountId, ChainName, ProviderKind, SelectionPolicy};

pub(super) use view::RoutingFrame;

/// The preferred account of one provider in the project.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Preference {
    pub(crate) provider: ProviderKind,
    pub(crate) current: Option<AccountId>,
    /// The accounts of the provider.
    pub(crate) choices: Vec<AccountId>,
}

/// One account inside a provider's live selection queue.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct QueueEntry {
    pub(crate) id: AccountId,
    /// Compact quota or unavailability badge (e.g. `45%`, `ready`, `0% ✗`, `login needed ✗`).
    pub(crate) status: String,
    pub(crate) available: bool,
    pub(crate) preferred: bool,
}

/// Live selection queue for one provider under the active policy.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ProviderQueue {
    pub(crate) provider: ProviderKind,
    pub(crate) entries: Vec<QueueEntry>,
}

/// A chain a run can be given.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ChainSummary {
    pub(crate) name: ChainName,
    /// toly has it without configuration; its order is the one of now.
    pub(crate) built_in: bool,
    pub(crate) targets: Vec<String>,
}

/// The routing settings as they stand.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct RoutingView {
    /// Where the interface was opened.
    pub(crate) directory: String,
    /// The project file that applies, or the one the first change would create.
    pub(crate) file: String,
    pub(crate) file_exists: bool,
    pub(crate) project_policy: Option<SelectionPolicy>,
    pub(crate) project_chain: Option<ChainName>,
    pub(crate) preferences: Vec<Preference>,
    /// Live per-provider selection queues computed from the active policy and statuses.
    pub(crate) queues: Vec<ProviderQueue>,
    pub(crate) global_policy: SelectionPolicy,
    pub(crate) chains: Vec<ChainSummary>,
    /// The targets a chain of the user can be given.
    pub(crate) known_targets: Vec<String>,
}

/// One routing setting to save. `None` takes a project setting out of its file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum RoutingChange {
    ProjectPolicy(Option<SelectionPolicy>),
    ProjectChain(Option<ChainName>),
    Preferred(ProviderKind, Option<AccountId>),
    GlobalPolicy(SelectionPolicy),
    /// Writes a chain of the user; `new` refuses to replace one.
    SaveChain {
        name: ChainName,
        targets: Vec<String>,
        new: bool,
    },
    DeleteChain(ChainName),
}

impl RoutingChange {
    /// Confirmation message naming whether this edit wrote `.toly.toml` or global `config.toml`.
    pub(super) fn saved_notice(&self) -> String {
        match self {
            Self::ProjectPolicy(_) | Self::ProjectChain(_) | Self::Preferred(_, _) => {
                "Saved to project .toly.toml.".to_owned()
            }
            Self::GlobalPolicy(_) => "Saved to global config.toml.".to_owned(),
            Self::SaveChain { name, .. } => {
                format!("Saved global chain '{name}' to config.toml.")
            }
            Self::DeleteChain(name) => {
                format!("Deleted global chain '{name}' from config.toml.")
            }
        }
    }
}

/// One navigable row on the unified routing screen.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum RoutingRow {
    ProjectPolicy,
    ProjectChain,
    /// Per-provider preference at index in `preferences` (only listed when configured).
    Preferred(usize),
    /// Row to add a per-provider project preference.
    AddPreference,
    GlobalPolicy,
    /// Fallback chain row at index in `chains`.
    Chain(usize),
}

impl RoutingRow {
    pub(super) const fn is_global(self) -> bool {
        matches!(self, Self::GlobalPolicy | Self::Chain(_))
    }

    pub(super) const fn is_selector(self) -> bool {
        matches!(
            self,
            Self::ProjectPolicy | Self::ProjectChain | Self::GlobalPolicy | Self::Preferred(_)
        )
    }
}

impl RoutingView {
    pub(super) fn rows(&self) -> Vec<RoutingRow> {
        let mut rows = vec![RoutingRow::ProjectPolicy, RoutingRow::ProjectChain];
        for (idx, pref) in self.preferences.iter().enumerate() {
            if pref.current.is_some() {
                rows.push(RoutingRow::Preferred(idx));
            }
        }
        rows.push(RoutingRow::AddPreference);
        rows.push(RoutingRow::GlobalPolicy);
        rows.extend((0..self.chains.len()).map(RoutingRow::Chain));
        rows
    }

    /// Choices for a selector row, returning `(short_labels_with_changes, current_idx)`.
    pub(super) fn choices(&self, row: RoutingRow) -> (Vec<(String, RoutingChange)>, usize) {
        let mut choices = Vec::new();
        let mut current = 0;
        let mut offer = |label: String, change: RoutingChange, in_force: bool| {
            if in_force {
                current = choices.len();
            }
            choices.push((label, change));
        };
        match row {
            RoutingRow::ProjectPolicy => {
                offer(
                    format!("inherit ({})", self.global_policy),
                    RoutingChange::ProjectPolicy(None),
                    self.project_policy.is_none(),
                );
                for policy in SELECTION_POLICIES {
                    offer(
                        policy.to_string(),
                        RoutingChange::ProjectPolicy(Some(policy)),
                        self.project_policy == Some(policy),
                    );
                }
            }
            RoutingRow::ProjectChain => {
                offer(
                    "none".to_owned(),
                    RoutingChange::ProjectChain(None),
                    self.project_chain.is_none(),
                );
                for chain in &self.chains {
                    offer(
                        chain.name.to_string(),
                        RoutingChange::ProjectChain(Some(chain.name.clone())),
                        self.project_chain.as_ref() == Some(&chain.name),
                    );
                }
            }
            RoutingRow::Preferred(at) => {
                if let Some(preference) = self.preferences.get(at) {
                    let provider = preference.provider;
                    offer(
                        "none".to_owned(),
                        RoutingChange::Preferred(provider, None),
                        preference.current.is_none(),
                    );
                    for id in &preference.choices {
                        offer(
                            id.to_string(),
                            RoutingChange::Preferred(provider, Some(id.clone())),
                            preference.current.as_ref() == Some(id),
                        );
                    }
                }
            }
            RoutingRow::GlobalPolicy => {
                for policy in SELECTION_POLICIES {
                    offer(
                        format!("{policy} — {}", policy_description(policy)),
                        RoutingChange::GlobalPolicy(policy),
                        self.global_policy == policy,
                    );
                }
            }
            RoutingRow::Chain(_) | RoutingRow::AddPreference => {}
        }
        (choices, current)
    }
}

/// Active lock-to-edit state for an inline `‹ value ›` selector.
#[derive(Debug, Clone)]
pub(super) struct LockedRoutingSelector {
    pub(super) row: RoutingRow,
    pub(super) choices: Vec<(String, RoutingChange)>,
    /// Index in force before locking; restored on `Esc`.
    pub(super) current: usize,
    pub(super) cursor: usize,
}

/// What a key on this screen asks the event loop to do.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum RoutingEffect {
    None,
    /// Return to the previous screen / Home.
    Back,
    Quit,
    Save(RoutingChange),
}

/// Two-step chooser for `+ Add preference`: first pick agent, then pick account.
#[derive(Debug, Clone)]
pub(super) struct AddPreferencePicker {
    pub(super) providers: Vec<(ProviderKind, Vec<AccountId>)>,
    pub(super) provider_cursor: usize,
    pub(super) chosen_provider: Option<usize>,
    pub(super) account_cursor: usize,
}

/// Interactive state of the routing screen.
#[derive(Debug, Clone, Default)]
pub(super) struct RoutingState {
    view: Option<RoutingView>,
    cursor: usize,
    locked: Option<LockedRoutingSelector>,
    adding_preference: Option<AddPreferencePicker>,
    editor: Option<editor::ChainEditor>,
    /// The chain asked to be deleted, and whether the cursor is on confirming deletion.
    deletion: Option<(ChainName, bool)>,
    help: bool,
    help_scroll: usize,
    notice: Option<String>,
}

impl RoutingState {
    /// Starts the screen over, before its settings are read.
    pub(super) fn open(&mut self) {
        *self = Self::default();
    }

    pub(in crate::tui) const fn captures_digits(&self) -> bool {
        self.locked.is_some()
            || self.adding_preference.is_some()
            || self.editor.is_some()
            || self.deletion.is_some()
            || self.help
    }

    /// Footer action verb for the currently focused row.
    pub(in crate::tui) fn selected_action(&self) -> &'static str {
        let Some(view) = &self.view else {
            return "Change";
        };
        match view.rows().get(self.cursor).copied() {
            Some(RoutingRow::AddPreference) => "Add",
            Some(RoutingRow::Chain(idx)) => {
                if view.chains.get(idx).is_some_and(|c| c.built_in) {
                    "View"
                } else {
                    "Edit"
                }
            }
            _ => "Change",
        }
    }

    /// Shows the settings as read, keeping the selection valid.
    pub(super) fn show(&mut self, view: RoutingView) {
        let count = view.rows().len();
        self.cursor = self.cursor.min(count.saturating_sub(1));
        self.view = Some(view);
    }

    /// Closes what `change` was saved from.
    pub(super) fn saved(&mut self, change: &RoutingChange) {
        match change {
            RoutingChange::SaveChain { .. } => self.editor = None,
            RoutingChange::DeleteChain(_) => self.deletion = None,
            _ => {}
        }
    }

    /// Selects the chain called `name`, if it is listed.
    pub(super) fn select_chain(&mut self, name: &ChainName) {
        let Some(view) = &self.view else {
            return;
        };
        if let Some(chain_idx) = view.chains.iter().position(|chain| chain.name == *name)
            && let Some(row_idx) = view
                .rows()
                .iter()
                .position(|r| *r == RoutingRow::Chain(chain_idx))
        {
            self.cursor = row_idx;
        }
    }

    /// Replaces the answer to the last choice.
    pub(super) fn set_notice(&mut self, notice: impl Into<String>) {
        self.notice = Some(notice.into());
    }

    fn handle_locked_key(&mut self, code: KeyCode) -> RoutingEffect {
        let Some(locked) = &mut self.locked else {
            return RoutingEffect::None;
        };
        let count = locked.choices.len();
        match code {
            KeyCode::Home => locked.cursor = 0,
            KeyCode::End => locked.cursor = count.saturating_sub(1),
            KeyCode::Right | KeyCode::Down | KeyCode::Char('l' | 'j') => {
                locked.cursor = stepped(locked.cursor, count, true);
            }
            KeyCode::Left | KeyCode::Up | KeyCode::Char('h' | 'k') => {
                locked.cursor = stepped(locked.cursor, count, false);
            }
            KeyCode::Esc | KeyCode::Char('q') => self.locked = None,
            KeyCode::Enter | KeyCode::Char(' ') => {
                let picked = (locked.cursor != locked.current)
                    .then(|| locked.choices.get(locked.cursor))
                    .flatten()
                    .map(|(_, change)| change.clone());
                self.locked = None;
                if let Some(change) = picked {
                    return RoutingEffect::Save(change);
                }
            }
            _ => {}
        }
        RoutingEffect::None
    }

    fn handle_editor_key(&mut self, code: KeyCode, modifiers: KeyModifiers) -> RoutingEffect {
        let Some(open) = &mut self.editor else {
            return RoutingEffect::None;
        };
        self.notice = None;
        match open.handle_key(code, modifiers) {
            editor::Edited::Open => {}
            editor::Edited::Refused(why) => self.notice = Some(why.to_owned()),
            editor::Edited::Discarded => self.editor = None,
            editor::Edited::Save { name, targets, new } => {
                return RoutingEffect::Save(RoutingChange::SaveChain { name, targets, new });
            }
        }
        RoutingEffect::None
    }

    fn handle_deletion_key(&mut self, code: KeyCode) -> RoutingEffect {
        let Some((name, delete)) = &mut self.deletion else {
            return RoutingEffect::None;
        };
        match code {
            KeyCode::Down
            | KeyCode::Up
            | KeyCode::Left
            | KeyCode::Right
            | KeyCode::Tab
            | KeyCode::BackTab
            | KeyCode::Char('j' | 'k' | 'h' | 'l') => *delete = !*delete,
            KeyCode::Enter if *delete => {
                return RoutingEffect::Save(RoutingChange::DeleteChain(name.clone()));
            }
            KeyCode::Enter | KeyCode::Esc | KeyCode::Char('q') => self.deletion = None,
            _ => {}
        }
        RoutingEffect::None
    }

    fn open_new_chain(&mut self) {
        let Some(view) = &self.view else {
            return;
        };
        self.notice = None;
        let taken = view.chains.iter().map(|chain| chain.name.clone()).collect();
        self.editor = Some(editor::ChainEditor::create(
            view.known_targets.clone(),
            taken,
        ));
    }

    fn activate_selected(&mut self) {
        let Some(view) = &self.view else {
            return;
        };
        let Some(row) = view.rows().get(self.cursor).copied() else {
            return;
        };
        if row.is_selector() {
            let (choices, current) = view.choices(row);
            if !choices.is_empty() {
                self.notice = None;
                self.locked = Some(LockedRoutingSelector {
                    row,
                    choices,
                    current,
                    cursor: current,
                });
            }
            return;
        }
        match row {
            RoutingRow::Chain(idx) => {
                if let Some(chain) = view.chains.get(idx) {
                    if chain.built_in {
                        self.notice = Some(
                            "A built-in chain cannot be changed. Press n for your own.".to_owned(),
                        );
                    } else {
                        self.notice = None;
                        self.editor = Some(editor::ChainEditor::of(
                            chain.name.to_string(),
                            chain.targets.clone(),
                            view.known_targets.clone(),
                        ));
                    }
                }
            }
            RoutingRow::AddPreference => self.open_add_preference(),
            _ => {}
        }
    }

    fn open_add_preference(&mut self) {
        let Some(view) = &self.view else {
            return;
        };
        let mut providers: Vec<(ProviderKind, Vec<AccountId>)> = view
            .preferences
            .iter()
            .filter(|pref| pref.current.is_none() && !pref.choices.is_empty())
            .map(|pref| (pref.provider, pref.choices.clone()))
            .collect();
        if providers.is_empty() {
            providers = view
                .preferences
                .iter()
                .filter(|pref| !pref.choices.is_empty())
                .map(|pref| (pref.provider, pref.choices.clone()))
                .collect();
        }
        if providers.is_empty() {
            self.notice = Some("No accounts configured yet.".to_owned());
            return;
        }
        self.notice = None;
        self.adding_preference = Some(AddPreferencePicker {
            providers,
            provider_cursor: 0,
            chosen_provider: None,
            account_cursor: 0,
        });
    }

    fn handle_add_preference_key(&mut self, code: KeyCode) -> RoutingEffect {
        let Some(picker) = &mut self.adding_preference else {
            return RoutingEffect::None;
        };
        if matches!(code, KeyCode::Esc | KeyCode::Char('q')) {
            if picker.chosen_provider.is_some() {
                picker.chosen_provider = None;
                picker.account_cursor = 0;
            } else {
                self.adding_preference = None;
            }
            return RoutingEffect::None;
        }
        if let Some(provider_idx) = picker.chosen_provider {
            let count = picker
                .providers
                .get(provider_idx)
                .map_or(0, |(_, accounts)| accounts.len());
            match code {
                KeyCode::Down | KeyCode::Char('j') => {
                    picker.account_cursor = stepped(picker.account_cursor, count, true);
                }
                KeyCode::Up | KeyCode::Char('k') => {
                    picker.account_cursor = stepped(picker.account_cursor, count, false);
                }
                KeyCode::Enter | KeyCode::Char(' ') => {
                    if let Some((provider, accounts)) = picker.providers.get(provider_idx)
                        && let Some(id) = accounts.get(picker.account_cursor).cloned()
                    {
                        let provider = *provider;
                        self.adding_preference = None;
                        return RoutingEffect::Save(RoutingChange::Preferred(provider, Some(id)));
                    }
                }
                _ => {}
            }
        } else {
            let count = picker.providers.len();
            match code {
                KeyCode::Down | KeyCode::Char('j') => {
                    picker.provider_cursor = stepped(picker.provider_cursor, count, true);
                }
                KeyCode::Up | KeyCode::Char('k') => {
                    picker.provider_cursor = stepped(picker.provider_cursor, count, false);
                }
                KeyCode::Enter | KeyCode::Char(' ') | KeyCode::Right => {
                    picker.chosen_provider = Some(picker.provider_cursor);
                    picker.account_cursor = 0;
                }
                _ => {}
            }
        }
        RoutingEffect::None
    }

    fn delete_selected_chain(&mut self) {
        let Some(view) = &self.view else {
            return;
        };
        let Some(RoutingRow::Chain(idx)) = view.rows().get(self.cursor).copied() else {
            return;
        };
        let Some(chain) = view.chains.get(idx) else {
            return;
        };
        if chain.built_in {
            self.notice =
                Some("A built-in chain cannot be changed. Press n for your own.".to_owned());
        } else {
            self.notice = None;
            self.deletion = Some((chain.name.clone(), false));
        }
    }

    /// Handles one key following the unified navigation & lock-to-edit rules.
    pub(super) fn handle_key(&mut self, code: KeyCode, modifiers: KeyModifiers) -> RoutingEffect {
        if is_ctrl_c(code, modifiers) {
            return RoutingEffect::Quit;
        }
        // Every key is text while a chain name is typed, `q` and `?` included.
        if self.editor.is_some() {
            return self.handle_editor_key(code, modifiers);
        }
        if modifiers.contains(KeyModifiers::CONTROL) {
            return RoutingEffect::None;
        }
        if self.deletion.is_some() {
            return self.handle_deletion_key(code);
        }
        if self.adding_preference.is_some() {
            return self.handle_add_preference_key(code);
        }
        let closes = matches!(code, KeyCode::Char('q') | KeyCode::Esc);
        if self.help {
            if closes || code == KeyCode::Char('?') {
                self.help = false;
            } else {
                match code {
                    KeyCode::Down | KeyCode::Char('j') => {
                        self.help_scroll = self.help_scroll.saturating_add(1);
                    }
                    KeyCode::Up | KeyCode::Char('k') => {
                        self.help_scroll = self.help_scroll.saturating_sub(1);
                    }
                    KeyCode::Home => self.help_scroll = 0,
                    _ => {}
                }
            }
            return RoutingEffect::None;
        }
        if self.locked.is_some() {
            return self.handle_locked_key(code);
        }
        if closes || matches!(code, KeyCode::Left | KeyCode::Char('h')) {
            return RoutingEffect::Back;
        }
        match code {
            KeyCode::Char('?') => {
                self.help_scroll = 0;
                self.help = true;
            }
            KeyCode::Home => self.cursor = 0,
            KeyCode::End => {
                if let Some(view) = &self.view {
                    self.cursor = view.rows().len().saturating_sub(1);
                }
            }
            KeyCode::Down | KeyCode::Char('j') | KeyCode::Tab => self.step(true),
            KeyCode::Up | KeyCode::Char('k') | KeyCode::BackTab => self.step(false),
            KeyCode::Enter | KeyCode::Char(' ') => self.activate_selected(),
            KeyCode::Char('n') => self.open_new_chain(),
            KeyCode::Char('d' | 'x') => self.delete_selected_chain(),
            _ => {}
        }
        RoutingEffect::None
    }

    fn step(&mut self, forward: bool) {
        let Some(view) = &self.view else {
            return;
        };
        self.cursor = stepped(self.cursor, view.rows().len(), forward);
    }
}
