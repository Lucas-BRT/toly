//! The sessions screen: list and resume saved or active sessions across providers.

#[cfg(test)]
mod tests;
mod view;

use crate::ops::sessions::{
    DEFAULT_SESSION_LIMIT, ListedSession, SessionFilter, SessionScanReport, resume_request_for,
};
use crate::run::routing::RunRequest;
use crate::tui::view::{TextInput, TextKeyOutcome, is_ctrl_c};
use crossterm::event::{KeyCode, KeyModifiers};
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::time::Instant;

pub(in crate::tui) use view::SessionsFrame;

/// Additional sessions per account loaded when pressing `m`.
pub(super) const LOAD_MORE_STEP: usize = DEFAULT_SESSION_LIMIT;
/// Upper bound on sessions loaded per account from the interactive screen.
pub(super) const MAX_SESSION_LIMIT: usize = 200;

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

/// Selection identity preserved across background refreshes and folder toggles.
#[derive(Debug, Clone, PartialEq, Eq)]
enum SelectedRowKey {
    Folder(Option<PathBuf>),
    Session(toly_core::AccountId, String),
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
    query: TextInput,
    help: bool,
    notice: Option<String>,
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
            query: TextInput::default(),
            help: false,
            notice: None,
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
            self.phase = ScanPhase::Refreshing;
            self.updated_at = Some(at);
            self.report = report;
            self.restore_selection(prev_key.as_ref());
        }
    }

    pub(super) const fn is_loading(&self) -> bool {
        matches!(self.phase, ScanPhase::Loading)
    }

    pub(super) const fn is_refreshing(&self) -> bool {
        matches!(self.phase, ScanPhase::Loading | ScanPhase::Refreshing)
    }

    fn selected_key(&self) -> Option<SelectedRowKey> {
        match self.display_rows().get(self.cursor) {
            Some(DisplayRow::Folder { key, .. }) => Some(SelectedRowKey::Folder(key.clone())),
            Some(DisplayRow::Session(item)) => Some(SelectedRowKey::Session(
                item.account_id.clone(),
                item.session.id.as_str().to_owned(),
            )),
            None => None,
        }
    }

    fn restore_selection(&mut self, prev_key: Option<&SelectedRowKey>) {
        let rows = self.display_rows();
        if let Some(target) = prev_key
            && let Some(pos) = rows.iter().position(|row| match (row, target) {
                (DisplayRow::Folder { key, .. }, SelectedRowKey::Folder(want)) => key == want,
                (DisplayRow::Session(item), SelectedRowKey::Session(acc, sid)) => {
                    &item.account_id == acc && item.session.id.as_str() == sid
                }
                _ => false,
            })
        {
            self.cursor = pos;
            return;
        }
        if prev_key.is_none()
            && let Some(first_session) = rows
                .iter()
                .position(|r| matches!(r, DisplayRow::Session(_)))
        {
            self.cursor = first_session;
            return;
        }
        self.clamp_cursor();
    }

    pub(in crate::tui) const fn filter(&self) -> &SessionFilter {
        &self.filter
    }

    pub(in crate::tui) const fn captures_digits(&self) -> bool {
        self.searching || self.help
    }

    pub(in crate::tui) fn set_report(&mut self, report: SessionScanReport) {
        let prev_key = self.selected_key();
        self.phase = ScanPhase::Ready;
        self.updated_at = Some(Instant::now());
        self.notice = report.warnings.first().map(|first| {
            let extra = report.warnings.len().saturating_sub(1);
            if extra == 0 {
                format!("{}: {}", first.0, first.1)
            } else {
                format!("{}: {} (+{extra} more)", first.0, first.1)
            }
        });
        self.report = report;
        self.restore_selection(prev_key.as_ref());
    }

    pub(in crate::tui) fn set_loading(&mut self) {
        self.phase = if self.updated_at.is_none() {
            ScanPhase::Loading
        } else {
            ScanPhase::Refreshing
        };
        self.notice = None;
    }

    /// Marks an interrupted scan as finished with a notice instead of hanging in loading state.
    pub(in crate::tui) fn fail_loading(&mut self, message: impl Into<String>) {
        self.phase = ScanPhase::Ready;
        self.notice = Some(message.into());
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

    /// Visible sessions grouped by project folder, current folder first and expanded.
    pub(super) fn display_rows(&self) -> Vec<DisplayRow<'_>> {
        let visible = self.visible();
        if visible.is_empty() {
            return Vec::new();
        }
        let mut groups: BTreeMap<Option<PathBuf>, Vec<&ListedSession>> = BTreeMap::new();
        for item in visible {
            groups
                .entry(item.session.directory.clone())
                .or_default()
                .push(item);
        }
        let mut ordered: Vec<(Option<PathBuf>, Vec<&ListedSession>)> = groups.into_iter().collect();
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
        let mut rows = Vec::new();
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
            return SessionsEffect::Reload;
        }
        if had_query {
            self.notice = None;
            self.clamp_cursor();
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

    pub(in crate::tui) fn handle_key(
        &mut self,
        code: KeyCode,
        modifiers: KeyModifiers,
    ) -> SessionsEffect {
        if is_ctrl_c(code, modifiers) {
            return SessionsEffect::Quit;
        }
        if self.help {
            if matches!(code, KeyCode::Char('?' | 'q') | KeyCode::Esc) {
                self.help = false;
            }
            return SessionsEffect::None;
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
        if matches!(code, KeyCode::Esc | KeyCode::Left | KeyCode::Char('h')) {
            return SessionsEffect::Back;
        }

        match code {
            KeyCode::Char('?') => {
                self.help = true;
                SessionsEffect::None
            }
            KeyCode::Char('/') => {
                self.searching = true;
                self.notice = None;
                SessionsEffect::None
            }
            KeyCode::Char('a') => {
                self.filter.directory = if self.filter.directory.is_some() {
                    None
                } else {
                    Some(self.cwd.clone())
                };
                self.filter.limit_per_account = DEFAULT_SESSION_LIMIT;
                self.set_loading();
                SessionsEffect::Reload
            }
            KeyCode::Char('c') => self.clear_scope(),
            KeyCode::Char('m') => self.load_more(),
            KeyCode::Char('r') => {
                self.set_loading();
                SessionsEffect::Reload
            }
            KeyCode::Home => {
                self.cursor = 0;
                SessionsEffect::None
            }
            KeyCode::End => {
                self.cursor = self.display_rows().len().saturating_sub(1);
                SessionsEffect::None
            }
            KeyCode::Down | KeyCode::Char('j') => {
                let len = self.display_rows().len();
                if len > 0 && self.cursor + 1 < len {
                    self.cursor += 1;
                }
                SessionsEffect::None
            }
            KeyCode::Up | KeyCode::Char('k') => {
                self.cursor = self.cursor.saturating_sub(1);
                SessionsEffect::None
            }
            KeyCode::Enter | KeyCode::Char(' ') => {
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
                    _ => SessionsEffect::None,
                }
            }
            _ => SessionsEffect::None,
        }
    }

    fn handle_search_key(&mut self, code: KeyCode, modifiers: KeyModifiers) -> SessionsEffect {
        match code {
            KeyCode::Esc => {
                self.searching = false;
                self.query.clear();
                self.clamp_cursor();
                return SessionsEffect::None;
            }
            KeyCode::Enter => {
                self.searching = false;
                let rows = self.display_rows();
                if let Some(first_session) = rows
                    .iter()
                    .position(|r| matches!(r, DisplayRow::Session(_)))
                {
                    self.cursor = first_session;
                } else {
                    self.clamp_cursor();
                }
                return SessionsEffect::None;
            }
            _ => {}
        }
        if self.query.handle_key(code, modifiers) == TextKeyOutcome::Changed {
            self.cursor = 0;
        }
        SessionsEffect::None
    }
}
