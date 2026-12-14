//! Common terminal shell layout, centered viewport, passive split, and reserved footer hints.

#![cfg_attr(not(test), allow(dead_code))]

use super::text::{display_width, fit_cells};
use super::{fits_minimum, render_backdrop};
use crate::tui::theme::{Theme, ThemeRole};
use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::style::Modifier;
use ratatui::text::{Line, Span};
use ratatui::widgets::Paragraph;

/// Maximum surface width in columns; wider terminals centre this surface.
pub(in crate::tui) const MAX_SURFACE_WIDTH: u16 = 120;
/// Empty columns kept on both left and right edges of the surface.
pub(in crate::tui) const SIDE_INSET: u16 = 2;
/// Minimum terminal width required before a passive side preview activates.
pub(in crate::tui) const SPLIT_MIN_WIDTH: u16 = 120;
/// Minimum terminal height required before a passive side preview activates.
pub(in crate::tui) const SPLIT_MIN_HEIGHT: u16 = 30;
/// Width of the primary reading/list column when wide passive split is active.
pub(in crate::tui) const SPLIT_LIST_WIDTH: u16 = 64;
/// Blank gutter columns separating primary list and passive preview.
pub(in crate::tui) const SPLIT_GUTTER_WIDTH: u16 = 4;
/// Rows reserved at the top of the shell: title, context, blank gap.
const HEADER_ROWS: u16 = 3;
/// Rows reserved at the bottom of the shell: status, blank gap, footer.
const FOOTER_BAND_ROWS: u16 = 3;
/// Spacing between adjacent footer hints.
const HINT_SEPARATOR: &str = "  ";
/// Spacing width between adjacent footer hints.
const HINT_SEPARATOR_WIDTH: usize = 2;

/// Whether a screen allows a passive read-only preview beside its list at `>= 120x30`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(in crate::tui) enum ShellSplit {
    /// Always use one reading column (e.g., Launch).
    #[default]
    SingleColumn,
    /// Split into `64` list + `4` gutter + remaining preview when `area >= 120x30`.
    PassivePreview,
}

/// Single status or issue line drawn on row `height - 2`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::tui) struct ShellStatus<'a> {
    pub(in crate::tui) text: &'a str,
    pub(in crate::tui) role: ThemeRole,
}

/// Ordered footer hint specification.
///
/// Reserved hints (`Enter <verb>`, `Esc <back>`, `/ Menu`, `? Help`) are budgeted
/// before `secondary` hints; overflowing secondary hints are dropped whole.
#[derive(Debug, Clone)]
pub(in crate::tui) struct ShellHints<'a> {
    pub(in crate::tui) esc_label: Option<&'a str>,
    pub(in crate::tui) menu: bool,
    pub(in crate::tui) help: bool,
    pub(in crate::tui) secondary: &'a [(&'a str, &'a str)],
    /// When set (e.g., inline text edit, confirmation, or help), replaces the standard footer.
    pub(in crate::tui) override_mode: Option<&'a [(&'a str, &'a str)]>,
}

impl Default for ShellHints<'_> {
    fn default() -> Self {
        Self {
            esc_label: None,
            menu: true,
            help: true,
            secondary: &[],
            override_mode: None,
        }
    }
}

/// Inputs to draw one frame of the common shell.
#[derive(Debug, Clone)]
pub(in crate::tui) struct ShellSpec<'a> {
    pub(in crate::tui) title: &'a str,
    pub(in crate::tui) title_right: Option<&'a str>,
    pub(in crate::tui) context: &'a str,
    pub(in crate::tui) selected_action: Option<&'a str>,
    pub(in crate::tui) hints: ShellHints<'a>,
    pub(in crate::tui) status: Option<ShellStatus<'a>>,
    pub(in crate::tui) split: ShellSplit,
}

/// Layout regions returned by [`render_shell`] or [`ShellLayout::compute`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::tui) struct ShellRegions {
    pub(in crate::tui) surface: Rect,
    pub(in crate::tui) title: Rect,
    pub(in crate::tui) context: Rect,
    pub(in crate::tui) body: Rect,
    pub(in crate::tui) primary: Rect,
    pub(in crate::tui) preview: Option<Rect>,
    pub(in crate::tui) status: Rect,
    pub(in crate::tui) footer: Rect,
}

impl ShellRegions {
    /// Whether the wide passive split (`>= 120x30`) is active.
    #[allow(dead_code)]
    pub(in crate::tui) const fn has_split(&self) -> bool {
        self.preview.is_some()
    }

    /// Passive preview never owns keyboard focus or a selection stop.
    #[allow(clippy::unused_self)]
    pub(in crate::tui) const fn preview_has_focus(&self) -> bool {
        false
    }
}

/// Computes shell geometry without mutating a frame.
pub(in crate::tui) struct ShellLayout;

impl ShellLayout {
    /// Computes shell regions for `area`, returning `None` below `80x24`.
    pub(in crate::tui) fn compute(area: Rect, split: ShellSplit) -> Option<ShellRegions> {
        if !fits_minimum(area) {
            return None;
        }
        let surface_w = area.width.min(MAX_SURFACE_WIDTH);
        let surface_x = area.x + (area.width - surface_w) / 2;
        let surface = Rect::new(surface_x, area.y, surface_w, area.height);
        let inner_x = surface.x + SIDE_INSET;
        let inner_w = surface.width.saturating_sub(SIDE_INSET * 2);

        let title = Rect::new(inner_x, surface.y, inner_w, 1);
        let context = Rect::new(inner_x, surface.y + 1, inner_w, 1);
        let body_h = surface
            .height
            .saturating_sub(HEADER_ROWS + FOOTER_BAND_ROWS);
        let body = Rect::new(inner_x, surface.y + HEADER_ROWS, inner_w, body_h);
        let status = Rect::new(inner_x, surface.bottom().saturating_sub(3), inner_w, 1);
        let footer = Rect::new(inner_x, surface.bottom().saturating_sub(1), inner_w, 1);

        let split_active = matches!(split, ShellSplit::PassivePreview)
            && area.width >= SPLIT_MIN_WIDTH
            && area.height >= SPLIT_MIN_HEIGHT
            && inner_w > SPLIT_LIST_WIDTH + SPLIT_GUTTER_WIDTH;

        let (primary, preview) = if split_active {
            let list = Rect::new(body.x, body.y, SPLIT_LIST_WIDTH, body.height);
            let preview_x = body.x + SPLIT_LIST_WIDTH + SPLIT_GUTTER_WIDTH;
            let preview_w = inner_w - SPLIT_LIST_WIDTH - SPLIT_GUTTER_WIDTH;
            (
                list,
                Some(Rect::new(preview_x, body.y, preview_w, body.height)),
            )
        } else {
            (body, None)
        };

        Some(ShellRegions {
            surface,
            title,
            context,
            body,
            primary,
            preview,
            status,
            footer,
        })
    }
}

/// One resolved footer hint entry `(key, label, is_primary_action)`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::tui) struct BudgetedHint {
    pub(in crate::tui) key: String,
    pub(in crate::tui) label: String,
    pub(in crate::tui) is_primary: bool,
}

fn hint_cell_width(key: &str, label: &str) -> usize {
    display_width(key) + 1 + display_width(label)
}

fn hints_total_width<'a>(items: impl Iterator<Item = (&'a str, &'a str)>) -> usize {
    let mut total = 0usize;
    for (idx, (key, label)) in items.enumerate() {
        if idx > 0 {
            total += HINT_SEPARATOR_WIDTH;
        }
        total += hint_cell_width(key, label);
    }
    total
}

/// Budgets footer hints within `max_cells`, reserving `Enter <verb>`, `Esc <back>`,
/// `/ Menu`, and `? Help` before adding whole `secondary` hints in priority order.
pub(in crate::tui) fn budget_footer_hints(
    selected_action: Option<&str>,
    hints: &ShellHints<'_>,
    max_cells: usize,
) -> Vec<BudgetedHint> {
    if max_cells == 0 {
        return Vec::new();
    }
    if let Some(override_hints) = hints.override_mode {
        let mut out = Vec::new();
        let mut used = 0usize;
        for &(key, label) in override_hints {
            let item_w = hint_cell_width(key, label);
            let sep = if out.is_empty() {
                0
            } else {
                HINT_SEPARATOR_WIDTH
            };
            if used + sep + item_w <= max_cells {
                out.push(BudgetedHint {
                    key: key.to_owned(),
                    label: label.to_owned(),
                    is_primary: false,
                });
                used += sep + item_w;
            } else {
                break;
            }
        }
        return out;
    }

    let primary = selected_action.map(|verb| ("Enter", verb));
    let mut nav: Vec<(&str, &str)> = Vec::with_capacity(3);
    if let Some(esc) = hints.esc_label {
        nav.push(("Esc", esc));
    }
    if hints.menu {
        nav.push(("/", "Menu"));
    }
    if hints.help {
        nav.push(("?", "Help"));
    }

    let mut chosen_secondary: Vec<(&str, &str)> = Vec::new();
    for &candidate in hints.secondary {
        let width_with_candidate = hints_total_width(
            primary
                .iter()
                .copied()
                .chain(chosen_secondary.iter().copied())
                .chain(std::iter::once(candidate))
                .chain(nav.iter().copied()),
        );
        if width_with_candidate <= max_cells {
            chosen_secondary.push(candidate);
        } else {
            // Stop on first overflow to preserve strict priority order and drop whole hints.
            break;
        }
    }

    let mut out = Vec::new();
    if let Some((key, verb)) = primary {
        let nav_w = hints_total_width(nav.iter().copied());
        let reserved_sep = if nav.is_empty() {
            0
        } else {
            HINT_SEPARATOR_WIDTH
        };
        let max_verb_cells =
            max_cells.saturating_sub(nav_w + reserved_sep + display_width(key) + 1);
        let fitted_verb = fit_cells(verb, max_verb_cells);
        out.push(BudgetedHint {
            key: key.to_owned(),
            label: fitted_verb,
            is_primary: true,
        });
    }
    for (key, label) in chosen_secondary {
        out.push(BudgetedHint {
            key: key.to_owned(),
            label: label.to_owned(),
            is_primary: false,
        });
    }
    for (key, label) in nav {
        let current_w = hints_total_width(out.iter().map(|h| (h.key.as_str(), h.label.as_str())));
        let sep = if out.is_empty() {
            0
        } else {
            HINT_SEPARATOR_WIDTH
        };
        if current_w + sep + hint_cell_width(key, label) <= max_cells {
            out.push(BudgetedHint {
                key: key.to_owned(),
                label: label.to_owned(),
                is_primary: false,
            });
        }
    }
    out
}

/// Paints the terminal shell chrome (title, context, optional status row, and footer hints)
/// and returns the resulting layout regions, or `None` when the viewport is below `80x24`.
pub(in crate::tui) fn render_shell(
    frame: &mut Frame<'_>,
    area: Rect,
    spec: &ShellSpec<'_>,
    theme: &Theme,
) -> Option<ShellRegions> {
    if !render_backdrop(frame, theme) {
        return None;
    }
    let regions = ShellLayout::compute(area, spec.split)?;

    render_title_row(frame, regions.title, spec.title, spec.title_right, theme);
    render_context_row(frame, regions.context, spec.context, theme);
    if let Some(status) = spec.status {
        let text = fit_cells(status.text, usize::from(regions.status.width));
        frame.render_widget(
            Paragraph::new(Line::styled(text, theme.role(status.role))),
            regions.status,
        );
    }
    render_shell_footer(frame, regions.footer, spec, theme);
    Some(regions)
}

fn render_title_row(
    frame: &mut Frame<'_>,
    area: Rect,
    title: &str,
    title_right: Option<&str>,
    theme: &Theme,
) {
    let total_w = usize::from(area.width);
    let title_style = theme.role(ThemeRole::Ink).add_modifier(Modifier::BOLD);
    let Some(right_raw) = title_right.filter(|text| !text.is_empty()) else {
        let left = fit_cells(title, total_w);
        frame.render_widget(Paragraph::new(Line::styled(left, title_style)), area);
        return;
    };
    let max_right = total_w / 2;
    let right = fit_cells(right_raw, max_right);
    let right_w = display_width(&right);
    let left_budget = total_w.saturating_sub(right_w + 2);
    let left = fit_cells(title, left_budget);
    let left_w = display_width(&left);
    let gap = total_w.saturating_sub(left_w + right_w);
    let line = Line::from(vec![
        Span::styled(left, title_style),
        Span::raw(" ".repeat(gap)),
        Span::styled(right, theme.role(ThemeRole::Supporting)),
    ]);
    frame.render_widget(Paragraph::new(line), area);
}

fn render_context_row(frame: &mut Frame<'_>, area: Rect, context: &str, theme: &Theme) {
    let text = fit_cells(context, usize::from(area.width));
    frame.render_widget(
        Paragraph::new(Line::styled(text, theme.role(ThemeRole::Ink))),
        area,
    );
}

fn render_shell_footer(frame: &mut Frame<'_>, area: Rect, spec: &ShellSpec<'_>, theme: &Theme) {
    let hints = budget_footer_hints(spec.selected_action, &spec.hints, usize::from(area.width));
    let mut spans = Vec::with_capacity(hints.len() * 4);
    for (idx, hint) in hints.iter().enumerate() {
        if idx > 0 {
            spans.push(Span::styled(HINT_SEPARATOR, theme.role(ThemeRole::Ink)));
        }
        spans.push(Span::styled(
            hint.key.clone(),
            theme.role(ThemeRole::Heading),
        ));
        spans.push(Span::styled(" ", theme.role(ThemeRole::Ink)));
        let label_style = if hint.is_primary {
            theme.role(ThemeRole::Action).add_modifier(Modifier::BOLD)
        } else {
            theme.role(ThemeRole::Ink)
        };
        spans.push(Span::styled(hint.label.clone(), label_style));
    }
    frame.render_widget(Paragraph::new(Line::from(spans)), area);
}

/// Renders read-only passive preview lines into `preview` without any focus marker.
#[allow(dead_code)]
pub(in crate::tui) fn render_passive_preview(
    frame: &mut Frame<'_>,
    preview: Rect,
    heading: Option<&str>,
    lines: &[Line<'static>],
    theme: &Theme,
) {
    let max_w = usize::from(preview.width);
    let max_h = usize::from(preview.height);
    let mut out: Vec<Line<'static>> = Vec::with_capacity(max_h);
    if let Some(title) = heading
        && out.len() < max_h
    {
        out.push(Line::styled(
            fit_cells(title, max_w),
            theme.role(ThemeRole::Ink).add_modifier(Modifier::BOLD),
        ));
    }
    for line in lines {
        if out.len() >= max_h {
            break;
        }
        let plain: String = line
            .spans
            .iter()
            .map(|span| span.content.as_ref())
            .collect();
        let sanitized = plain.strip_prefix("> ").map_or(plain.as_str(), |rest| rest);
        let trimmed = fit_cells(sanitized, max_w);
        out.push(Line::styled(trimmed, theme.role(ThemeRole::Supporting)));
    }
    frame.render_widget(Paragraph::new(out), preview);
}
