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
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::time::Instant;

pub(in crate::tui) use view::SessionsFrame;

/// Additional sessions per account loaded when pressing `m`.
pub(super) const LOAD_MORE_STEP: usize = DEFAULT_SESSION_LIMIT;
/// Upper bound on sessions loaded per account from the interactive screen.
pub(super) const MAX_SESSION_LIMIT: usize = 200;
/// Number of rows stepped by `PgUp` / `PgDn`.
const PAGE_STEP: usize = 12;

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

/// Named action rows appended to the single scrolling Sessions list.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum SessionAction {
    Find,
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
            Self::Find => "Find in list",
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
            Self::Find => "Find",
            Self::ToggleAllFolders => {
                if directory_scoped {
                    "All folders"
                } else {
                    "This folder"
                }
            }
            Self::ClearSearch => "Clear search",
            Self::ClearScope => "Clear scope",
            Self::LoadMore => "Load more",
            Self::Reload => "Reload",
        }
    }

    /// Passive preview explanation for the focused action row.
    pub(super) const fn description(self, directory_scoped: bool) -> &'static str {
        match self {
            Self::Find => "Filter loaded sessions by title, owner, folder, or session ID.",
            Self::ToggleAllFolders => {
                if directory_scoped {
                    "Scan and show sessions across every project folder."
                } else {
                    "Limit the list to sessions in the current working directory."
                }
            }
            Self::ClearSearch => "Clear the Find query while keeping folder and account scope.",
            Self::ClearScope => "Reset folder, provider, account, and search filters.",
            Self::LoadMore => "Increase the per-account limit and reload older sessions.",
            Self::Reload => "Rescan provider profiles for updated sessions.",
        }
    }
}

/// Selection identity preserved across background refreshes and folder toggles.
#[derive(Debug, Clone, PartialEq, Eq)]
enum SelectedRowKey {
    Folder(Option<PathBuf>),
    Session(toly_core::AccountId, String),
    Action(SessionAction),
}

/// One visible row in the folder-grouped sessions list.
#[derive(Debug, Clone)]
pub(super) enum DisplayRow<'a> {
    Folder {
        key: Option<PathBuf>,
        count: usize,
        expanded: bool,
        is_current: bool,
    },
    Session(&'a ListedSession),
    Action(SessionAction),
}

/// Interactive state of the sessions browser screen.
#[derive(Debug, Clone)]
pub(in crate::tui) struct SessionsState {
    cwd: PathBuf,
    filter: SessionFilter,
    extra_args: Vec<String>,
    phase: ScanPhase,
    updated_at: Option<Instant>,
    report: SessionScanReport,
    /// Explicit per-folder expand/collapse overrides preserved across refreshes.
    folder_toggles: BTreeMap<Option<PathBuf>, bool>,
    cursor: usize,
    searching: bool,
    search_moved: bool,
    pre_search_query: String,
    query: TextInput,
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
            folder_toggles: BTreeMap::new(),
            cursor: 0,
            searching: false,
            search_moved: false,
            pre_search_query: String::new(),
            query: TextInput::default(),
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
        *self = Self::new(cwd, filter, extra_args);
        self.folder_toggles = prev_toggles;
        if let Some((report, at)) = cached {
            let had_sessions = !report.sessions.is_empty();
            self.phase = ScanPhase::Refreshing;
            self.updated_at = Some(at);
            self.notice = format_warnings(&report.warnings, false);
            self.report = report;
            self.restore_selection(prev_key.as_ref(), had_sessions);
        }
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

    #[cfg(test)]
    pub(super) const fn test_updated_secs(&self) -> Option<u64> {
        self.test_updated_secs
    }

    pub(super) const fn is_loading(&self) -> bool {
        matches!(self.phase, ScanPhase::Loading)
    }

    pub(super) const fn is_refreshing(&self) -> bool {
        matches!(self.phase, ScanPhase::Loading | ScanPhase::Refreshing)
    }

    pub(in crate::tui) const fn is_searching(&self) -> bool {
        self.searching
    }

    pub(in crate::tui) const fn is_help(&self) -> bool {
        self.help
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
        if self.searching {
            return "Apply";
        }
        let rows = self.display_rows();
        match rows.get(self.cursor) {
            Some(DisplayRow::Folder { expanded: true, .. }) => "Collapse",
            Some(DisplayRow::Folder {
                expanded: false, ..
            }) => "Expand",
            Some(DisplayRow::Action(action)) => action.verb(self.filter.directory.is_some()),
            Some(DisplayRow::Session(_)) | None => "Resume",
        }
    }

    fn selected_key(&self) -> Option<SelectedRowKey> {
        match self.display_rows().get(self.cursor) {
            Some(DisplayRow::Folder { key, .. }) => Some(SelectedRowKey::Folder(key.clone())),
            Some(DisplayRow::Session(item)) => Some(SelectedRowKey::Session(
                item.account_id.clone(),
                item.session.id.as_str().to_owned(),
            )),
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
                (DisplayRow::Session(item), SelectedRowKey::Session(acc, sid)) => {
                    &item.account_id == acc && item.session.id.as_str() == sid
                }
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
    ///
    /// A failed scan that returns zero sessions with warnings retains any previously cached
    /// sessions, their `updated_at` age, and the user's current selection while reporting the
    /// failure notice.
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

    pub(super) fn visible(&self) -> Vec<&ListedSession> {
        let needle = self.query.as_str().trim().to_ascii_lowercase();
        self.report
            .sessions
            .iter()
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

    /// Single scrolling list of collapsible folders, session rows, and named action rows.
    pub(super) fn display_rows(&self) -> Vec<DisplayRow<'_>> {
        let mut rows = Vec::new();
        let visible = if self.is_loading() {
            Vec::new()
        } else {
            self.visible()
        };

        if !visible.is_empty() {
            let mut groups: BTreeMap<Option<PathBuf>, Vec<&ListedSession>> = BTreeMap::new();
            for item in visible {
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

            let group_count = ordered.len();
            let searching = !self.query.is_empty();
            for (key, items) in ordered {
                let is_current = key.as_deref() == Some(self.cwd.as_path());
                let expanded = if searching {
                    true
                } else if let Some(&override_val) = self.folder_toggles.get(&key) {
                    override_val
                } else {
                    is_current || group_count == 1
                };
                let count = items.len();
                rows.push(DisplayRow::Folder {
                    key,
                    count,
                    expanded,
                    is_current,
                });
                if expanded {
                    for item in items {
                        rows.push(DisplayRow::Session(item));
                    }
                }
            }

            rows.push(DisplayRow::Action(SessionAction::Find));
            rows.push(DisplayRow::Action(SessionAction::ToggleAllFolders));
            if self.has_scope_restriction() {
                rows.push(DisplayRow::Action(SessionAction::ClearScope));
            }
            if self.may_have_more() {
                rows.push(DisplayRow::Action(SessionAction::LoadMore));
            }
            rows.push(DisplayRow::Action(SessionAction::Reload));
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
        if had_scan_scope {
            self.filter.directory = None;
            self.filter.provider = None;
            self.filter.account = None;
            self.filter.limit_per_account = DEFAULT_SESSION_LIMIT;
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
            SessionAction::Find => self.enter_find(),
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
