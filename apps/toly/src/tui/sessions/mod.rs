//! The sessions screen: list and resume saved or active sessions across providers.

#[cfg(test)]
mod tests;
mod view;

use crate::ops::sessions::{
    DEFAULT_SESSION_LIMIT, ListedSession, SessionFilter, SessionScanReport, resume_request_for,
};
use crate::run::routing::RunRequest;
use crate::tui::view::{TextInput, TextKeyOutcome, is_ctrl_c};
use chrono::{DateTime, Utc};
use crossterm::event::{KeyCode, KeyModifiers};
use std::cell::Cell;
use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::time::Instant;
use toly_core::{AccountId, ProviderKind};

pub(in crate::tui) use view::SessionsFrame;

/// Additional sessions per account loaded when pressing `m`.
pub(super) const LOAD_MORE_STEP: usize = DEFAULT_SESSION_LIMIT;
/// Upper bound on sessions loaded per account from the interactive screen.
pub(super) const MAX_SESSION_LIMIT: usize = 200;
/// Number of rows stepped by `PgUp` / `PgDn`.
const PAGE_STEP: usize = 12;
/// Default viewport height assumed before the first frame draw.
const DEFAULT_VIEWPORT_HEIGHT: u16 = 24;

/// What a key on the sessions screen asks the event loop to do.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::tui) enum SessionsEffect {
    None,
    Back,
    Quit,
    Reload,
    Launch(Box<(String, RunRequest)>),
}

/// Background scan lifecycle for the sessions screen.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum ScanPhase {
    /// No cached data yet; showing scanning placeholder.
    Loading,
    /// Showing cached data while a fresh background scan runs.
    Refreshing,
    /// Up to date with the last completed scan.
    Ready,
}

/// Active modal picker opened by `p` (Provider) or `u` (Account).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum FilterPickerKind {
    Provider,
    Account,
}

/// Draft state for the `p` Provider / `u` Account filter sheet.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct FilterPicker {
    pub(super) kind: FilterPickerKind,
    pub(super) cursor: usize,
}

/// Named action rows shown in empty or loading states.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum SessionAction {
    ToggleAllFolders,
    ClearSearch,
    ClearScope,
    LoadMore,
    Reload,
}

impl SessionAction {
    /// Human-readable row label inside the Sessions list.
    pub(super) const fn label(self, directory_scoped: bool) -> &'static str {
        match self {
            Self::ToggleAllFolders => {
                if directory_scoped {
                    "Show all folders"
                } else {
                    "Show current folder"
                }
            }
            Self::ClearSearch => "Clear search",
            Self::ClearScope => "Clear scope",
            Self::LoadMore => "Load more",
            Self::Reload => "Reload",
        }
    }

    /// Concise footer verb shown beside `Enter` when this action row is focused.
    pub(super) const fn verb(self, directory_scoped: bool) -> &'static str {
        match self {
            Self::ToggleAllFolders => {
                if directory_scoped {
                    "All folders"
                } else {
                    "This folder"
                }
            }
            Self::ClearSearch => "Clear search",
            Self::ClearScope => "Clear scope",
            Self::LoadMore => "Load",
            Self::Reload => "Reload",
        }
    }
}

/// Selection identity preserved across background refreshes and folder toggles.
#[derive(Debug, Clone, PartialEq, Eq)]
enum SelectedRowKey {
    Folder(Option<PathBuf>),
    OtherFolder(Option<PathBuf>),
    Session(toly_core::AccountId, String),
    More,
    Action(SessionAction),
}

/// One visible row in the folder-grouped sessions list.
#[derive(Debug, Clone)]
pub(super) enum DisplayRow<'a> {
    Folder {
        key: Option<PathBuf>,
        count: usize,
        expanded: bool,
    },
    OtherFolder {
        key: Option<PathBuf>,
        count: usize,
    },
    Session(&'a ListedSession),
    More(usize),
    Action(SessionAction),
}

/// Interactive state of the sessions browser screen.
#[derive(Debug, Clone)]
#[allow(clippy::struct_excessive_bools)]
pub(in crate::tui) struct SessionsState {
    cwd: PathBuf,
    filter: SessionFilter,
    extra_args: Vec<String>,
    phase: ScanPhase,
    updated_at: Option<Instant>,
    report: SessionScanReport,
    /// Cached folder counts from all-folders preload when scoped to current folder.
    cached_other_folders: Vec<(Option<PathBuf>, usize)>,
    /// Extra known account IDs for the `u` Account filter sheet.
    known_accounts: BTreeSet<AccountId>,
    /// Explicit per-folder expand/collapse overrides preserved across refreshes.
    folder_toggles: BTreeMap<Option<PathBuf>, bool>,
    /// Whether `<n> more` was expanded to show all loaded cached sessions.
    show_all_loaded: bool,
    /// Last rendered viewport height used to size the visible session cap.
    last_viewport_height: Cell<u16>,
    cursor: usize,
    searching: bool,
    search_moved: bool,
    pre_search_query: String,
    query: TextInput,
    filter_picker: Option<FilterPicker>,
    help: bool,
    help_scroll: usize,
    notice: Option<String>,
    #[cfg(test)]
    test_now: Option<DateTime<Utc>>,
    #[cfg(test)]
    test_updated_secs: Option<u64>,
}

impl Default for SessionsState {
    fn default() -> Self {
        Self::new(
            PathBuf::from("."),
            SessionFilter::for_directory(None),
            vec![],
        )
    }
}

impl SessionsState {
    /// Creates a new sessions screen state with the given initial filter and trailing args.
    #[must_use]
    pub(in crate::tui) fn new(
        cwd: PathBuf,
        filter: SessionFilter,
        extra_args: Vec<String>,
    ) -> Self {
        Self {
            cwd,
            filter,
            extra_args,
            phase: ScanPhase::Loading,
            updated_at: None,
            report: SessionScanReport::default(),
            cached_other_folders: Vec::new(),
            known_accounts: BTreeSet::new(),
            folder_toggles: BTreeMap::new(),
            show_all_loaded: false,
            last_viewport_height: Cell::new(DEFAULT_VIEWPORT_HEIGHT),
            cursor: 0,
            searching: false,
            search_moved: false,
            pre_search_query: String::new(),
            query: TextInput::default(),
            filter_picker: None,
            help: false,
            help_scroll: 0,
            notice: None,
            #[cfg(test)]
            test_now: None,
            #[cfg(test)]
            test_updated_secs: None,
        }
    }

    pub(in crate::tui) fn open_with(
        &mut self,
        cwd: PathBuf,
        filter: SessionFilter,
        extra_args: Vec<String>,
    ) {
        *self = Self::new(cwd, filter, extra_args);
    }

    /// Opens with an in-memory cached report if available, rendering immediately while refreshing.
    pub(in crate::tui) fn open_cached(
        &mut self,
        cwd: PathBuf,
        filter: SessionFilter,
        extra_args: Vec<String>,
        cached: Option<(SessionScanReport, Instant)>,
    ) {
        let same_filter = self.filter == filter;
        let prev_key = same_filter.then(|| self.selected_key()).flatten();
        let prev_toggles = if same_filter {
            std::mem::take(&mut self.folder_toggles)
        } else {
            BTreeMap::new()
        };
        let prev_more = same_filter && self.show_all_loaded;
        let prev_height = self.last_viewport_height.get();
        *self = Self::new(cwd, filter, extra_args);
        self.folder_toggles = prev_toggles;
        self.show_all_loaded = prev_more;
        self.last_viewport_height.set(prev_height);
        if let Some((report, at)) = cached {
            let had_sessions = !report.sessions.is_empty();
            self.phase = ScanPhase::Refreshing;
            self.updated_at = Some(at);
            self.notice = format_warnings(&report.warnings, false);
            self.report = report;
            self.restore_selection(prev_key.as_ref(), had_sessions);
        }
    }

    /// Updates known account IDs for the `u` Account filter sheet.
    pub(in crate::tui) fn set_known_accounts(
        &mut self,
        accounts: impl IntoIterator<Item = AccountId>,
    ) {
        self.known_accounts.extend(accounts);
    }

    /// Updates collapsed other-folder counts from cached all-folders sessions.
    pub(in crate::tui) fn set_cached_other_folders(
        &mut self,
        folders: Vec<(Option<PathBuf>, usize)>,
    ) {
        self.cached_other_folders = folders;
    }

    #[cfg(test)]
    pub(super) fn set_test_clock(&mut self, now: DateTime<Utc>, updated_secs: Option<u64>) {
        self.test_now = Some(now);
        self.test_updated_secs = updated_secs;
    }

    #[cfg_attr(not(test), allow(clippy::unused_self))]
    pub(super) fn current_utc_now(&self) -> DateTime<Utc> {
        #[cfg(test)]
        if let Some(now) = self.test_now {
            return now;
        }
        Utc::now()
    }

    pub(super) const fn is_loading(&self) -> bool {
        matches!(self.phase, ScanPhase::Loading)
    }

    #[allow(dead_code)]
    pub(super) const fn is_refreshing(&self) -> bool {
        matches!(self.phase, ScanPhase::Loading | ScanPhase::Refreshing)
    }

    pub(in crate::tui) const fn is_searching(&self) -> bool {
        self.searching
    }

    pub(in crate::tui) const fn is_help(&self) -> bool {
        self.help
    }

    pub(in crate::tui) const fn is_filter_picker(&self) -> bool {
        self.filter_picker.is_some()
    }

    pub(in crate::tui) const fn filter(&self) -> &SessionFilter {
        &self.filter
    }

    #[cfg(test)]
    pub(in crate::tui) fn query_text(&self) -> &str {
        self.query.as_str()
    }

    pub(in crate::tui) fn selected_verb(&self) -> &'static str {
        if self.help {
            return "Close";
        }
        if self.filter_picker.is_some() || self.searching {
            return "Apply";
        }
        let rows = self.display_rows();
        match rows.get(self.cursor) {
            Some(DisplayRow::Folder { .. }) => "Toggle folder",
            Some(DisplayRow::OtherFolder { .. }) => "Expand",
            Some(DisplayRow::More(_)) => "Load",
            Some(DisplayRow::Action(action)) => action.verb(self.filter.directory.is_some()),
            Some(DisplayRow::Session(_)) | None => "Resume",
        }
    }

    fn selected_key(&self) -> Option<SelectedRowKey> {
        match self.display_rows().get(self.cursor) {
            Some(DisplayRow::Folder { key, .. }) => Some(SelectedRowKey::Folder(key.clone())),
            Some(DisplayRow::OtherFolder { key, .. }) => {
                Some(SelectedRowKey::OtherFolder(key.clone()))
            }
            Some(DisplayRow::Session(item)) => Some(SelectedRowKey::Session(
                item.account_id.clone(),
                item.session.id.as_str().to_owned(),
            )),
            Some(DisplayRow::More(_)) => Some(SelectedRowKey::More),
            Some(DisplayRow::Action(action)) => Some(SelectedRowKey::Action(*action)),
            None => None,
        }
    }

    fn restore_selection(&mut self, prev_key: Option<&SelectedRowKey>, had_sessions: bool) {
        let rows = self.display_rows();
        if let Some(target) = prev_key
            && (had_sessions || !matches!(target, SelectedRowKey::Action(_)))
            && let Some(pos) = rows.iter().position(|row| match (row, target) {
                (DisplayRow::Folder { key, .. }, SelectedRowKey::Folder(want)) => key == want,
                (DisplayRow::OtherFolder { key, .. }, SelectedRowKey::OtherFolder(want)) => {
                    key == want
                }
                (DisplayRow::Session(item), SelectedRowKey::Session(acc, sid)) => {
                    &item.account_id == acc && item.session.id.as_str() == sid
                }
                (DisplayRow::More(_), SelectedRowKey::More) => true,
                (DisplayRow::Action(action), SelectedRowKey::Action(want)) => action == want,
                _ => false,
            })
        {
            self.cursor = pos;
            return;
        }
        if let Some(first_session) = rows
            .iter()
            .position(|row| matches!(row, DisplayRow::Session(_)))
            && (prev_key.is_none() || !had_sessions)
        {
            self.cursor = first_session;
            return;
        }
        self.clamp_cursor();
    }

    /// Applies a scan report for the active filter.
    pub(in crate::tui) fn set_report(&mut self, report: SessionScanReport) {
        let prev_key = self.selected_key();
        let had_sessions = !self.report.sessions.is_empty();
        let failed_refresh =
            report.sessions.is_empty() && !report.warnings.is_empty() && had_sessions;
        self.phase = ScanPhase::Ready;
        if failed_refresh {
            self.report.warnings = report.warnings;
            self.notice = format_warnings(&self.report.warnings, true);
        } else if report.sessions.is_empty() && !report.warnings.is_empty() {
            self.notice = format_warnings(&report.warnings, false);
            self.report = report;
        } else {
            self.updated_at = Some(Instant::now());
            self.notice = format_warnings(&report.warnings, false);
            self.report = report;
        }
        self.restore_selection(prev_key.as_ref(), had_sessions);
    }

    /// Applies `report` only if `filter` still matches the active scope; rejects stale results.
    #[cfg_attr(not(test), allow(dead_code))]
    pub(in crate::tui) fn apply_report_for(
        &mut self,
        filter: &SessionFilter,
        report: SessionScanReport,
    ) -> bool {
        if &self.filter != filter {
            return false;
        }
        self.set_report(report);
        true
    }

    pub(in crate::tui) fn set_notice(&mut self, message: impl Into<String>) {
        self.notice = Some(message.into());
    }

    pub(in crate::tui) fn set_loading(&mut self) {
        self.phase = if self.updated_at.is_none() {
            ScanPhase::Loading
        } else {
            ScanPhase::Refreshing
        };
        self.notice = None;
    }

    /// Marks an interrupted scan as finished with a notice while preserving cached rows and age.
    pub(in crate::tui) fn fail_loading(&mut self, message: impl Into<String>) {
        self.phase = ScanPhase::Ready;
        self.notice = Some(message.into());
        self.clamp_cursor();
    }

    /// Whether any folder, provider, account, or search filter narrows the loaded list.
    #[cfg(test)]
    pub(super) const fn has_scope_restriction(&self) -> bool {
        self.filter.directory.is_some()
            || self.filter.provider.is_some()
            || self.filter.account.is_some()
            || !self.query.is_empty()
    }

    /// Whether at least one account hit the current per-account recent cap and can load more.
    pub(super) fn may_have_more(&self) -> bool {
        if self.filter.limit_per_account >= MAX_SESSION_LIMIT {
            return false;
        }
        let mut per_account: BTreeMap<&str, usize> = BTreeMap::new();
        for item in &self.report.sessions {
            *per_account.entry(item.account_id.as_str()).or_insert(0) += 1;
        }
        per_account
            .values()
            .any(|&count| count >= self.filter.limit_per_account)
    }

    /// Visible sessions matching the current directory, provider/account scope, and Find query.
    pub(super) fn visible(&self) -> Vec<&ListedSession> {
        let needle = self.query.as_str().trim().to_ascii_lowercase();
        self.report
            .sessions
            .iter()
            .filter(|item| {
                self.filter
                    .directory
                    .as_deref()
                    .is_none_or(|dir| item.session.directory.as_deref() == Some(dir))
            })
            .filter(|item| {
                self.filter
                    .provider
                    .is_none_or(|provider| item.provider == provider)
            })
            .filter(|item| {
                self.filter
                    .account
                    .as_ref()
                    .is_none_or(|account| &item.account_id == account)
            })
            .filter(|item| {
                if needle.is_empty() {
                    return true;
                }
                item.account_id
                    .as_str()
                    .to_ascii_lowercase()
                    .contains(&needle)
                    || item.provider.as_str().contains(&needle)
                    || item
                        .session
                        .id
                        .as_str()
                        .to_ascii_lowercase()
                        .contains(&needle)
                    || item
                        .session
                        .title
                        .as_deref()
                        .is_some_and(|t| t.to_ascii_lowercase().contains(&needle))
                    || item.session.directory.as_ref().is_some_and(|dir| {
                        dir.display()
                            .to_string()
                            .to_ascii_lowercase()
                            .contains(&needle)
                    })
            })
            .collect()
    }

    pub(super) fn visible_cap(&self) -> usize {
        if self.show_all_loaded {
            usize::MAX
        } else {
            let h = usize::from(self.last_viewport_height.get().max(DEFAULT_VIEWPORT_HEIGHT));
            (h.saturating_sub(12) / 2).max(4)
        }
    }

    fn other_folders(&self) -> Vec<(Option<PathBuf>, usize)> {
        let Some(scoped_dir) = self.filter.directory.as_deref() else {
            return Vec::new();
        };
        let mut counts: BTreeMap<Option<PathBuf>, usize> = BTreeMap::new();
        for item in &self.report.sessions {
            if item.session.directory.as_deref() == Some(scoped_dir) {
                continue;
            }
            if self
                .filter
                .provider
                .is_some_and(|provider| item.provider != provider)
            {
                continue;
            }
            if self
                .filter
                .account
                .as_ref()
                .is_some_and(|account| &item.account_id != account)
            {
                continue;
            }
            *counts.entry(item.session.directory.clone()).or_insert(0) += 1;
        }
        if counts.is_empty() {
            for (dir, count) in &self.cached_other_folders {
                if dir.as_deref() != Some(scoped_dir) && *count > 0 {
                    counts.insert(dir.clone(), *count);
                }
            }
        }
        let mut ordered: Vec<(Option<PathBuf>, usize)> = counts.into_iter().collect();
        ordered.sort_by(|(ka, ca), (kb, cb)| cb.cmp(ca).then_with(|| ka.cmp(kb)));
        ordered
    }

    /// Single scrolling list of collapsible folders, session rows, `<n> more`, and other folders.
    pub(super) fn display_rows(&self) -> Vec<DisplayRow<'_>> {
        let mut rows = Vec::new();
        let visible = if self.is_loading() {
            Vec::new()
        } else {
            self.visible()
        };
        let cap = self.visible_cap();
        let total_visible = visible.len();
        let shown: Vec<&ListedSession> = visible.into_iter().take(cap).collect();

        if !shown.is_empty() {
            let mut groups: BTreeMap<Option<PathBuf>, Vec<&ListedSession>> = BTreeMap::new();
            for item in &shown {
                groups
                    .entry(item.session.directory.clone())
                    .or_default()
                    .push(item);
            }
            let mut ordered: Vec<(Option<PathBuf>, Vec<&ListedSession>)> =
                groups.into_iter().collect();
            ordered.sort_by(|(ka, sa), (kb, sb)| {
                let a_cur = ka.as_deref() == Some(self.cwd.as_path());
                let b_cur = kb.as_deref() == Some(self.cwd.as_path());
                let a_max = sa.iter().map(|s| s.session.updated_at).max();
                let b_max = sb.iter().map(|s| s.session.updated_at).max();
                b_cur
                    .cmp(&a_cur)
                    .then_with(|| b_max.cmp(&a_max))
                    .then_with(|| ka.cmp(kb))
            });

            let searching = !self.query.is_empty();
            for (key, items) in ordered {
                let expanded = if searching {
                    true
                } else if let Some(&override_val) = self.folder_toggles.get(&key) {
                    override_val
                } else {
                    true
                };
                let count = items.len();
                rows.push(DisplayRow::Folder {
                    key,
                    count,
                    expanded,
                });
                if expanded {
                    for item in items {
                        rows.push(DisplayRow::Session(item));
                    }
                }
            }

            if total_visible > shown.len() {
                rows.push(DisplayRow::More(total_visible - shown.len()));
            }
            for (key, count) in self.other_folders() {
                rows.push(DisplayRow::OtherFolder { key, count });
            }
            return rows;
        }

        if self.is_loading() {
            if self.filter.directory.is_some() {
                rows.push(DisplayRow::Action(SessionAction::ToggleAllFolders));
            }
            rows.push(DisplayRow::Action(SessionAction::Reload));
            return rows;
        }

        if !self.query.is_empty() {
            rows.push(DisplayRow::Action(SessionAction::ClearSearch));
            if self.filter.directory.is_some() {
                rows.push(DisplayRow::Action(SessionAction::ToggleAllFolders));
            }
            if self.filter.provider.is_some() || self.filter.account.is_some() {
                rows.push(DisplayRow::Action(SessionAction::ClearScope));
            }
            return rows;
        }

        if self.filter.directory.is_some() {
            let others = self.other_folders();
            if !others.is_empty() {
                for (key, count) in others {
                    rows.push(DisplayRow::OtherFolder { key, count });
                }
                return rows;
            }
            rows.push(DisplayRow::Action(SessionAction::ToggleAllFolders));
            if self.filter.provider.is_some() || self.filter.account.is_some() {
                rows.push(DisplayRow::Action(SessionAction::ClearScope));
            }
            if self.may_have_more() {
                rows.push(DisplayRow::Action(SessionAction::LoadMore));
            }
            rows.push(DisplayRow::Action(SessionAction::Reload));
        } else if self.filter.provider.is_some() || self.filter.account.is_some() {
            rows.push(DisplayRow::Action(SessionAction::ClearScope));
            rows.push(DisplayRow::Action(SessionAction::ToggleAllFolders));
            rows.push(DisplayRow::Action(SessionAction::Reload));
        } else {
            rows.push(DisplayRow::Action(SessionAction::Reload));
        }
        rows
    }

    pub(super) fn provider_picker_options() -> Vec<Option<ProviderKind>> {
        let mut opts = vec![None];
        opts.extend(ProviderKind::ALL.into_iter().map(Some));
        opts
    }

    pub(super) fn account_picker_options(&self) -> Vec<Option<AccountId>> {
        let mut ids: BTreeSet<AccountId> = self.known_accounts.clone();
        for item in &self.report.sessions {
            ids.insert(item.account_id.clone());
        }
        if let Some(current) = &self.filter.account {
            ids.insert(current.clone());
        }
        let mut opts = vec![None];
        opts.extend(ids.into_iter().map(Some));
        opts
    }

    fn open_provider_picker(&mut self) -> SessionsEffect {
        let opts = Self::provider_picker_options();
        let cursor = opts
            .iter()
            .position(|opt| *opt == self.filter.provider)
            .unwrap_or(0);
        self.filter_picker = Some(FilterPicker {
            kind: FilterPickerKind::Provider,
            cursor,
        });
        self.notice = None;
        SessionsEffect::None
    }

    fn open_account_picker(&mut self) -> SessionsEffect {
        let opts = self.account_picker_options();
        let cursor = opts
            .iter()
            .position(|opt| opt.as_ref() == self.filter.account.as_ref())
            .unwrap_or(0);
        self.filter_picker = Some(FilterPicker {
            kind: FilterPickerKind::Account,
            cursor,
        });
        self.notice = None;
        SessionsEffect::None
    }

    fn clamp_cursor(&mut self) {
        let len = self.display_rows().len();
        if len == 0 {
            self.cursor = 0;
        } else if self.cursor >= len {
            self.cursor = len - 1;
        }
    }

    fn enter_find(&mut self) -> SessionsEffect {
        self.searching = true;
        self.search_moved = false;
        self.pre_search_query = self.query.as_str().to_owned();
        self.notice = None;
        SessionsEffect::None
    }

    fn toggle_all_folders(&mut self) -> SessionsEffect {
        self.filter.directory = if self.filter.directory.is_some() {
            None
        } else {
            Some(self.cwd.clone())
        };
        self.filter.limit_per_account = DEFAULT_SESSION_LIMIT;
        self.folder_toggles.clear();
        self.show_all_loaded = false;
        self.set_loading();
        self.clamp_cursor();
        SessionsEffect::Reload
    }

    fn clear_search(&mut self) -> SessionsEffect {
        let had_sessions = !self.report.sessions.is_empty();
        self.query.clear();
        self.notice = None;
        self.restore_selection(None, had_sessions);
        SessionsEffect::None
    }

    fn clear_scope(&mut self) -> SessionsEffect {
        let had_scan_scope = self.filter.directory.is_some()
            || self.filter.provider.is_some()
            || self.filter.account.is_some();
        let had_query = self.query.clear();
        self.cursor = 0;
        self.show_all_loaded = false;
        if had_scan_scope {
            self.filter.directory = None;
            self.filter.provider = None;
            self.filter.account = None;
            self.filter.limit_per_account = DEFAULT_SESSION_LIMIT;
            self.folder_toggles.clear();
            self.set_loading();
            self.clamp_cursor();
            return SessionsEffect::Reload;
        }
        if had_query {
            self.notice = None;
            self.restore_selection(None, !self.report.sessions.is_empty());
        } else {
            self.notice = Some("Scope is already cleared (all folders and accounts).".to_owned());
        }
        SessionsEffect::None
    }

    fn load_more(&mut self) -> SessionsEffect {
        if !self.show_all_loaded && self.visible().len() > self.visible_cap() {
            self.show_all_loaded = true;
            self.clamp_cursor();
            return SessionsEffect::None;
        }
        if self.filter.limit_per_account >= MAX_SESSION_LIMIT {
            self.notice = Some(format!(
                "Already showing up to {MAX_SESSION_LIMIT} recent sessions per account."
            ));
            return SessionsEffect::None;
        }
        self.filter.limit_per_account = self
            .filter
            .limit_per_account
            .saturating_add(LOAD_MORE_STEP)
            .min(MAX_SESSION_LIMIT);
        self.set_loading();
        SessionsEffect::Reload
    }

    fn reload(&mut self) -> SessionsEffect {
        self.set_loading();
        SessionsEffect::Reload
    }

    fn activate_action(&mut self, action: SessionAction) -> SessionsEffect {
        match action {
            SessionAction::ToggleAllFolders => self.toggle_all_folders(),
            SessionAction::ClearSearch => self.clear_search(),
            SessionAction::ClearScope => self.clear_scope(),
            SessionAction::LoadMore => self.load_more(),
            SessionAction::Reload => self.reload(),
        }
    }

    fn move_cursor_down(&mut self, step: usize) {
        let len = self.display_rows().len();
        if len > 0 {
            self.cursor = self.cursor.saturating_add(step).min(len - 1);
        }
    }

    fn move_cursor_up(&mut self, step: usize) {
        self.cursor = self.cursor.saturating_sub(step);
    }

    fn set_selected_folder_expanded(&mut self, only_when_expanded: bool) {
        if let Some(DisplayRow::Folder { key, expanded, .. }) = self.display_rows().get(self.cursor)
            && *expanded == only_when_expanded
        {
            let key = key.clone();
            self.folder_toggles.insert(key, !only_when_expanded);
            self.clamp_cursor();
        }
    }

    fn activate_selected_row(&mut self, code: KeyCode) -> SessionsEffect {
        let rows = self.display_rows();
        match rows.get(self.cursor) {
            Some(DisplayRow::Folder { key, expanded, .. }) => {
                let key = key.clone();
                let next = !expanded;
                self.folder_toggles.insert(key, next);
                self.clamp_cursor();
                SessionsEffect::None
            }
            Some(DisplayRow::OtherFolder { .. }) if code == KeyCode::Enter => {
                self.toggle_all_folders()
            }
            Some(DisplayRow::More(_)) if code == KeyCode::Enter => self.load_more(),
            Some(DisplayRow::Session(selected)) if code == KeyCode::Enter => {
                let asked = format!("{} ({})", selected.provider, selected.account_id);
                let request = resume_request_for(selected, self.extra_args.clone());
                SessionsEffect::Launch(Box::new((asked, request)))
            }
            Some(DisplayRow::Action(action)) if code == KeyCode::Enter => {
                let action = *action;
                self.activate_action(action)
            }
            _ => SessionsEffect::None,
        }
    }

    pub(in crate::tui) fn handle_key(
        &mut self,
        code: KeyCode,
        modifiers: KeyModifiers,
    ) -> SessionsEffect {
        if is_ctrl_c(code, modifiers) {
            return SessionsEffect::Quit;
        }
        if self.help {
            return self.handle_help_key(code);
        }
        if self.filter_picker.is_some() {
            return self.handle_filter_picker_key(code);
        }
        if self.searching {
            return self.handle_search_key(code, modifiers);
        }

        if modifiers.contains(KeyModifiers::CONTROL) {
            return SessionsEffect::None;
        }
        if code == KeyCode::Char('q') {
            return SessionsEffect::Quit;
        }
        if code == KeyCode::Esc {
            return SessionsEffect::Back;
        }

        match code {
            KeyCode::Char('?') => {
                self.help = true;
                self.help_scroll = 0;
                SessionsEffect::None
            }
            KeyCode::Char('f') => self.enter_find(),
            KeyCode::Char('a') => self.toggle_all_folders(),
            KeyCode::Char('p') => self.open_provider_picker(),
            KeyCode::Char('u') => self.open_account_picker(),
            KeyCode::Char('c') => self.clear_scope(),
            KeyCode::Char('m') => self.load_more(),
            KeyCode::Char('r') => self.reload(),
            KeyCode::Home => {
                self.cursor = 0;
                SessionsEffect::None
            }
            KeyCode::End => {
                self.cursor = self.display_rows().len().saturating_sub(1);
                SessionsEffect::None
            }
            KeyCode::PageUp => {
                self.move_cursor_up(PAGE_STEP);
                SessionsEffect::None
            }
            KeyCode::PageDown => {
                self.move_cursor_down(PAGE_STEP);
                SessionsEffect::None
            }
            KeyCode::Tab if modifiers.contains(KeyModifiers::SHIFT) => {
                self.move_cursor_up(1);
                SessionsEffect::None
            }
            KeyCode::BackTab | KeyCode::Up | KeyCode::Char('k') => {
                self.move_cursor_up(1);
                SessionsEffect::None
            }
            KeyCode::Down | KeyCode::Char('j') | KeyCode::Tab => {
                self.move_cursor_down(1);
                SessionsEffect::None
            }
            KeyCode::Left => {
                self.set_selected_folder_expanded(true);
                SessionsEffect::None
            }
            KeyCode::Right => {
                self.set_selected_folder_expanded(false);
                SessionsEffect::None
            }
            KeyCode::Enter | KeyCode::Char(' ') => self.activate_selected_row(code),
            _ => SessionsEffect::None,
        }
    }

    fn handle_filter_picker_key(&mut self, code: KeyCode) -> SessionsEffect {
        let Some(mut picker) = self.filter_picker else {
            return SessionsEffect::None;
        };
        let count = match picker.kind {
            FilterPickerKind::Provider => Self::provider_picker_options().len(),
            FilterPickerKind::Account => self.account_picker_options().len(),
        };
        let max_idx = count.saturating_sub(1);
        picker.cursor = picker.cursor.min(max_idx);

        match code {
            KeyCode::Esc => {
                self.filter_picker = None;
                SessionsEffect::None
            }
            KeyCode::Char('p') if picker.kind == FilterPickerKind::Provider => {
                self.filter_picker = None;
                SessionsEffect::None
            }
            KeyCode::Char('u') if picker.kind == FilterPickerKind::Account => {
                self.filter_picker = None;
                SessionsEffect::None
            }
            KeyCode::Down | KeyCode::Tab | KeyCode::Char('j') => {
                picker.cursor = (picker.cursor + 1).min(max_idx);
                self.filter_picker = Some(picker);
                SessionsEffect::None
            }
            KeyCode::Up | KeyCode::BackTab | KeyCode::Char('k') => {
                picker.cursor = picker.cursor.saturating_sub(1);
                self.filter_picker = Some(picker);
                SessionsEffect::None
            }
            KeyCode::Home => {
                picker.cursor = 0;
                self.filter_picker = Some(picker);
                SessionsEffect::None
            }
            KeyCode::End => {
                picker.cursor = max_idx;
                self.filter_picker = Some(picker);
                SessionsEffect::None
            }
            KeyCode::Enter => {
                self.filter_picker = None;
                match picker.kind {
                    FilterPickerKind::Provider => {
                        let opts = Self::provider_picker_options();
                        self.filter.provider = opts.get(picker.cursor).copied().flatten();
                    }
                    FilterPickerKind::Account => {
                        let opts = self.account_picker_options();
                        self.filter.account = opts.get(picker.cursor).cloned().flatten();
                    }
                }
                self.filter.limit_per_account = DEFAULT_SESSION_LIMIT;
                self.show_all_loaded = false;
                self.cursor = 0;
                self.set_loading();
                SessionsEffect::Reload
            }
            _ => SessionsEffect::None,
        }
    }

    fn handle_help_key(&mut self, code: KeyCode) -> SessionsEffect {
        match code {
            KeyCode::Char('?' | 'q') | KeyCode::Esc => {
                self.help = false;
                self.help_scroll = 0;
            }
            KeyCode::Up | KeyCode::Char('k') => {
                self.help_scroll = self.help_scroll.saturating_sub(1);
            }
            KeyCode::Down | KeyCode::Char('j') => {
                self.help_scroll = self.help_scroll.saturating_add(1);
            }
            KeyCode::PageUp => {
                self.help_scroll = self.help_scroll.saturating_sub(PAGE_STEP);
            }
            KeyCode::PageDown => {
                self.help_scroll = self.help_scroll.saturating_add(PAGE_STEP);
            }
            KeyCode::Home => {
                self.help_scroll = 0;
            }
            _ => {}
        }
        SessionsEffect::None
    }

    fn handle_search_key(&mut self, code: KeyCode, modifiers: KeyModifiers) -> SessionsEffect {
        match code {
            KeyCode::Esc => {
                self.searching = false;
                self.search_moved = false;
                let restored = std::mem::take(&mut self.pre_search_query);
                self.query = TextInput::from_text(restored);
                let rows = self.display_rows();
                if !matches!(rows.get(self.cursor), Some(DisplayRow::Session(_))) {
                    if let Some(first_session) = rows
                        .iter()
                        .position(|r| matches!(r, DisplayRow::Session(_)))
                    {
                        self.cursor = first_session;
                    } else {
                        self.clamp_cursor();
                    }
                }
                return SessionsEffect::None;
            }
            KeyCode::Enter => {
                self.searching = false;
                self.pre_search_query.clear();
                let picked_session = self.search_moved
                    && matches!(
                        self.display_rows().get(self.cursor),
                        Some(DisplayRow::Session(_))
                    );
                self.search_moved = false;
                if !picked_session {
                    let rows = self.display_rows();
                    if let Some(first_session) = rows
                        .iter()
                        .position(|r| matches!(r, DisplayRow::Session(_)))
                    {
                        self.cursor = first_session;
                    } else {
                        self.clamp_cursor();
                    }
                }
                return SessionsEffect::None;
            }
            KeyCode::Up => {
                self.search_moved = true;
                self.move_cursor_up(1);
                return SessionsEffect::None;
            }
            KeyCode::Down => {
                self.search_moved = true;
                self.move_cursor_down(1);
                return SessionsEffect::None;
            }
            KeyCode::PageUp => {
                self.search_moved = true;
                self.move_cursor_up(PAGE_STEP);
                return SessionsEffect::None;
            }
            KeyCode::PageDown => {
                self.search_moved = true;
                self.move_cursor_down(PAGE_STEP);
                return SessionsEffect::None;
            }
            KeyCode::Tab | KeyCode::BackTab => {
                return SessionsEffect::None;
            }
            _ => {}
        }
        if self.query.handle_key(code, modifiers) == TextKeyOutcome::Changed {
            self.search_moved = false;
            let rows = self.display_rows();
            if let Some(first_session) = rows
                .iter()
                .position(|r| matches!(r, DisplayRow::Session(_)))
            {
                self.cursor = first_session;
            } else {
                self.cursor = 0;
            }
        }
        SessionsEffect::None
    }
}

fn format_warnings(
    warnings: &[(toly_core::AccountId, String)],
    retained_cached: bool,
) -> Option<String> {
    let first = warnings.first()?;
    let extra = warnings.len().saturating_sub(1);
    let detail = if extra == 0 {
        format!("{}: {}", first.0, first.1)
    } else {
        format!("{}: {} (+{extra} more)", first.0, first.1)
    };
    if retained_cached {
        Some(format!("Refresh failed (showing cached): {detail}"))
    } else {
        Some(detail)
    }
}
