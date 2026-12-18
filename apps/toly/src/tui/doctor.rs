//! The doctor screen: what `toly doctor` finds, problems first, and what can be done
//! about each. It changes nothing.

#[cfg(test)]
mod tests;
mod view;

use crate::doctor::{CheckItem, CheckLevel};
use crossterm::event::{KeyCode, KeyModifiers};
use std::cell::Cell;
use std::time::Instant;

pub(super) use view::DoctorFrame;

/// Lines scrolled by `PageUp` / `PageDown` inside the detail pane.
const DETAIL_PAGE_STEP: usize = 5;

/// Where a finding goes in the list: what is broken first.
const fn rank(level: CheckLevel) -> u8 {
    match level {
        CheckLevel::Error => 0,
        CheckLevel::Warn => 1,
        CheckLevel::Ok => 2,
    }
}

/// Which pane currently receives `j`/`k` and arrow keys.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(super) enum DoctorFocus {
    #[default]
    List,
    Detail,
}

/// What a key on this screen asks the event loop to do.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum DoctorEffect {
    None,
    /// Return to the home.
    Back,
    Quit,
    /// Run the checks again.
    Check,
}

/// What the user has chosen on the doctor screen.
#[derive(Debug, Clone, Default)]
pub(super) struct DoctorState {
    /// Absent until the checks have run.
    findings: Option<Vec<CheckItem>>,
    line: usize,
    focus: DoctorFocus,
    detail_scroll: Cell<usize>,
    /// Last rendered maximum vertical scroll offset for the selected finding's detail pane.
    detail_max_scroll: Cell<Option<usize>>,
    updated_at: Option<Instant>,
    refreshing: bool,
    passed_expanded: bool,
    help: bool,
}

/// What a visible list row in Doctor represents.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum DoctorRow<'a> {
    Item(&'a CheckItem),
    PassedToggle(usize),
}

impl DoctorState {
    /// Opens the screen, keeping any cached findings visible while refreshing in the background.
    pub(super) fn open(&mut self) {
        self.help = false;
        self.focus = DoctorFocus::List;
        self.refreshing = true;
    }

    pub(in crate::tui) const fn captures_digits(&self) -> bool {
        self.help
    }

    #[cfg(test)]
    pub(in crate::tui) const fn has_findings(&self) -> bool {
        self.findings.is_some()
    }

    /// Visible list rows in reading order: problems, collapsible passed summary, then passed items if expanded.
    pub(super) fn visible_rows(&self) -> Vec<DoctorRow<'_>> {
        let Some(findings) = self.findings.as_deref() else {
            return Vec::new();
        };
        let mut rows = Vec::new();
        let mut passed_count = 0usize;
        for item in findings {
            if item.level == CheckLevel::Ok {
                passed_count += 1;
            } else {
                rows.push(DoctorRow::Item(item));
            }
        }
        if passed_count > 0 {
            rows.push(DoctorRow::PassedToggle(passed_count));
            if self.passed_expanded {
                for item in findings.iter().filter(|item| item.level == CheckLevel::Ok) {
                    rows.push(DoctorRow::Item(item));
                }
            }
        }
        rows
    }

    /// Finding displayed in the detail pane for the current selection.
    pub(super) fn selected_finding(&self) -> Option<&CheckItem> {
        let findings = self.findings.as_deref()?;
        match self.visible_rows().get(self.line).copied() {
            Some(DoctorRow::Item(item)) => Some(item),
            Some(DoctorRow::PassedToggle(_)) | None => findings.first(),
        }
    }

    /// Shows the findings of a check, from the first problem, preserving selection across refreshes.
    pub(super) fn show(&mut self, mut findings: Vec<CheckItem>) {
        enum PrevSelection {
            Item(String, String),
            PassedToggle,
        }
        let prev = match self.visible_rows().get(self.line).copied() {
            Some(DoctorRow::Item(item)) => Some(PrevSelection::Item(
                item.subject.clone(),
                item.message.clone(),
            )),
            Some(DoctorRow::PassedToggle(_)) => Some(PrevSelection::PassedToggle),
            None => None,
        };
        // The sort is stable, so each level keeps the order of the checks.
        findings.sort_by_key(|finding| rank(finding.level));
        let had_findings = self.findings.is_some();
        self.findings = Some(findings);
        let rows = self.visible_rows();
        let next_line = match prev {
            Some(PrevSelection::Item(subject, message)) => rows
                .iter()
                .position(|row| {
                    matches!(
                        row,
                        DoctorRow::Item(item) if item.subject == subject && item.message == message
                    )
                })
                .unwrap_or(0),
            Some(PrevSelection::PassedToggle) => rows
                .iter()
                .position(|row| matches!(row, DoctorRow::PassedToggle(_)))
                .unwrap_or(0),
            None => 0,
        };
        if next_line != self.line || !had_findings {
            self.line = next_line;
            self.reset_detail_scroll();
        }
        self.updated_at = Some(Instant::now());
        self.refreshing = false;
    }

    fn reset_detail_scroll(&mut self) {
        self.detail_scroll.set(0);
        self.detail_max_scroll.set(None);
    }

    fn select_line(&mut self, next: usize) {
        if next != self.line {
            self.line = next;
            self.reset_detail_scroll();
        }
    }

    fn scroll_detail_down(&mut self, rows: usize) {
        let next = self.detail_scroll.get().saturating_add(rows);
        self.detail_scroll.set(
            self.detail_max_scroll
                .get()
                .map_or(next, |max| next.min(max)),
        );
    }

    fn scroll_detail_up(&mut self, rows: usize) {
        let current = self
            .detail_max_scroll
            .get()
            .map_or(self.detail_scroll.get(), |max| {
                self.detail_scroll.get().min(max)
            });
        self.detail_scroll.set(current.saturating_sub(rows));
    }

    /// Handles one key.
    pub(super) fn handle_key(&mut self, code: KeyCode, modifiers: KeyModifiers) -> DoctorEffect {
        if modifiers.contains(KeyModifiers::CONTROL) {
            return if code == KeyCode::Char('c') {
                DoctorEffect::Quit
            } else {
                DoctorEffect::None
            };
        }
        if self.help {
            self.help = !(matches!(code, KeyCode::Char('?' | 'q') | KeyCode::Esc));
            return DoctorEffect::None;
        }
        if code == KeyCode::Char('q') {
            return DoctorEffect::Quit;
        }
        let rows = self.visible_rows();
        let last = rows.len().saturating_sub(1);
        let on_toggle = matches!(rows.get(self.line), Some(DoctorRow::PassedToggle(_)));
        match code {
            KeyCode::Char('?') => self.help = true,
            KeyCode::Esc | KeyCode::Left | KeyCode::Char('h') => match self.focus {
                DoctorFocus::Detail => self.focus = DoctorFocus::List,
                DoctorFocus::List => return DoctorEffect::Back,
            },
            KeyCode::Right | KeyCode::Char('l') | KeyCode::Enter => {
                if code == KeyCode::Enter && self.focus == DoctorFocus::List && on_toggle {
                    self.passed_expanded = !self.passed_expanded;
                    return DoctorEffect::None;
                }
                if self.focus == DoctorFocus::List {
                    self.focus = DoctorFocus::Detail;
                }
            }
            KeyCode::Char('r') => {
                self.refreshing = true;
                return DoctorEffect::Check;
            }
            KeyCode::Tab | KeyCode::BackTab => {
                self.focus = match self.focus {
                    DoctorFocus::List => DoctorFocus::Detail,
                    DoctorFocus::Detail => DoctorFocus::List,
                };
            }
            KeyCode::PageDown => self.scroll_detail_down(DETAIL_PAGE_STEP),
            KeyCode::PageUp => self.scroll_detail_up(DETAIL_PAGE_STEP),
            KeyCode::Char('J') => self.scroll_detail_down(1),
            KeyCode::Char('K') => self.scroll_detail_up(1),
            KeyCode::Down | KeyCode::Char('j') => match self.focus {
                DoctorFocus::List => self.select_line((self.line + 1).min(last)),
                DoctorFocus::Detail => self.scroll_detail_down(1),
            },
            KeyCode::Up | KeyCode::Char('k') => match self.focus {
                DoctorFocus::List => self.select_line(self.line.saturating_sub(1)),
                DoctorFocus::Detail => self.scroll_detail_up(1),
            },
            KeyCode::Home => match self.focus {
                DoctorFocus::List => self.select_line(0),
                DoctorFocus::Detail => self.detail_scroll.set(0),
            },
            KeyCode::End => match self.focus {
                DoctorFocus::List => self.select_line(last),
                DoctorFocus::Detail => self.detail_scroll.set(usize::MAX),
            },
            _ => {}
        }
        DoctorEffect::None
    }
}
