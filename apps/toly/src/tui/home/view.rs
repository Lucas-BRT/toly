//! Drawing Launch, Menu, and Help inside the shared terminal shell (`80x24`, `120x40`, `200x55`).

use super::herd::LaunchSprite;
use super::model::{Action, Entry, HomeModel, LaunchDecision, provider_display_name};
use super::{EXPAND_ALL_WINDOWS_LIMIT, HomeState, LaunchFocus};
use crate::run::decision::SelectionReason;
use crate::tui::quota::metric_window_label;
use crate::tui::theme::{Theme, ThemeRole};
use crate::tui::view::{
    AccountTableCols, BodyTracks, FooterBehavior, ResponsiveShellSpec, ShellHints, ShellStatus,
    SpanningBands, TABLE_AGE_MIN_WIDTH, TWO_TRACK_MIN_WIDTH, action_line, action_prefix,
    display_width, draws_armadillos, fit_cells, fit_path_cells, fit_right, group_gap,
    render_responsive_shell, thin_meter_spans, truncate_project_line, wrap_cells,
};
use chrono::{DateTime, Local, TimeDelta, Utc};
use ratatui::Frame;
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::style::Modifier;
use ratatui::text::{Line, Span};
use ratatui::widgets::Paragraph;
use std::time::Duration;
use toly_core::{AccountHealth, ModelBucket, ProviderKind, QuotaWindow};
use toly_mascot::{ColorMode, Mascot};

/// Blank columns separating Launch text from the right-side mascot.
const MASCOT_GUTTER: usize = 2;
/// Minimum headline width reserved beside the mascot.
const MIN_HERO_TEXT_WIDTH: usize = 24;
/// Minimum rows needed before drawing top/bottom scroll indicators.
const MIN_INDICATOR_ROWS: usize = 3;
/// Minimum/maximum width of the label column in Menu search results.
const MENU_LABEL_MIN_WIDTH: usize = 28;
const MENU_LABEL_MAX_WIDTH: usize = 44;
/// Width of the key column in the Help view.
const HELP_KEY_WIDTH: usize = 16;
/// Minimum terminal width (`100`) for the two-column Launch layout.
const WIDE_LAUNCH_MIN_WIDTH: u16 = TWO_TRACK_MIN_WIDTH;
/// Target proportion (%) of body height allocated to the Launch top band.
const TOP_BAND_PERCENT: u16 = 30;
/// Maximum rows allocated to the Launch top band on tall terminals.
const MAX_TOP_BAND_ROWS: u16 = 16;
/// Minimum rows kept for the bottom Accounts/Recent section when splitting vertically.
const MIN_BOTTOM_SECTION_ROWS: u16 = 10;
/// Blank gutter between Accounts and Recent sessions columns.
const BOTTOM_GUTTER: u16 = 4;
/// Canonical length of a hyphenated 8-4-4-4-12 UUID string.
const UUID_LEN: usize = 36;
/// Prefix length shown when replacing a raw UUID session title.
const UUID_PREFIX_LEN: usize = 8;
/// Width of the quota meter in compact Launch quota summary.
const COMPACT_QUOTA_METER_WIDTH: usize = 10;

/// Everything one frame of Launch / Menu / Help is drawn from.
pub(in crate::tui) struct HomeFrame<'a> {
    pub(in crate::tui) state: &'a HomeState,
    pub(in crate::tui) model: &'a HomeModel,
    pub(in crate::tui) theme: &'a Theme,
    pub(in crate::tui) mascot: Mascot,
    /// Where routing is being asked from.
    pub(in crate::tui) project: &'a str,
    /// Progress or result of a background probe or operation.
    pub(in crate::tui) status: Option<&'a str>,
    /// Time since the interface opened, which arrival/idle motion follows.
    pub(in crate::tui) elapsed: Duration,
}

impl HomeFrame<'_> {
    fn effective_mascot(&self) -> toly_mascot::Mascot {
        let mut mascot = self.mascot;
        if self.theme.color_mode() == ColorMode::Monochrome {
            mascot.color = ColorMode::Monochrome;
        }
        mascot
    }

    fn sprite(&self) -> Option<LaunchSprite> {
        let state = self.model.mascot?;
        Some(LaunchSprite {
            state,
            mascot: self.effective_mascot(),
            now: self.elapsed,
        })
    }

    /// How long until Launch's single mascot changes by itself; `None` while still,
    /// text-only, on reduced/off motion, or while Menu/Help is open.
    pub(in crate::tui) fn next_change(&self) -> Option<Duration> {
        if self.state.typing || self.state.help {
            return None;
        }
        self.sprite()?.next_change()
    }

    /// Renders Launch, Menu (`/`), or Help (`?`) via the shared `tui::view` shell.
    pub(in crate::tui) fn render(&self, frame: &mut Frame<'_>, area: Rect) {
        if self.state.help {
            self.render_help(frame, area, None);
        } else if self.state.typing {
            self.render_menu(frame, area);
        } else {
            self.render_launch(frame, area);
        }
    }

    fn render_launch(&self, frame: &mut Frame<'_>, area: Rect) {
        let folder = folder_name(self.project);
        let context_budget = usize::from(area.width).min(120).saturating_sub(4);
        let context = fit_context(self.project, context_budget);
        let secondary = self.launch_secondary_hints();

        let status_text;
        let status = if let Some(notice) = self.state.notice.as_deref().or(self.status) {
            Some(ShellStatus {
                text: notice,
                role: ThemeRole::Attention,
            })
        } else if let Some(issue) = &self.model.issue {
            status_text = issue.text.clone();
            Some(ShellStatus {
                text: &status_text,
                role: issue.role,
            })
        } else {
            None
        };

        let is_wide = area.width >= WIDE_LAUNCH_MIN_WIDTH;
        self.state.account_panel_available.set(is_wide);
        let body_h = area.height.saturating_sub(2 + u16::from(status.is_some()));
        let top_rows = if is_wide {
            self.top_band_rows(body_h)
        } else {
            0
        };
        let responsive = ResponsiveShellSpec {
            title: "Toly / Launch",
            title_right: None,
            context: &context,
            selected_action: self.state.selected_verb(self.model),
            hints: ShellHints {
                esc_label: None,
                menu: true,
                help: true,
                secondary: &secondary,
                override_mode: None,
            },
            status,
            tracks: BodyTracks::SingleColumn,
            bands: SpanningBands {
                top_rows,
                bottom_rows: 0,
            },
            footer: FooterBehavior::Responsive {
                content_rows: body_h,
            },
        };
        let Some(regions) = render_responsive_shell(frame, area, &responsive, self.theme) else {
            return;
        };

        if !is_wide {
            self.render_launch_compact(frame, regions.primary, &folder);
            return;
        }
        let top_rect = regions.top_band.unwrap_or(regions.primary);
        let bottom = regions.primary;
        if bottom.height == 0 || bottom.width <= BOTTOM_GUTTER + 1 {
            self.render_launch_top(frame, top_rect, true, true);
            return;
        }
        let [accounts_rect, _gutter, recent_rect] = Layout::horizontal([
            Constraint::Fill(2),
            Constraint::Length(BOTTOM_GUTTER),
            Constraint::Fill(1),
        ])
        .areas(bottom);
        let show_checked = accounts_rect.width < TABLE_AGE_MIN_WIDTH;
        self.render_launch_top(frame, top_rect, show_checked, true);
        self.render_accounts_table(frame, accounts_rect);
        self.render_recent_sessions(frame, recent_rect, &folder);
    }

    fn top_band_rows(&self, body_height: u16) -> u16 {
        let primary_count = self
            .model
            .launch_rows
            .iter()
            .filter(|e| e.section == "PRIMARY")
            .count();
        let has_reason = self.decision_reason().is_some();
        let action_rows = if primary_count > 1 {
            primary_count + 1
        } else {
            primary_count
        };
        let min_rows = u16::try_from(2 + usize::from(has_reason) + action_rows + 3).unwrap_or(9);
        let proportional = (body_height * TOP_BAND_PERCENT) / 100;
        let cap = body_height
            .saturating_sub(MIN_BOTTOM_SECTION_ROWS)
            .max(min_rows)
            .min(MAX_TOP_BAND_ROWS);
        proportional.clamp(min_rows, cap)
    }

    fn decision_reason(&self) -> Option<String> {
        match &self.model.decision {
            LaunchDecision::Primary(primary) => {
                if primary.reason == SelectionReason::PaidUsage {
                    Some("Quota exhausted. Paid usage needs consent.".to_owned())
                } else {
                    None
                }
            }
            LaunchDecision::Repair(repair) => Some(repair.reason.clone()),
        }
    }

    fn render_launch_compact(&self, frame: &mut Frame<'_>, area: Rect, folder: &str) {
        if area.height == 0 || area.width == 0 {
            return;
        }
        let used = self.render_launch_top(frame, area, true, false);
        let band_y = area.y.saturating_add(used + 1);
        if band_y >= area.bottom() {
            return;
        }
        let mut cur_y = band_y;
        if self.model.has_accounts() && cur_y < area.bottom() {
            let quota_line = self.compact_quota_line(usize::from(area.width));
            frame.render_widget(
                Paragraph::new(quota_line),
                Rect::new(area.x, cur_y, area.width, 1),
            );
            cur_y = cur_y.saturating_add(2);
        }
        if cur_y < area.bottom() && self.model.has_accounts() {
            let entries: Vec<&Entry> = self.model.launch_rows.iter().collect();
            let accounts_idx = entries
                .iter()
                .position(|e| matches!(e.action, Action::Accounts(None)));
            let sessions_idx = entries
                .iter()
                .position(|e| matches!(e.action, Action::Sessions(None)));
            if let (Some(ai), Some(si)) = (accounts_idx, sessions_idx) {
                let row_rect = Rect::new(area.x, cur_y, area.width, 1);
                let [left_rect, _gap, right_rect] = Layout::horizontal([
                    Constraint::Fill(1),
                    Constraint::Length(3),
                    Constraint::Fill(1),
                ])
                .areas(row_rect);
                let accounts_sel = self.state.selected == ai;
                let sessions_sel = self.state.selected == si;
                frame.render_widget(
                    Paragraph::new(action_line(
                        self.theme,
                        accounts_sel,
                        &entries[ai].label,
                        usize::from(left_rect.width),
                    )),
                    left_rect,
                );
                if right_rect.width > 0 {
                    let sess_label = launch_row_label(entries[si], folder);
                    frame.render_widget(
                        Paragraph::new(action_line(
                            self.theme,
                            sessions_sel,
                            &sess_label,
                            usize::from(right_rect.width),
                        )),
                        right_rect,
                    );
                }
            }
        }
    }

    fn render_launch_top(
        &self,
        frame: &mut Frame<'_>,
        area: Rect,
        show_checked: bool,
        allow_hero: bool,
    ) -> u16 {
        let headline = match &self.model.decision {
            LaunchDecision::Primary(p) => p.headline.as_str(),
            LaunchDecision::Repair(r) => r.headline.as_str(),
        };
        let reason = self.decision_reason();

        let sprite = self.sprite();
        let headline_w = display_width(headline);
        let chosen_mascot = sprite
            .as_ref()
            .filter(|_| draws_armadillos(self.effective_mascot()))
            .and_then(|s| {
                s.choose_size(
                    area,
                    MASCOT_GUTTER,
                    MIN_HERO_TEXT_WIDTH,
                    headline_w,
                    allow_hero,
                )
            });

        let text_area = if let Some(mascot_size) = chosen_mascot {
            let (mascot_w, mascot_h) = mascot_size.dimensions();
            let [left_rect, _gutter, mascot_col] = Layout::horizontal([
                Constraint::Fill(1),
                Constraint::Length(u16::try_from(MASCOT_GUTTER).unwrap_or(2)),
                Constraint::Length(mascot_w),
            ])
            .areas(area);
            let mascot_y = if allow_hero {
                mascot_col.y + mascot_col.height.saturating_sub(mascot_h) / 2
            } else {
                mascot_col.y + u16::from(mascot_col.height > mascot_h)
            };
            let mascot_rect = Rect::new(mascot_col.x, mascot_y, mascot_w, mascot_h);
            if let Some(sprite) = sprite {
                sprite.render_sized(mascot_size, mascot_rect, frame.buffer_mut());
            }
            left_rect
        } else {
            area
        };
        let text_w = usize::from(text_area.width);

        let mut lines: Vec<Line<'static>> = Vec::new();
        lines.push(group_gap());
        for part in wrap_cells(headline, text_w) {
            lines.push(Line::styled(
                part,
                self.theme.role(ThemeRole::Ink).add_modifier(Modifier::BOLD),
            ));
        }
        if let Some(reason_text) = reason {
            for part in wrap_cells(&reason_text, text_w) {
                lines.push(Line::styled(part, self.theme.role(ThemeRole::Supporting)));
            }
        }
        lines.push(group_gap());

        let primary_rows: Vec<(usize, &Entry)> = self
            .model
            .launch_rows
            .iter()
            .enumerate()
            .filter(|(_, entry)| entry.section == "PRIMARY")
            .collect();
        for (pos, (orig_idx, entry)) in primary_rows.iter().enumerate() {
            if pos == 1 {
                lines.push(group_gap());
            }
            let is_sel =
                self.state.focus == LaunchFocus::Decision && *orig_idx == self.state.selected;
            let label = launch_row_label(entry, "");
            lines.push(action_line(self.theme, is_sel, &label, text_w));
        }

        if show_checked && let Some(checked_line) = self.checked_status_line() {
            lines.push(group_gap());
            lines.push(checked_line);
        }

        let used = u16::try_from(lines.len())
            .unwrap_or(text_area.height)
            .min(text_area.height);
        let rect = Rect::new(text_area.x, text_area.y, text_area.width, used);
        frame.render_widget(Paragraph::new(lines), rect);
        used
    }

    fn checked_status_line(&self) -> Option<Line<'static>> {
        let id = self.model.displayed_account()?;
        let row = self.model.account_panel.iter().find(|r| &r.id == id)?;
        if self
            .model
            .mascot
            .is_some_and(|m| m.posture == toly_mascot::Posture::Trot)
        {
            return Some(Line::styled(
                "Probing quota...",
                self.theme.role(ThemeRole::Action),
            ));
        }
        let status = row.status.as_ref()?;
        if status.windows.is_empty() || row.checked == "Never checked" {
            return None;
        }
        Some(Line::styled(
            format!("Checked {}", row.checked),
            self.theme.role(ThemeRole::Supporting),
        ))
    }

    fn compact_quota_line(&self, width: usize) -> Line<'static> {
        let Some(id) = self.model.displayed_account() else {
            return match &self.model.decision {
                LaunchDecision::Repair(r) => {
                    Line::styled(fit_cells(&r.headline, width), self.theme.role(r.quota_role))
                }
                LaunchDecision::Primary(_) => Line::default(),
            };
        };
        if let LaunchDecision::Primary(p) = &self.model.decision
            && p.reason == SelectionReason::PaidUsage
        {
            return Line::from(vec![
                Span::styled("Quota left   ", self.theme.role(ThemeRole::Supporting)),
                Span::styled(
                    "Paid usage, asks before launch",
                    self.theme.role(ThemeRole::Attention),
                ),
            ]);
        }
        let row = self.model.account_panel.iter().find(|r| &r.id == id);
        let first_win = row.and_then(|r| {
            r.status.as_ref().and_then(|st| {
                st.windows
                    .iter()
                    .find(|w| w.remaining.is_some() || w.is_unlimited())
            })
        });
        let Some(win) = first_win else {
            return Line::from(vec![
                Span::styled("Quota left   ", self.theme.role(ThemeRole::Supporting)),
                Span::styled("Quota unknown", self.theme.role(ThemeRole::Supporting)),
            ]);
        };
        let provider = row.map(|r| r.provider);
        let label = format_window_label(provider, win, false);
        let mut spans = vec![
            Span::styled("Quota left   ", self.theme.role(ThemeRole::Supporting)),
            Span::styled(format!("{label:<18}  "), self.theme.role(ThemeRole::Ink)),
        ];
        let expired = win.has_reset_at(self.model.now);
        if let Some(pct) = win.remaining.filter(|_| !expired) {
            let role = if pct.value() == 0 {
                ThemeRole::Attention
            } else {
                ThemeRole::Healthy
            };
            spans.extend(thin_meter_spans(
                COMPACT_QUOTA_METER_WIDTH,
                pct.value(),
                role,
                ThemeRole::Supporting,
                false,
                self.theme,
            ));
            spans.push(Span::styled(
                format!("  {:>3}%", pct.value()),
                self.theme.role(ThemeRole::Ink),
            ));
        } else {
            spans.push(Span::styled(
                "Unknown",
                self.theme.role(ThemeRole::Supporting),
            ));
        }
        Line::from(spans)
    }

    fn render_accounts_table(&self, frame: &mut Frame<'_>, area: Rect) {
        if area.height == 0 || area.width == 0 {
            return;
        }
        let cols = AccountTableCols::compute(area.width);
        let w = cols.width;

        let mut header_lines = vec![
            section_heading_line("Accounts", w, None, false, self.theme),
            group_gap(),
        ];
        if area.height >= 3 {
            let mut hdr_buf = vec![' '; w];
            write_at(&mut hdr_buf, cols.account.0, "Account", w);
            write_at(&mut hdr_buf, cols.agent.0, "Agent", w);
            write_at(&mut hdr_buf, cols.state.0, "State", w);
            write_at(&mut hdr_buf, cols.window.0, "Window", w);
            write_at(&mut hdr_buf, cols.quota.0, "Quota left", w);
            if let Some((rx, rw)) = cols.reset {
                let reset_hdr = if cols.age.is_none() {
                    fit_right("Reset", rw)
                } else {
                    fit_cells("Reset", rw)
                };
                write_at(&mut hdr_buf, rx, &reset_hdr, w);
            }
            if let Some((ax, aw)) = cols.age {
                write_at(&mut hdr_buf, ax, &fit_right("Age", aw), w);
            }
            let hdr_str: String = hdr_buf.into_iter().collect();
            header_lines.push(Line::styled(
                hdr_str.trim_end().to_owned(),
                self.theme.role(ThemeRole::Supporting),
            ));
        }

        let header_h = u16::try_from(header_lines.len())
            .unwrap_or(area.height)
            .min(area.height);
        let [header_rect, body_rect] =
            Layout::vertical([Constraint::Length(header_h), Constraint::Fill(1)]).areas(area);
        frame.render_widget(Paragraph::new(header_lines), header_rect);

        if body_rect.height == 0 {
            return;
        }

        let body_avail = usize::from(body_rect.height);
        let account_count = self.model.account_panel.len();
        let all_win_lines: usize = self
            .model
            .account_panel
            .iter()
            .map(|row| row.status.as_ref().map_or(1, |st| st.windows.len().max(1)))
            .sum();
        let show_all = account_count <= EXPAND_ALL_WINDOWS_LIMIT
            || all_win_lines + account_count.saturating_sub(1) <= body_avail;
        let content_lines = if show_all {
            all_win_lines
        } else {
            account_count
        };
        let (leading_gap, gap_between) = if account_count == 0 {
            (0usize, 0usize)
        } else if content_lines + account_count * 2 <= body_avail {
            (1, 2)
        } else if content_lines + account_count <= body_avail {
            (1, 1)
        } else if content_lines + account_count.saturating_sub(1) <= body_avail {
            (0, 1)
        } else {
            (0, 0)
        };
        self.state.account_show_all.set(show_all);
        self.state.account_gap_rows.set(gap_between);

        let mut body_lines: Vec<Line<'static>> = Vec::new();
        let mut selected_row = 0usize;
        if leading_gap > 0 {
            body_lines.push(group_gap());
        }

        for (idx, row) in self.model.account_panel.iter().enumerate() {
            if idx > 0 {
                for _ in 0..gap_between {
                    body_lines.push(group_gap());
                }
            }
            let selected = self.state.focus == LaunchFocus::Accounts
                && self.state.focused_account.as_ref() == Some(&row.id);
            if selected {
                selected_row = body_lines.len();
            }
            body_lines.extend(self.table_account_lines(row, selected, &cols, show_all));
        }

        let shown = windowed_lines(body_lines, selected_row, body_avail, self.theme);
        frame.render_widget(Paragraph::new(shown), body_rect);
    }

    fn table_account_lines(
        &self,
        row: &super::model::AccountPanelRow,
        selected: bool,
        cols: &AccountTableCols,
        show_all: bool,
    ) -> Vec<Line<'static>> {
        let mut lines = Vec::new();
        let quota_windows: Vec<&QuotaWindow> = row
            .status
            .as_ref()
            .map_or_default(|st| st.windows.iter().filter(|w| !w.is_auth_marker()).collect());
        let windows: Vec<Option<&QuotaWindow>> = if quota_windows.is_empty() {
            vec![None]
        } else if show_all {
            quota_windows.into_iter().map(Some).collect()
        } else {
            vec![quota_windows.first().copied()]
        };
        let stale = row
            .status
            .as_ref()
            .is_some_and(|st| st.last_probe_error.is_some());
        let (mark, state_word, state_role) = state_display(row.health, &row.age_short);
        let state_text = format!("{mark} {state_word}");
        let id_str = row.id.to_string();
        let agent_str = provider_display_name(row.provider);
        let metric_fallback = row.status.as_ref().and_then(|st| {
            st.metrics
                .first()
                .map(|m| {
                    (
                        metric_window_label(m, !cols.compact_labels),
                        m.compact_label(stale || m.request_quota_expired_at(self.model.now)),
                    )
                })
                .or_else(|| {
                    st.key_budget
                        .as_ref()
                        .map(|b| ("Budget", b.compact_label(stale)))
                })
        });

        for (w_idx, win_opt) in windows.into_iter().enumerate() {
            let mut spans: Vec<Span<'static>> = Vec::new();
            let mut cursor = 0usize;
            if w_idx == 0 {
                self.push_identity_cols(
                    &mut spans,
                    &mut cursor,
                    cols,
                    selected,
                    &id_str,
                    agent_str,
                    &state_text,
                    state_role,
                );
            }
            push_pad(&mut spans, &mut cursor, cols.window.0);
            let win_label = win_opt.map_or_else(
                || {
                    metric_fallback
                        .as_ref()
                        .map_or("—", |(label, _)| *label)
                        .to_owned()
                },
                |w| format_window_label(Some(row.provider), w, cols.compact_labels),
            );
            let win_fit = fit_cells(&win_label, cols.window.1);
            spans.push(Span::styled(
                win_fit.clone(),
                self.theme.role(ThemeRole::Supporting),
            ));
            cursor += display_width(&win_fit);

            self.push_quota_col(
                &mut spans,
                &mut cursor,
                cols,
                stale,
                win_opt,
                metric_fallback.as_ref().map(|(_, text)| text.as_str()),
            );
            if cols.reset.is_some() {
                self.push_reset_age_cols(
                    &mut spans,
                    &mut cursor,
                    cols,
                    w_idx == 0,
                    stale,
                    &row.age_short,
                    win_opt,
                );
            }
            lines.push(Line::from(spans));
        }
        lines
    }

    #[allow(clippy::too_many_arguments)]
    fn push_identity_cols(
        &self,
        spans: &mut Vec<Span<'static>>,
        cursor: &mut usize,
        cols: &AccountTableCols,
        selected: bool,
        id_str: &str,
        agent_str: &str,
        state_text: &str,
        state_role: ThemeRole,
    ) {
        let active_style = if selected {
            self.theme
                .role(ThemeRole::Action)
                .add_modifier(Modifier::BOLD)
        } else {
            self.theme.role(ThemeRole::Ink)
        };
        let prefix = action_prefix(selected);
        spans.push(Span::styled(prefix, active_style));
        *cursor = display_width(prefix);

        let id_fit = fit_cells(id_str, cols.account.1);
        spans.push(Span::styled(id_fit.clone(), active_style));
        *cursor += display_width(&id_fit);

        push_pad(spans, cursor, cols.agent.0);
        let agent_fit = fit_cells(agent_str, cols.agent.1);
        spans.push(Span::styled(
            agent_fit.clone(),
            self.theme.role(ThemeRole::Ink),
        ));
        *cursor += display_width(&agent_fit);

        push_pad(spans, cursor, cols.state.0);
        let state_fit = fit_cells(state_text, cols.state.1);
        spans.push(Span::styled(state_fit.clone(), self.theme.role(state_role)));
        *cursor += display_width(&state_fit);
    }

    fn push_quota_col(
        &self,
        spans: &mut Vec<Span<'static>>,
        cursor: &mut usize,
        cols: &AccountTableCols,
        stale: bool,
        win_opt: Option<&QuotaWindow>,
        metric_fallback: Option<&str>,
    ) {
        push_pad(spans, cursor, cols.quota.0);
        let expired = win_opt.is_some_and(|w| w.has_reset_at(self.model.now));
        if let Some(pct) = win_opt.filter(|_| !expired).and_then(|w| w.remaining) {
            let bar_role = if stale {
                ThemeRole::Supporting
            } else if pct.value() == 0 {
                ThemeRole::Attention
            } else {
                ThemeRole::Healthy
            };
            spans.extend(thin_meter_spans(
                cols.meter_w,
                pct.value(),
                bar_role,
                ThemeRole::Supporting,
                false,
                self.theme,
            ));
            *cursor += cols.meter_w;
            let tilde = if stale { "~" } else { " " };
            let pct_str = format!(" {tilde}{:>3}%", pct.value());
            spans.push(Span::styled(
                pct_str.clone(),
                self.theme.role(ThemeRole::Ink),
            ));
            *cursor += display_width(&pct_str);
            return;
        }
        let (txt, role) = if expired {
            ("Reset expected", ThemeRole::Attention)
        } else {
            (metric_fallback.unwrap_or("Unknown"), ThemeRole::Supporting)
        };
        let fit = fit_cells(txt, cols.quota.1);
        spans.push(Span::styled(fit.clone(), self.theme.role(role)));
        *cursor += display_width(&fit);
    }

    #[allow(clippy::too_many_arguments)]
    fn push_reset_age_cols(
        &self,
        spans: &mut Vec<Span<'static>>,
        cursor: &mut usize,
        cols: &AccountTableCols,
        show_age: bool,
        stale: bool,
        age_short: &str,
        win_opt: Option<&QuotaWindow>,
    ) {
        let Some((rx, rw)) = cols.reset else {
            return;
        };
        push_pad(spans, cursor, rx);
        let reset_txt = win_opt.map_or_else(
            || "Unknown".to_owned(),
            |w| format_reset_time(w.resets_at, self.model.now),
        );
        let reset_fit = if cols.age.is_none() {
            fit_right(&reset_txt, rw)
        } else {
            fit_cells(&reset_txt, rw)
        };
        spans.push(Span::styled(
            reset_fit.clone(),
            self.theme.role(ThemeRole::Supporting),
        ));
        *cursor += display_width(&reset_fit);

        if show_age && let Some((ax, aw)) = cols.age {
            push_pad(spans, cursor, ax);
            let age_txt = if stale && age_short != "Never" {
                format!("{age_short} (stale)")
            } else {
                age_short.to_owned()
            };
            let age_fit = fit_right(&age_txt, aw);
            spans.push(Span::styled(
                age_fit.clone(),
                self.theme.role(ThemeRole::Supporting),
            ));
            *cursor += display_width(&age_fit);
        }
    }

    fn render_recent_sessions(&self, frame: &mut Frame<'_>, area: Rect, folder: &str) {
        if area.height == 0 || area.width == 0 {
            return;
        }
        let w = usize::from(area.width);
        let all_selected = self.state.focus == LaunchFocus::RecentAll;
        let mut lines = vec![section_heading_line(
            "Recent sessions",
            w,
            Some("All ›"),
            all_selected,
            self.theme,
        )];

        let avail = usize::from(area.height.saturating_sub(1));
        let total = self.state.recent_sessions.len();
        let (step, limit) = if total == 0 {
            (3, 0)
        } else if avail >= 4 * total && avail >= 12 {
            (4, (avail / 4).min(total))
        } else if avail / 3 >= 1 {
            (3, (avail / 3).min(total))
        } else {
            (2, (avail / 2).min(total))
        };
        self.state.recent_step.set(step);
        self.state.recent_limit.set(limit);

        let visible = self.state.visible_recent_sessions();
        if visible.is_empty() {
            lines.push(group_gap());
            lines.push(group_gap());
            lines.push(Line::styled(
                fit_cells(&format!("  No recent sessions in {folder}"), w),
                self.theme.role(ThemeRole::Supporting),
            ));
        } else {
            let leading_gaps = step.saturating_sub(2);
            for listed in visible {
                for _ in 0..leading_gaps {
                    lines.push(group_gap());
                }
                let selected = self.state.focus == LaunchFocus::RecentSession
                    && self
                        .state
                        .focused_session
                        .as_ref()
                        .is_some_and(|(acct, sess)| {
                            acct == &listed.account_id && sess == listed.session.id.as_str()
                        });
                let title = display_session_title(
                    listed.session.title.as_deref(),
                    listed.session.id.as_str(),
                );
                lines.push(action_line(self.theme, selected, &title, w));
                let when = format_recent_date(self.model.now, listed.session.updated_at);
                let meta = fit_cells(&format!("  {}  {when}", listed.account_id), w);
                lines.push(Line::styled(meta, self.theme.role(ThemeRole::Supporting)));
            }
        }
        frame.render_widget(Paragraph::new(lines), area);
    }

    fn launch_secondary_hints(&self) -> Vec<(&'static str, &'static str)> {
        let mut secondary = Vec::with_capacity(4);
        if !self.model.has_accounts() {
            secondary.push(("a", "Add"));
            secondary.push(("i", "Import"));
        } else if self.model.displayed_account().is_some() {
            secondary.push(("o", "Options"));
            secondary.push(("c", "Continue"));
            if self.model.login_problem_account().is_some() {
                secondary.push(("l", "Log in"));
            }
            secondary.push(("r", "Probe"));
        } else {
            if self.model.login_problem_account().is_some() {
                secondary.push(("l", "Log in"));
            }
            secondary.push(("o", "Options"));
            secondary.push(("r", "Probe"));
        }
        secondary
    }

    fn render_menu(&self, frame: &mut Frame<'_>, area: Rect) {
        let found = self.model.search(self.state.query.as_str());
        let enter_verb = found
            .get(self.state.selected)
            .map(|entry| entry.action.enter_label());
        let override_hints: &[(&str, &str)] = match enter_verb {
            Some(verb) => &[
                ("Type", "Find"),
                ("Up/Down", "Choose"),
                ("Enter", verb),
                ("Esc", "Back"),
            ],
            None => &[("Type", "Find"), ("Esc", "Back")],
        };

        let spec = ResponsiveShellSpec {
            title: "Toly / Menu",
            title_right: None,
            context: "From Launch",
            selected_action: None,
            hints: ShellHints {
                esc_label: None,
                menu: false,
                help: false,
                secondary: &[],
                override_mode: Some(override_hints),
            },
            status: self.state.notice.as_deref().map(|text| ShellStatus {
                text,
                role: ThemeRole::Attention,
            }),
            tracks: BodyTracks::SingleColumn,
            bands: SpanningBands::default(),
            footer: FooterBehavior::Responsive {
                content_rows: area.height,
            },
        };
        let Some(regions) = render_responsive_shell(frame, area, &spec, self.theme) else {
            return;
        };

        let body = regions.primary;
        if body.height == 0 {
            return;
        }
        let max_w = usize::from(body.width);
        let find_prefix = "Find  ";
        let field_w = max_w.saturating_sub(display_width(find_prefix));
        let visible_query = self.state.query.visible_window(field_w, true);
        let find_line = Line::from(vec![
            Span::styled(find_prefix, self.theme.role(ThemeRole::Heading)),
            Span::styled(
                visible_query,
                self.theme.role(ThemeRole::Ink).add_modifier(Modifier::BOLD),
            ),
        ]);
        if body.height <= 2 {
            frame.render_widget(Paragraph::new(find_line), body);
            return;
        }
        let [find_rect, _, list_rect] = Layout::vertical([
            Constraint::Length(1),
            Constraint::Length(1),
            Constraint::Min(0),
        ])
        .areas(body);
        frame.render_widget(Paragraph::new(find_line), find_rect);
        if found.is_empty() {
            let empty = fit_cells("No matches. Backspace to edit or Esc to return.", max_w);
            frame.render_widget(
                Paragraph::new(Line::styled(empty, self.theme.role(ThemeRole::Supporting))),
                list_rect,
            );
            return;
        }

        let show_sections = !self.state.query.as_str().starts_with('/');
        let mut lines: Vec<Line<'static>> = Vec::new();
        let mut selected_row = 0usize;
        let mut current_section: Option<&'static str> = None;
        for (index, entry) in found.iter().enumerate() {
            if show_sections && current_section != Some(entry.section) {
                if current_section.is_some() {
                    lines.push(group_gap());
                }
                current_section = Some(entry.section);
                lines.push(Line::styled(
                    format!("  {}", entry.section),
                    self.theme.role(ThemeRole::Supporting),
                ));
            }
            let selected = index == self.state.selected;
            if selected {
                selected_row = lines.len();
            }
            lines.push(menu_entry_line(entry, selected, max_w, self.theme));
        }

        let shown = windowed_lines(
            lines,
            selected_row,
            usize::from(list_rect.height),
            self.theme,
        );
        frame.render_widget(Paragraph::new(shown), list_rect);
    }

    pub(in crate::tui) fn render_context_help(
        &self,
        frame: &mut Frame<'_>,
        area: Rect,
        hints: &[(&str, &str)],
    ) {
        self.render_help(frame, area, Some(hints));
    }

    fn render_help(&self, frame: &mut Frame<'_>, area: Rect, hints: Option<&[(&str, &str)]>) {
        let override_hints: &[(&str, &str)] =
            &[("Up/Down", "Scroll"), ("Esc", "Close"), ("?", "Close")];
        let spec = ResponsiveShellSpec {
            title: "Toly / Launch / Help",
            title_right: None,
            context: "Keys and shortcuts",
            selected_action: None,
            hints: ShellHints {
                esc_label: None,
                menu: false,
                help: false,
                secondary: &[],
                override_mode: Some(override_hints),
            },
            status: None,
            tracks: BodyTracks::SingleColumn,
            bands: SpanningBands::default(),
            footer: FooterBehavior::Responsive {
                content_rows: area.height,
            },
        };
        let Some(regions) = render_responsive_shell(frame, area, &spec, self.theme) else {
            return;
        };

        let body = regions.primary;
        let max_w = usize::from(body.width);
        if let Some(hints) = hints {
            let rows: Vec<(&str, String)> = hints
                .iter()
                .map(|(key, label)| (*key, (*label).to_owned()))
                .collect();
            let mut lines = Vec::new();
            push_help_group(&mut lines, &rows, max_w, self.theme);
            let offset = self
                .state
                .help_scroll
                .min(lines.len().saturating_sub(usize::from(body.height)));
            frame.render_widget(
                Paragraph::new(lines.into_iter().skip(offset).collect::<Vec<_>>()),
                body,
            );
            return;
        }
        let mut lines: Vec<Line<'static>> = Vec::new();
        lines.push(Line::styled(
            "Here",
            self.theme.role(ThemeRole::Ink).add_modifier(Modifier::BOLD),
        ));

        let primary_desc = self
            .state
            .selected_verb(self.model)
            .unwrap_or("activate the selected row");
        let continue_desc = self.model.displayed_account().map_or_else(
            || "continue last session (unavailable: no eligible route)".to_owned(),
            |id| format!("continue last session on {id}"),
        );
        let login_desc = self.model.login_problem_account().map_or_else(
            || "log in to problem account (unavailable: no login issue)".to_owned(),
            |id| format!("log in to {id}"),
        );

        let here_rows: [(&str, String); 9] = [
            ("Up/Down, Tab", "move within the current column".to_owned()),
            (
                "Left/Right",
                "switch between Accounts and Recent sessions".to_owned(),
            ),
            ("Enter", format!("do selected action ({primary_desc})")),
            ("o", "open Run options for the displayed route".to_owned()),
            ("c", continue_desc),
            ("l", login_desc),
            ("a / i", "add account / import installed CLIs".to_owned()),
            ("r", "probe all accounts".to_owned()),
            ("Home / End", "jump to first / last row".to_owned()),
        ];
        push_help_group(&mut lines, &here_rows, max_w, self.theme);

        lines.push(group_gap());
        lines.push(Line::styled(
            "Everywhere",
            self.theme.role(ThemeRole::Ink).add_modifier(Modifier::BOLD),
        ));
        let everywhere_rows: [(&str, String); 4] = [
            (
                "/",
                "open Menu to search destinations, accounts and commands".to_owned(),
            ),
            (
                "1-6",
                "jump to Launch, Accounts, Sessions, Usage, Settings, Doctor".to_owned(),
            ),
            ("? / q / Esc", "close this help".to_owned()),
            ("Ctrl-C", "quit Toly".to_owned()),
        ];
        push_help_group(&mut lines, &everywhere_rows, max_w, self.theme);

        let view_h = usize::from(body.height);
        let max_offset = lines.len().saturating_sub(view_h);
        let offset = self.state.help_scroll.min(max_offset);
        let visible: Vec<Line<'static>> = lines.into_iter().skip(offset).take(view_h).collect();
        frame.render_widget(Paragraph::new(visible), body);
    }
}

fn push_help_group(
    lines: &mut Vec<Line<'static>>,
    rows: &[(&str, String)],
    max_w: usize,
    theme: &Theme,
) {
    let key_w = HELP_KEY_WIDTH.min(max_w / 3);
    let desc_w = max_w.saturating_sub(key_w + 3).max(8);
    let pad = " ".repeat(key_w + 3);
    for (key, desc) in rows {
        let wrapped = wrap_cells(desc, desc_w);
        for (idx, part) in wrapped.into_iter().enumerate() {
            if idx == 0 {
                lines.push(Line::from(vec![
                    Span::styled(
                        format!("  {:<key_w$} ", fit_cells(key, key_w)),
                        theme.role(ThemeRole::Heading),
                    ),
                    Span::styled(part, theme.role(ThemeRole::Ink)),
                ]));
            } else {
                lines.push(Line::from(vec![
                    Span::raw(pad.clone()),
                    Span::styled(part, theme.role(ThemeRole::Ink)),
                ]));
            }
        }
    }
}

fn menu_entry_line(entry: &Entry, selected: bool, max_w: usize, theme: &Theme) -> Line<'static> {
    let prefix = action_prefix(selected);
    let prefix_w = display_width(prefix);
    let label_cap = max_w.saturating_sub(prefix_w + 4);
    let target_label = (max_w / 3)
        .clamp(MENU_LABEL_MIN_WIDTH, MENU_LABEL_MAX_WIDTH)
        .min(label_cap);
    let [_, label_area, _, detail_area] = Layout::horizontal([
        Constraint::Length(u16::try_from(prefix_w).unwrap_or(u16::MAX)),
        Constraint::Length(u16::try_from(target_label).unwrap_or(u16::MAX)),
        Constraint::Length(2),
        Constraint::Fill(1),
    ])
    .areas(Rect::new(0, 0, u16::try_from(max_w).unwrap_or(u16::MAX), 1));
    let label_w = usize::from(label_area.width);
    let label = fit_cells(&entry.label, label_w);
    let label_padded = format!("{label:<label_w$}");
    let detail_budget = usize::from(detail_area.width);
    let detail = if detail_budget > 0 && !entry.detail.is_empty() {
        format!("  {}", fit_cells(&entry.detail, detail_budget))
    } else {
        String::new()
    };
    if selected {
        let text = format!("{prefix}{label_padded}{detail}");
        let pad = max_w.saturating_sub(display_width(&text));
        Line::styled(
            format!("{text}{}", " ".repeat(pad)),
            theme.role(ThemeRole::Selection),
        )
    } else {
        Line::from(vec![
            Span::styled(
                format!("{prefix}{label_padded}"),
                theme.role(ThemeRole::Ink),
            ),
            Span::styled(detail, theme.role(ThemeRole::Supporting)),
        ])
    }
}

fn launch_row_label(entry: &Entry, _folder: &str) -> String {
    match &entry.action {
        Action::ResumeLast(id) => format!("Continue last on {id}"),
        Action::Sessions(None) => "Sessions".to_owned(),
        _ => entry.label.clone(),
    }
}

fn section_heading_line(
    title: &str,
    width: usize,
    right_action: Option<&str>,
    right_selected: bool,
    theme: &Theme,
) -> Line<'static> {
    let mut spans = vec![Span::styled(
        title.to_owned(),
        theme.role(ThemeRole::Ink).add_modifier(Modifier::BOLD),
    )];
    let title_w = display_width(title);
    if let Some(action_label) = right_action {
        let prefix = action_prefix(right_selected);
        let right_w = display_width(prefix) + display_width(action_label);
        let rule_len = width.saturating_sub(title_w + right_w + 4);
        if rule_len > 0 {
            spans.push(Span::raw("  "));
            spans.push(Span::styled(
                "─".repeat(rule_len),
                theme.role(ThemeRole::Supporting),
            ));
        }
        spans.push(Span::raw("  "));
        let style = if right_selected {
            theme.role(ThemeRole::Action).add_modifier(Modifier::BOLD)
        } else {
            theme.role(ThemeRole::Supporting)
        };
        spans.push(Span::styled(format!("{prefix}{action_label}"), style));
    } else {
        let rule_len = width.saturating_sub(title_w + 2);
        if rule_len > 0 {
            spans.push(Span::raw("  "));
            spans.push(Span::styled(
                "─".repeat(rule_len),
                theme.role(ThemeRole::Supporting),
            ));
        }
    }
    Line::from(spans)
}

fn format_window_label(
    provider: Option<ProviderKind>,
    window: &QuotaWindow,
    compact: bool,
) -> String {
    let period = window
        .period()
        .map_or(window.window_name.as_str(), |p| p.label());
    let period_text = if compact {
        match period {
            "week" => "wk",
            other => other,
        }
    } else {
        period
    };
    if window.bucket == ModelBucket::default_bucket() {
        if period_text == "week" {
            return "Week".to_owned();
        }
        return period_text.to_owned();
    }
    let bucket_str = window.bucket.as_str();
    let bucket_label = if provider == Some(ProviderKind::Agy) && bucket_str == "claude" {
        "Claude+GPT".to_owned()
    } else {
        let mut chars = bucket_str.chars();
        match chars.next() {
            Some(first) => format!("{}{}", first.to_uppercase(), chars.as_str()),
            None => String::new(),
        }
    };
    format!("{bucket_label} {period_text}")
}

fn state_display(
    health: AccountHealth,
    age_short: &str,
) -> (&'static str, &'static str, ThemeRole) {
    match health {
        AccountHealth::Ready => ("●", "Ready", ThemeRole::Healthy),
        AccountHealth::Partial => ("◐", "Partial", ThemeRole::Healthy),
        AccountHealth::Cooling(_) => ("◷", "Cooldown", ThemeRole::Attention),
        AccountHealth::Exhausted => ("○", "Exhausted", ThemeRole::Attention),
        AccountHealth::AuthRequired => ("!", "Login required", ThemeRole::Attention),
        AccountHealth::ProbeError => ("×", "Probe error", ThemeRole::Failure),
        AccountHealth::Disabled => ("–", "Disabled", ThemeRole::Supporting),
        AccountHealth::Unknown => {
            if age_short == "Never" {
                ("○", "Never checked", ThemeRole::Supporting)
            } else {
                ("○", "Unknown", ThemeRole::Supporting)
            }
        }
    }
}

fn format_reset_time(resets_at: Option<DateTime<Utc>>, now: DateTime<Utc>) -> String {
    let Some(at) = resets_at else {
        return "Unknown".to_owned();
    };
    if at <= now {
        return "Reset expected".to_owned();
    }
    let local_at = at.with_timezone(&Local);
    let local_now = now.with_timezone(&Local);
    if local_at.date_naive() == local_now.date_naive() {
        local_at.format("%H:%M").to_string()
    } else {
        local_at.format("%a %H:%M").to_string()
    }
}

fn format_recent_date(now: DateTime<Utc>, then: DateTime<Utc>) -> String {
    let local_now = now.with_timezone(&Local);
    let local_then = then.with_timezone(&Local);
    let days = local_now
        .date_naive()
        .signed_duration_since(local_then.date_naive())
        .num_days();
    if days <= 0 {
        local_then.format("%H:%M").to_string()
    } else if days == 1 {
        "Yesterday".to_owned()
    } else if (now - then) < TimeDelta::days(365) {
        local_then.format("%b %-d").to_string()
    } else {
        local_then.format("%Y-%m-%d").to_string()
    }
}

fn push_pad(spans: &mut Vec<Span<'static>>, cursor: &mut usize, target_col: usize) {
    if *cursor < target_col {
        let gap = target_col - *cursor;
        spans.push(Span::raw(" ".repeat(gap)));
        *cursor = target_col;
    } else {
        spans.push(Span::raw(" "));
        *cursor += 1;
    }
}

fn write_at(buf: &mut [char], col: usize, text: &str, max_w: usize) {
    for (idx, ch) in text.chars().enumerate() {
        let pos = col + idx;
        if pos >= max_w {
            break;
        }
        buf[pos] = ch;
    }
}

/// Extracts the leaf folder name from `Surroundings.project` for scoped Launch labels.
pub(in crate::tui::home) fn folder_name(project: &str) -> String {
    let path_part = project
        .find(" · ")
        .or_else(|| project.find(", "))
        .map_or(project, |idx| &project[..idx]);
    let trimmed = path_part.trim().trim_end_matches('/');
    let leaf = trimmed.rsplit('/').next().unwrap_or(trimmed);
    if leaf.is_empty() || leaf == "." || leaf == "~" {
        "this folder".to_owned()
    } else {
        leaf.to_owned()
    }
}

fn fit_context(project: &str, max_cells: usize) -> String {
    if display_width(project) <= max_cells {
        return project.to_owned();
    }
    if project.is_ascii() {
        return truncate_project_line(project, max_cells);
    }
    if let Some(split) = project.find(" · ").or_else(|| project.find(", ")) {
        let (path, rest) = project.split_at(split);
        let rest_w = display_width(rest);
        if rest_w + 2 <= max_cells {
            let path_budget = max_cells - rest_w;
            return format!("{}{rest}", fit_path_cells(path, path_budget));
        }
    }
    fit_path_cells(project, max_cells)
}

/// Slices `lines` to fit in `rows`, keeping `selected_row` visible and showing how many lines
/// lie above or below when clipped.
fn windowed_lines(
    lines: Vec<Line<'static>>,
    selected_row: usize,
    rows: usize,
    theme: &Theme,
) -> Vec<Line<'static>> {
    let total = lines.len();
    if rows == 0 || total <= rows {
        return lines;
    }
    if rows < MIN_INDICATOR_ROWS {
        let skipped = (selected_row + 1).saturating_sub(rows);
        return lines.into_iter().skip(skipped).take(rows).collect();
    }
    let edge_cap = rows - 1;
    let mut out = Vec::with_capacity(rows);
    if selected_row < edge_cap {
        out.extend(lines.into_iter().take(edge_cap));
        let below = total - edge_cap;
        out.push(Line::styled(
            format!("  ↓ {below} more"),
            theme.role(ThemeRole::Supporting),
        ));
    } else if selected_row >= total - edge_cap {
        let start = total - edge_cap;
        out.push(Line::styled(
            format!("  ↑ {start} above"),
            theme.role(ThemeRole::Supporting),
        ));
        out.extend(lines.into_iter().skip(start));
    } else {
        let content = rows - 2;
        let start = (selected_row + 1).saturating_sub(content);
        let end = start + content;
        out.push(Line::styled(
            format!("  ↑ {start} above"),
            theme.role(ThemeRole::Supporting),
        ));
        out.extend(lines.into_iter().skip(start).take(content));
        out.push(Line::styled(
            format!("  ↓ {} more", total - end),
            theme.role(ThemeRole::Supporting),
        ));
    }
    out
}

/// Returns a readable session title, replacing UUID-only values with a short label.
fn display_session_title(title: Option<&str>, id: &str) -> String {
    let candidate = title.map(str::trim).filter(|t| !t.is_empty()).unwrap_or(id);
    if is_uuid(candidate) {
        let short = &candidate[..UUID_PREFIX_LEN];
        format!("Untitled session ({short})")
    } else {
        candidate.to_owned()
    }
}

/// Returns `true` for canonical 8-4-4-4-12 hexadecimal UUID strings.
fn is_uuid(value: &str) -> bool {
    let bytes = value.as_bytes();
    bytes.len() == UUID_LEN
        && [8, 13, 18, 23].into_iter().all(|i| bytes[i] == b'-')
        && bytes
            .iter()
            .enumerate()
            .all(|(i, b)| matches!(i, 8 | 13 | 18 | 23) || b.is_ascii_hexdigit())
}
