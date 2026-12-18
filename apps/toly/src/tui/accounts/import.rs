//! The checklist that imports the logins of the CLIs installed on this computer.

use super::modes::provider_display_name;
use super::view::{AccountsFrame, fit_with_pad, rule_heading};
use crate::ops::import::{ImportCandidate, ImportSource};
use crate::tui::accounts::{AccountsEffect, AccountsState};
use crate::tui::theme::{Theme, ThemeRole};
use crate::tui::view::{
    BodyTracks, FooterBehavior, ResponsiveShellSpec, SELECTION_PREFIX, ShellHints, ShellStatus,
    SpanningBands, TrackOrder, UNSELECTED_PREFIX, action_line, fit_cells, group_gap,
    render_responsive_shell, wrap_cells,
};
use crossterm::event::{KeyCode, KeyModifiers};
use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::style::Modifier;
use ratatui::text::{Line, Span};
use ratatui::widgets::{Paragraph, Wrap};
use toly_core::ProviderKind;

/// Full-width discovery table threshold (matches Section 6 `200x55` layout).
const FULL_DISCOVERY_RIGHT_WIDTH: usize = 96;

/// What a key did to the checklist.
#[derive(Debug, PartialEq, Eq)]
pub(in crate::tui) enum Picked {
    Open,
    /// The checklist stays open; the text says why nothing was imported.
    Refused(&'static str),
    Cancelled,
    Import(Vec<ProviderKind>),
}

#[derive(Debug, PartialEq, Eq)]
pub(in crate::tui) enum FormPicked {
    Picked(Picked),
    AddAccount,
}

/// Focusable rows when running in the Accounts form mode.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::tui) enum FormRow {
    Submit,
    Candidate(usize),
    AddAccount,
    Cancel,
}

impl FormRow {
    const fn verb(self) -> &'static str {
        match self {
            Self::Submit => "Import",
            Self::Candidate(_) => "Toggle",
            Self::AddAccount => "Add",
            Self::Cancel => "Cancel",
        }
    }
}

/// A line of the checklist.
#[derive(Debug, Clone)]
pub(in crate::tui) struct Item {
    pub(in crate::tui) candidate: ImportCandidate,
    pub(in crate::tui) marked: bool,
}

/// The open checklist. There is one line for each installed CLI.
#[derive(Debug, Clone, Default)]
pub(in crate::tui) struct ImportList {
    /// Absent until the computer has been looked at.
    pub(in crate::tui) items: Option<Vec<Item>>,
    cursor: usize,
    /// Accounts form mode adds `Import selected (N)`, `Add account`, `Cancel`, and `Ctrl-G`.
    #[allow(dead_code)]
    form_mode: bool,
}

impl ImportList {
    /// Creates an import checklist in Accounts form mode.
    pub(in crate::tui) fn for_accounts() -> Self {
        Self {
            items: None,
            cursor: 0,
            form_mode: true,
        }
    }

    /// Shows what was found, marking what brings a login and replaces none.
    pub(in crate::tui) fn found(&mut self, candidates: Vec<ImportCandidate>) {
        self.cursor = 0;
        self.items = Some(
            candidates
                .into_iter()
                .map(|candidate| Item {
                    marked: !candidate.replaces_login
                        && matches!(
                            candidate.source,
                            ImportSource::Files(_) | ImportSource::Export
                        ),
                    candidate,
                })
                .collect(),
        );
    }

    /// Whether the computer was looked at and holds nothing that can be marked.
    #[allow(dead_code)]
    pub(in crate::tui) fn has_nothing_to_import(&self) -> bool {
        self.items.as_ref().is_some_and(|items| {
            items
                .iter()
                .all(|item| !item.candidate.source.can_be_imported())
        })
    }

    pub(in crate::tui) fn marked_count(&self) -> usize {
        self.items
            .as_ref()
            .map_or(0, |items| items.iter().filter(|item| item.marked).count())
    }

    fn form_rows(&self) -> Vec<FormRow> {
        let mut rows = Vec::new();
        if let Some(items) = &self.items {
            if items
                .iter()
                .any(|item| item.candidate.source.can_be_imported())
            {
                rows.push(FormRow::Submit);
            }
            for idx in 0..items.len() {
                rows.push(FormRow::Candidate(idx));
            }
        }
        rows.push(FormRow::AddAccount);
        rows.push(FormRow::Cancel);
        rows
    }

    pub(in crate::tui) fn selected_form_row(&self) -> FormRow {
        let rows = self.form_rows();
        rows.get(self.cursor.min(rows.len().saturating_sub(1)))
            .copied()
            .unwrap_or(FormRow::Cancel)
    }

    fn submit_marked(&self) -> Picked {
        let Some(items) = &self.items else {
            return Picked::Refused("Still looking for installed CLIs.");
        };
        let marked: Vec<_> = items
            .iter()
            .filter(|item| item.marked)
            .map(|item| item.candidate.provider)
            .collect();
        // The command reads an empty choice as every provider.
        if marked.is_empty() {
            return Picked::Refused("Mark at least one with Space.");
        }
        Picked::Import(marked)
    }

    /// Key handler preserved for Welcome compatibility.
    #[allow(dead_code)]
    pub(in crate::tui) fn handle_key(&mut self, code: KeyCode) -> Picked {
        if self.form_mode {
            return match self.handle_form_key(code, KeyModifiers::NONE) {
                FormPicked::Picked(picked) => picked,
                FormPicked::AddAccount => Picked::Open,
            };
        }
        if matches!(code, KeyCode::Esc | KeyCode::Char('q')) {
            return Picked::Cancelled;
        }
        let Some(items) = self.items.as_mut().filter(|items| !items.is_empty()) else {
            return Picked::Open;
        };
        let count = items.len();
        match code {
            KeyCode::Down | KeyCode::Char('j') => self.cursor = (self.cursor + 1) % count,
            KeyCode::Up | KeyCode::Char('k') => self.cursor = (self.cursor + count - 1) % count,
            KeyCode::Char(' ') => {
                let item = &mut items[self.cursor];
                if item.candidate.source.can_be_imported() {
                    item.marked = !item.marked;
                }
            }
            KeyCode::Enter => return self.submit_marked(),
            _ => {}
        }
        Picked::Open
    }

    /// Key handler for Accounts Import form mode (`Import selected`, `Add account`, `Ctrl-G`).
    pub(in crate::tui) fn handle_form_key(
        &mut self,
        code: KeyCode,
        modifiers: KeyModifiers,
    ) -> FormPicked {
        if modifiers.contains(KeyModifiers::CONTROL) {
            return if code == KeyCode::Char('g') {
                FormPicked::Picked(self.submit_marked())
            } else {
                FormPicked::Picked(Picked::Open)
            };
        }
        if matches!(code, KeyCode::Esc | KeyCode::Char('q')) {
            return FormPicked::Picked(Picked::Cancelled);
        }
        let rows = self.form_rows();
        let count = rows.len();
        let row = self.selected_form_row();
        match code {
            KeyCode::Down | KeyCode::Tab | KeyCode::Char('j') => {
                self.cursor = (self.cursor + 1) % count;
            }
            KeyCode::Up | KeyCode::BackTab | KeyCode::Char('k') => {
                self.cursor = (self.cursor + count - 1) % count;
            }
            KeyCode::Char(' ') => {
                if let FormRow::Candidate(idx) = row
                    && let Some(items) = &mut self.items
                    && let Some(item) = items.get_mut(idx)
                    && item.candidate.source.can_be_imported()
                {
                    item.marked = !item.marked;
                }
            }
            KeyCode::Enter => match row {
                FormRow::Submit => return FormPicked::Picked(self.submit_marked()),
                FormRow::Candidate(idx) => {
                    if let Some(items) = &mut self.items
                        && let Some(item) = items.get_mut(idx)
                        && item.candidate.source.can_be_imported()
                    {
                        item.marked = !item.marked;
                    }
                }
                FormRow::AddAccount => return FormPicked::AddAccount,
                FormRow::Cancel => return FormPicked::Picked(Picked::Cancelled),
            },
            _ => {}
        }
        FormPicked::Picked(Picked::Open)
    }
}

/// What importing the line would do, in words.
fn outcome(candidate: &ImportCandidate) -> String {
    if candidate.replaces_login {
        return "replaces saved toly login (unchecked for safety)".to_owned();
    }
    match candidate.source {
        ImportSource::Files(1) => "found 1 auth file — copies into toly profile".to_owned(),
        ImportSource::Files(count) => {
            format!("found {count} auth files — copies into toly profile")
        }
        ImportSource::Export => "CLI exports credentials — copies into toly profile".to_owned(),
        ImportSource::Nothing => "no local login — registers profile, log in later".to_owned(),
        ImportSource::Registered => "already imported in toly".to_owned(),
        ImportSource::NameTaken(owner) => format!("profile name already used by {owner}"),
    }
}

fn short_result(candidate: &ImportCandidate) -> String {
    if candidate.replaces_login {
        return "Replaces saved login".to_owned();
    }
    match candidate.source {
        ImportSource::Files(_) | ImportSource::Export => "Login found".to_owned(),
        ImportSource::Nothing => "No local login".to_owned(),
        ImportSource::Registered => "Already imported".to_owned(),
        ImportSource::NameTaken(owner) => format!("Name used by {owner}"),
    }
}

fn host_login_cell(candidate: &ImportCandidate) -> &'static str {
    match candidate.source {
        ImportSource::Files(_) | ImportSource::Export => "Found",
        ImportSource::Nothing => "None",
        ImportSource::Registered | ImportSource::NameTaken(_) => "Present",
    }
}

fn saved_profile_cell(candidate: &ImportCandidate) -> &'static str {
    if candidate.replaces_login {
        "Present"
    } else if matches!(
        candidate.source,
        ImportSource::Registered | ImportSource::NameTaken(_)
    ) {
        "Registered"
    } else {
        "None"
    }
}

fn effect_cell(candidate: &ImportCandidate) -> String {
    if candidate.replaces_login {
        return "Replace saved login".to_owned();
    }
    match candidate.source {
        ImportSource::Files(_) | ImportSource::Export => "Copy into profile".to_owned(),
        ImportSource::Nothing => "Register, log in later".to_owned(),
        ImportSource::Registered => "Skip (already imported)".to_owned(),
        ImportSource::NameTaken(owner) => format!("Skip (name used by {owner})"),
    }
}

impl AccountsFrame<'_> {
    pub(super) fn render_import(&self, frame: &mut Frame<'_>, area: Rect, list: &ImportList) {
        let selected = list.selected_form_row();
        let status_text = self.state.notice.as_deref().or(self.status);
        let status = status_text.map(|text| ShellStatus {
            text,
            role: ThemeRole::Attention,
        });
        let spec = ResponsiveShellSpec {
            title: "Accounts / Import",
            title_right: None,
            context: "Local login discovery",
            selected_action: Some(selected.verb()),
            hints: ShellHints {
                esc_label: Some("Cancel"),
                menu: false,
                help: false,
                secondary: &[("Ctrl-G", "Import"), ("Space", "Mark")],
                override_mode: None,
            },
            status,
            tracks: BodyTracks::TwoTracks(TrackOrder::NarrowerFirst),
            bands: SpanningBands::default(),
            footer: FooterBehavior::Responsive { content_rows: 16 },
        };
        let Some(regions) = render_responsive_shell(frame, area, &spec, self.theme) else {
            return;
        };

        let left_area = regions.tracks.map_or(regions.primary, |t| t.left);
        let left_w = usize::from(left_area.width);
        let left_lines = self.build_import_left_lines(list, left_w, regions.tracks.is_none());
        let left_vis: Vec<Line<'static>> = left_lines
            .into_iter()
            .take(usize::from(left_area.height))
            .collect();
        frame.render_widget(Paragraph::new(left_vis), left_area);

        if let Some(tracks) = regions.tracks {
            let right_w = usize::from(tracks.right.width);
            let right_lines = self.build_import_right_lines(list, right_w);
            let right_vis: Vec<Line<'static>> = right_lines
                .into_iter()
                .take(usize::from(tracks.right.height))
                .collect();
            frame.render_widget(Paragraph::new(right_vis), tracks.right);
        }
    }

    fn build_import_left_lines(
        &self,
        list: &ImportList,
        width: usize,
        single_column: bool,
    ) -> Vec<Line<'static>> {
        let mut lines = Vec::new();
        for chunk in wrap_cells(
            "Copies credentials into isolated toly profiles. Original CLI logins stay untouched.",
            width.saturating_sub(2),
        ) {
            lines.push(Line::styled(
                format!("{UNSELECTED_PREFIX}{chunk}"),
                self.theme.role(ThemeRole::Supporting),
            ));
        }
        lines.push(group_gap());

        let focused = list.selected_form_row();
        match &list.items {
            None => {
                lines.push(Line::styled(
                    format!("{UNSELECTED_PREFIX}Looking for installed CLIs..."),
                    self.theme.role(ThemeRole::Ink),
                ));
            }
            Some(items) if items.is_empty() => {
                for text in [
                    "No supported agent CLI was found on this computer.",
                    "Install claude, codex, copilot, agy or opencode, or add an account manually.",
                ] {
                    for chunk in wrap_cells(text, width.saturating_sub(2)) {
                        lines.push(Line::styled(
                            format!("{UNSELECTED_PREFIX}{chunk}"),
                            self.theme.role(ThemeRole::Ink),
                        ));
                    }
                }
            }
            Some(items) => {
                self.append_import_candidates(
                    &mut lines,
                    list,
                    items,
                    focused,
                    width,
                    single_column,
                );
            }
        }

        lines.push(group_gap());
        lines.push(action_line(
            self.theme,
            focused == FormRow::AddAccount,
            "Add account manually",
            width,
        ));
        lines.push(action_line(
            self.theme,
            focused == FormRow::Cancel,
            "Cancel",
            width,
        ));
        lines
    }

    fn append_import_candidates(
        &self,
        lines: &mut Vec<Line<'static>>,
        list: &ImportList,
        items: &[Item],
        focused: FormRow,
        width: usize,
        single_column: bool,
    ) {
        let any_importable = items
            .iter()
            .any(|item| item.candidate.source.can_be_imported());
        if any_importable {
            let here = focused == FormRow::Submit;
            let prefix = if here {
                SELECTION_PREFIX
            } else {
                UNSELECTED_PREFIX
            };
            let label = format!("Import selected ({})", list.marked_count());
            let style = if here {
                self.theme.role(ThemeRole::Selection)
            } else {
                self.theme
                    .role(ThemeRole::Action)
                    .add_modifier(Modifier::BOLD)
            };
            lines.push(Line::styled(
                format!("{prefix}{}", fit_cells(&label, width.saturating_sub(2))),
                style,
            ));
            lines.push(group_gap());
        }

        for (idx, item) in items.iter().enumerate() {
            let here = focused == FormRow::Candidate(idx);
            let prefix = if here {
                SELECTION_PREFIX
            } else {
                UNSELECTED_PREFIX
            };
            let candidate = &item.candidate;
            let mark = match (candidate.source.can_be_imported(), item.marked) {
                (false, _) => " ",
                (true, true) => "●",
                (true, false) => "○",
            };
            let provider_name = provider_display_name(candidate.provider);
            let row_text = if single_column {
                format!(
                    "{mark} {}  {}",
                    fit_with_pad(provider_name, 12),
                    outcome(candidate)
                )
            } else {
                format!(
                    "{mark} {}  {}",
                    fit_with_pad(provider_name, 12),
                    candidate.id
                )
            };
            let style = if here {
                self.theme.role(ThemeRole::Selection)
            } else if candidate.replaces_login {
                self.theme.role(ThemeRole::Failure)
            } else if candidate.source.can_be_imported() {
                self.theme.role(ThemeRole::Ink)
            } else {
                self.theme.role(ThemeRole::Supporting)
            };
            lines.push(Line::styled(
                format!("{prefix}{}", fit_cells(&row_text, width.saturating_sub(2))),
                style,
            ));
            if !single_column && !candidate.source.can_be_imported() {
                lines.push(Line::styled(
                    format!(
                        "    {}",
                        fit_cells(&short_result(candidate), width.saturating_sub(4))
                    ),
                    self.theme.role(ThemeRole::Supporting),
                ));
            }
        }
    }

    fn build_import_right_lines(&self, list: &ImportList, width: usize) -> Vec<Line<'static>> {
        let mut lines = Vec::new();
        let Some(items) = &list.items else {
            lines.push(rule_heading("Discovered logins", width, self.theme));
            lines.push(group_gap());
            lines.push(Line::styled(
                "Scanning home directory and PATH...",
                self.theme.role(ThemeRole::Supporting),
            ));
            return lines;
        };

        if items.is_empty() {
            lines.push(rule_heading("Discovered logins", width, self.theme));
            lines.push(group_gap());
            for chunk in wrap_cells(
                "No existing agent logins were found. Choose Add account manually to create an isolated profile.",
                width,
            ) {
                lines.push(Line::styled(chunk, self.theme.role(ThemeRole::Supporting)));
            }
            return lines;
        }

        if width >= FULL_DISCOVERY_RIGHT_WIDTH {
            self.append_full_discovery_table(&mut lines, items, width);
        } else {
            self.append_compact_discovery_table(&mut lines, items, width);
        }
        lines.push(group_gap());
        self.append_selected_import_summary(&mut lines, items, width);
        lines
    }

    fn append_full_discovery_table(
        &self,
        lines: &mut Vec<Line<'static>>,
        items: &[Item],
        width: usize,
    ) {
        lines.push(rule_heading("Discovery results", width, self.theme));
        let c1 = 14usize;
        let c2 = 18usize;
        let c3 = 12usize;
        let c4 = 15usize;
        let c5 = width.saturating_sub(c1 + c2 + c3 + c4 + 8).max(16);
        lines.push(Line::styled(
            format!(
                "{}  {}  {}  {}  {}",
                fit_with_pad("Provider", c1),
                fit_with_pad("Destination", c2),
                fit_with_pad("Host login", c3),
                fit_with_pad("Saved profile", c4),
                fit_with_pad("Import effect", c5),
            ),
            self.theme.role(ThemeRole::Supporting),
        ));
        for item in items {
            let c = &item.candidate;
            let effect_role = if c.replaces_login {
                ThemeRole::Failure
            } else if c.source.can_be_imported() {
                ThemeRole::Ink
            } else {
                ThemeRole::Supporting
            };
            lines.push(Line::from(vec![
                Span::styled(
                    format!("{}  ", fit_with_pad(provider_display_name(c.provider), c1)),
                    self.theme.role(ThemeRole::Ink),
                ),
                Span::styled(
                    format!("{}  ", fit_with_pad(c.id.as_str(), c2)),
                    self.theme.role(ThemeRole::Ink),
                ),
                Span::styled(
                    format!("{}  ", fit_with_pad(host_login_cell(c), c3)),
                    self.theme.role(ThemeRole::Supporting),
                ),
                Span::styled(
                    format!("{}  ", fit_with_pad(saved_profile_cell(c), c4)),
                    self.theme.role(if c.replaces_login {
                        ThemeRole::Attention
                    } else {
                        ThemeRole::Supporting
                    }),
                ),
                Span::styled(
                    fit_with_pad(&effect_cell(c), c5),
                    self.theme.role(effect_role),
                ),
            ]));
        }
    }

    fn append_compact_discovery_table(
        &self,
        lines: &mut Vec<Line<'static>>,
        items: &[Item],
        width: usize,
    ) {
        lines.push(rule_heading("Discovered logins", width, self.theme));
        let c1 = 13usize;
        let c2 = 15usize;
        let c3 = width.saturating_sub(c1 + c2 + 4).max(14);
        lines.push(Line::styled(
            format!(
                "{}  {}  {}",
                fit_with_pad("Provider", c1),
                fit_with_pad("Destination", c2),
                fit_with_pad("Result", c3),
            ),
            self.theme.role(ThemeRole::Supporting),
        ));
        for item in items {
            let c = &item.candidate;
            let res_role = if c.replaces_login {
                ThemeRole::Failure
            } else if c.source.can_be_imported() {
                ThemeRole::Ink
            } else {
                ThemeRole::Supporting
            };
            lines.push(Line::from(vec![
                Span::styled(
                    format!("{}  ", fit_with_pad(provider_display_name(c.provider), c1)),
                    self.theme.role(ThemeRole::Ink),
                ),
                Span::styled(
                    format!("{}  ", fit_with_pad(c.id.as_str(), c2)),
                    self.theme.role(ThemeRole::Ink),
                ),
                Span::styled(
                    fit_with_pad(&short_result(c), c3),
                    self.theme.role(res_role),
                ),
            ]));
        }
    }

    fn append_selected_import_summary(
        &self,
        lines: &mut Vec<Line<'static>>,
        items: &[Item],
        width: usize,
    ) {
        lines.push(rule_heading("Selected for import", width, self.theme));
        let marked: Vec<&Item> = items.iter().filter(|item| item.marked).collect();
        if marked.is_empty() {
            lines.push(Line::styled(
                "No logins selected yet. Press Space on a candidate to mark it.",
                self.theme.role(ThemeRole::Supporting),
            ));
        } else {
            let names: Vec<&str> = marked
                .iter()
                .map(|item| item.candidate.id.as_str())
                .collect();
            for chunk in wrap_cells(
                &format!("Credentials will be copied into: {}.", names.join(", ")),
                width,
            ) {
                lines.push(Line::styled(chunk, self.theme.role(ThemeRole::Ink)));
            }
        }
        let unsafe_names: Vec<&str> = items
            .iter()
            .filter(|item| item.candidate.replaces_login && !item.marked)
            .map(|item| item.candidate.id.as_str())
            .collect();
        if !unsafe_names.is_empty() {
            for chunk in wrap_cells(
                &format!(
                    "Unchecked for safety (replaces saved login): {}. Mark explicitly to overwrite.",
                    unsafe_names.join(", ")
                ),
                width,
            ) {
                lines.push(Line::styled(chunk, self.theme.role(ThemeRole::Attention)));
            }
        }
    }
}

/// Draws the Welcome checklist; `otherwise` says what to do when no CLI is installed.
#[allow(dead_code)]
pub(in crate::tui) fn render_list(
    theme: &Theme,
    list: &ImportList,
    frame: &mut Frame<'_>,
    area: Rect,
    otherwise: &'static str,
) {
    let mut lines = vec![
        Line::styled("Import accounts from installed CLIs", theme.heading()),
        Line::styled(
            "Copies credentials into isolated toly profiles. Original CLI logins stay untouched.",
            theme.muted(),
        ),
        Line::raw(""),
    ];
    match &list.items {
        None => lines.push(Line::raw("Looking for installed CLIs...")),
        Some(items) if items.is_empty() => lines.extend([
            Line::raw("No supported agent CLI was found on this computer."),
            Line::raw(
                "toly works with claude, codex, copilot, agy and opencode: install one first.",
            ),
            Line::raw(otherwise),
        ]),
        Some(items) => {
            lines.extend(items.iter().enumerate().map(|(index, item)| {
                let here = index == list.cursor;
                let candidate = &item.candidate;
                let mark = match (candidate.source.can_be_imported(), item.marked) {
                    (false, _) => " ",
                    (true, true) => "●",
                    (true, false) => "○",
                };
                let line = Line::raw(format!(
                    "{} {mark} {:<10}{}",
                    if here { "▸" } else { " " },
                    candidate.provider.to_string(),
                    outcome(candidate)
                ));
                if here {
                    line.style(theme.selected())
                } else if candidate.replaces_login {
                    line.style(theme.danger())
                } else if candidate.source.can_be_imported() {
                    line
                } else {
                    line.style(theme.muted())
                }
            }));
            lines.push(Line::raw(""));
            if let Some(item) = items.get(list.cursor) {
                lines.push(Line::raw(format!(
                    "  profile  {}  (separate from your host CLI login)",
                    item.candidate.id
                )));
            }
        }
    }
    frame.render_widget(Paragraph::new(lines).wrap(Wrap { trim: false }), area);
}

impl AccountsState {
    /// Opens the checklist of logins to import.
    pub(in crate::tui) fn start_import(&mut self) -> AccountsEffect {
        self.detail = None;
        self.notice = None;
        self.import = Some(ImportList::for_accounts());
        AccountsEffect::ReadImport
    }

    /// A key given to the open checklist, which every key is while it is open.
    pub(in crate::tui::accounts) fn handle_import_key(
        &mut self,
        code: KeyCode,
        modifiers: KeyModifiers,
    ) -> AccountsEffect {
        let Some(list) = &mut self.import else {
            return AccountsEffect::None;
        };
        match list.handle_form_key(code, modifiers) {
            FormPicked::Picked(Picked::Open) => {
                self.notice = None;
                AccountsEffect::None
            }
            FormPicked::Picked(Picked::Refused(why)) => {
                self.notice = Some(why.to_owned());
                AccountsEffect::None
            }
            FormPicked::Picked(Picked::Cancelled) => {
                self.import = None;
                self.notice = None;
                AccountsEffect::None
            }
            FormPicked::AddAccount => {
                self.import = None;
                self.start_add()
            }
            FormPicked::Picked(Picked::Import(providers)) => {
                self.import = None;
                AccountsEffect::Import(providers)
            }
        }
    }

    /// Shows what was found in the open checklist.
    pub(in crate::tui) fn set_import_candidates(&mut self, candidates: Vec<ImportCandidate>) {
        if let Some(list) = &mut self.import {
            list.found(candidates);
        }
    }
}
