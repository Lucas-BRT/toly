//! Display-cell width fitting, grapheme-safe clipping, wrapping, and selection prefixes.

#![cfg_attr(not(test), allow(dead_code))]

use crate::tui::theme::{Theme, ThemeRole};
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::style::Style;
use ratatui::text::{Line, Span};

/// Two-cell Unicode selection prefix (`▸ `) for the single focused actionable row.
pub(in crate::tui) const SELECTION_PREFIX: &str = "▸ ";
/// Two-cell blank alignment prefix for unfocused peer rows.
pub(in crate::tui) const UNSELECTED_PREFIX: &str = "  ";
/// Heavy horizontal glyph used for filled cells in thin quota meters.
pub(in crate::tui) const THIN_METER_FILL: &str = "━";
/// Heavy left half-cell glyph used when a meter remainder is at least half a cell.
pub(in crate::tui) const THIN_METER_HALF: &str = "╸";
/// Light horizontal glyph used for the unfilled track in thin quota meters.
pub(in crate::tui) const THIN_METER_TRACK: &str = "─";
/// Percentage scale ceiling (`100%`).
const FULL_PERCENT: usize = 100;
/// Remainder threshold (`50%` of one cell) to append a trailing half-cell cap.
const HALF_CELL_REMAINDER: usize = 50;
/// Single-cell ellipsis used when fitting text to a cell budget.
const CELL_ELLIPSIS: char = '\u{2026}';
/// Maximum prose wrapping width in display cells per Section 5.
const MAX_PROSE_WIDTH: usize = 72;

/// Splits a thin-line meter of `width` cells for `pct` (`0..=100`) into `(filled, empty)` strings.
pub(in crate::tui) fn thin_meter_segments(pct: u8, width: usize) -> (String, String) {
    let clamped = usize::from(pct.min(100));
    let scaled = clamped * width;
    let full = (scaled / FULL_PERCENT).min(width);
    let has_half = full < width && (scaled % FULL_PERCENT) >= HALF_CELL_REMAINDER;
    let mut filled = THIN_METER_FILL.repeat(full);
    let mut used = full;
    if has_half {
        filled.push_str(THIN_METER_HALF);
        used += 1;
    }
    let empty = THIN_METER_TRACK.repeat(width.saturating_sub(used));
    (filled, empty)
}

/// Renders a thin-line horizontal meter (`━━━━━━╸───`) with `fill_role` for the filled
/// segment (`━`/`╸`) and `track_role` for the unfilled track (`─`), or `ThemeRole::Selection`
/// across the entire meter when `selected` is true.
pub(in crate::tui) fn thin_meter_spans(
    width: usize,
    pct: u8,
    fill_role: ThemeRole,
    track_role: ThemeRole,
    selected: bool,
    theme: &Theme,
) -> Vec<Span<'static>> {
    let (filled, empty) = thin_meter_segments(pct, width);
    if selected {
        return vec![Span::styled(
            format!("{filled}{empty}"),
            theme.role(ThemeRole::Selection),
        )];
    }
    let mut spans = Vec::with_capacity(2);
    if !filled.is_empty() {
        spans.push(Span::styled(filled, theme.role(fill_role)));
    }
    if !empty.is_empty() {
        spans.push(Span::styled(empty, theme.role(track_role)));
    }
    spans
}

/// Returns `"▸ "` when `selected` is true and `"  "` otherwise.
pub(in crate::tui) const fn action_prefix(selected: bool) -> &'static str {
    if selected {
        SELECTION_PREFIX
    } else {
        UNSELECTED_PREFIX
    }
}

/// Terminal display width of `text` in cells.
pub(in crate::tui) fn display_width(text: &str) -> usize {
    Span::raw(text).width()
}

fn for_each_grapheme(text: &str, mut visit: impl FnMut(&str) -> bool) {
    let span = Span::raw(text);
    for grapheme in span.styled_graphemes(Style::default()) {
        if !visit(grapheme.symbol) {
            break;
        }
    }
}

/// Clips `text` to at most `max_cells` terminal display cells at grapheme boundaries.
///
/// Appends `…` when truncated (if `max_cells >= 1`). Never splits a combining mark or
/// wide glyph across the boundary.
pub(in crate::tui) fn fit_cells(text: &str, max_cells: usize) -> String {
    if display_width(text) <= max_cells {
        return text.to_owned();
    }
    if max_cells == 0 {
        return String::new();
    }
    if max_cells == 1 {
        return CELL_ELLIPSIS.to_string();
    }
    let budget = max_cells - 1;
    let mut out = String::new();
    let mut used = 0usize;
    for_each_grapheme(text, |grapheme| {
        let width = display_width(grapheme);
        if used + width > budget {
            return false;
        }
        out.push_str(grapheme);
        used += width;
        true
    });
    out.push(CELL_ELLIPSIS);
    out
}

/// Fits a filesystem `path` to at most `max_cells` display cells, preserving its last
/// `/<component>` whenever possible.
pub(in crate::tui) fn fit_path_cells(path: &str, max_cells: usize) -> String {
    if display_width(path) <= max_cells {
        return path.to_owned();
    }
    if max_cells == 0 {
        return String::new();
    }
    if max_cells == 1 {
        return CELL_ELLIPSIS.to_string();
    }
    if let Some(slash_idx) = path.rfind('/') {
        let tail = &path[slash_idx..];
        let tail_w = display_width(tail);
        if tail_w < max_cells {
            let head_budget = max_cells - tail_w - 1;
            let mut head = String::new();
            let mut used = 0usize;
            for_each_grapheme(&path[..slash_idx], |grapheme| {
                let width = display_width(grapheme);
                if used + width > head_budget {
                    return false;
                }
                head.push_str(grapheme);
                used += width;
                true
            });
            return format!("{head}{CELL_ELLIPSIS}{tail}");
        }
        // When the trailing component itself exceeds the budget, keep its ending cells.
        let tail_budget = max_cells - 1;
        let span = Span::raw(tail);
        let clusters: Vec<&str> = span
            .styled_graphemes(Style::default())
            .map(|grapheme| grapheme.symbol)
            .collect();
        let mut kept = Vec::new();
        let mut used = 0usize;
        for &grapheme in clusters.iter().rev() {
            let width = display_width(grapheme);
            if used + width > tail_budget {
                break;
            }
            kept.push(grapheme);
            used += width;
        }
        kept.reverse();
        return format!("{CELL_ELLIPSIS}{}", kept.concat());
    }
    fit_cells(path, max_cells)
}

/// Wraps `text` into lines of at most `max_cells` terminal display cells at grapheme
/// boundaries, preferring whitespace breaks when available.
#[allow(dead_code)]
pub(in crate::tui) fn wrap_cells(text: &str, max_cells: usize) -> Vec<String> {
    let limit = max_cells.max(1);
    let mut lines = Vec::new();
    for raw_line in text.split('\n') {
        if raw_line.is_empty() {
            lines.push(String::new());
            continue;
        }
        let mut current = String::new();
        let mut current_w = 0usize;
        for word in raw_line.split_whitespace() {
            let word_w = display_width(word);
            if current_w == 0 {
                if word_w <= limit {
                    current.push_str(word);
                    current_w = word_w;
                } else {
                    push_broken_token(word, limit, &mut lines, &mut current, &mut current_w);
                }
            } else if current_w + 1 + word_w <= limit {
                current.push(' ');
                current.push_str(word);
                current_w += 1 + word_w;
            } else {
                lines.push(std::mem::take(&mut current));
                current_w = 0;
                if word_w <= limit {
                    current.push_str(word);
                    current_w = word_w;
                } else {
                    push_broken_token(word, limit, &mut lines, &mut current, &mut current_w);
                }
            }
        }
        if !current.is_empty() || lines.is_empty() {
            lines.push(current);
        }
    }
    if lines.is_empty() {
        lines.push(String::new());
    }
    lines
}

#[allow(dead_code)]
fn push_broken_token(
    token: &str,
    limit: usize,
    lines: &mut Vec<String>,
    current: &mut String,
    current_w: &mut usize,
) {
    for_each_grapheme(token, |grapheme| {
        let width = display_width(grapheme);
        if *current_w > 0 && *current_w + width > limit {
            lines.push(std::mem::take(current));
            *current_w = 0;
        }
        current.push_str(grapheme);
        *current_w += width;
        true
    });
}

/// Builds a single actionable list/menu row prefixed with `> ` (selected) or `"  "`,
/// clipped to `max_cells` display cells.
#[allow(dead_code)]
pub(in crate::tui) fn action_line(
    theme: &Theme,
    selected: bool,
    text: &str,
    max_cells: usize,
) -> Line<'static> {
    let prefix = action_prefix(selected);
    let prefix_w = display_width(prefix);
    let body = fit_cells(text, max_cells.saturating_sub(prefix_w));
    let line = Line::raw(format!("{prefix}{body}"));
    if selected {
        line.style(theme.role(ThemeRole::Selection))
    } else {
        line.style(theme.role(ThemeRole::Ink))
    }
}

/// Wraps prose at the smaller of `region_width` and 72 display cells.
#[allow(dead_code)]
pub(in crate::tui) fn wrap_prose(text: &str, region_width: usize) -> Vec<String> {
    wrap_cells(text, region_width.clamp(1, MAX_PROSE_WIDTH))
}

/// Clips a styled multi-span `line` to at most `max_cells` display cells at grapheme
/// boundaries, appending `…` when truncated.
#[allow(dead_code)]
pub(in crate::tui) fn clip_line_cells(line: &Line<'_>, max_cells: usize) -> Line<'static> {
    let total_w: usize = line
        .spans
        .iter()
        .map(|span| display_width(span.content.as_ref()))
        .sum();
    if total_w <= max_cells {
        let owned: Vec<Span<'static>> = line
            .spans
            .iter()
            .map(|span| Span::styled(span.content.as_ref().to_owned(), span.style))
            .collect();
        return Line::from(owned).style(line.style);
    }
    if max_cells == 0 {
        return Line::default().style(line.style);
    }
    if max_cells == 1 {
        let style = line.spans.first().map_or(line.style, |s| s.style);
        return Line::from(Span::styled(CELL_ELLIPSIS.to_string(), style)).style(line.style);
    }

    let budget = max_cells - 1;
    let mut out: Vec<Span<'static>> = Vec::new();
    let mut used = 0usize;
    let mut ellipsis_style = line.style;

    for span in &line.spans {
        let text = span.content.as_ref();
        let span_w = display_width(text);
        if used + span_w <= budget {
            out.push(Span::styled(text.to_owned(), span.style));
            used += span_w;
            ellipsis_style = span.style;
            continue;
        }
        let mut prefix = String::new();
        for_each_grapheme(text, |grapheme| {
            let g_w = display_width(grapheme);
            if used + g_w > budget {
                return false;
            }
            prefix.push_str(grapheme);
            used += g_w;
            true
        });
        if !prefix.is_empty() {
            out.push(Span::styled(prefix, span.style));
        }
        ellipsis_style = span.style;
        break;
    }

    out.push(Span::styled(CELL_ELLIPSIS.to_string(), ellipsis_style));
    Line::from(out).style(line.style)
}

/// Blank separator row used to divide related groups without box borders.
#[allow(dead_code)]
pub(in crate::tui) fn group_gap() -> Line<'static> {
    Line::raw("")
}

/// Minimum table width at which the `Reset` column is displayed.
pub(in crate::tui) const TABLE_RESET_MIN_WIDTH: u16 = 95;
/// Minimum table width at which the `Age` column is displayed.
pub(in crate::tui) const TABLE_AGE_MIN_WIDTH: u16 = 112;
/// Minimum and maximum eighth-block quota meter widths.
const MIN_METER_WIDTH: u16 = 6;
const MAX_METER_WIDTH: u16 = 24;
/// Fixed width of the `State` column when width permits full labels (`! Login required`).
const STATE_WIDE_WIDTH: u16 = 16;
const STATE_NARROW_WIDTH: u16 = 14;
/// Fixed width of the `Reset` and `Age` columns.
const RESET_COL_WIDTH: u16 = 14;
const AGE_COL_WIDTH: u16 = 11;
/// Extra cells alongside the quota meter (`" ~100%"` = 6 cells).
const QUOTA_PCT_SUFFIX_WIDTH: u16 = 6;

/// Responsive column rects/offsets for account quota tables (`Launch` and `Accounts`).
///
/// Fixed-width columns (`State`, `Quota`, `Reset`, `Age`) get `Constraint::Length`,
/// while `Account`, `Agent`, and `Window` share remaining width via `Constraint::Fill`
/// / `Constraint::Min`, aligning the table's right edge with `width`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[allow(dead_code)]
pub(in crate::tui) struct AccountTableCols {
    pub(in crate::tui) width: usize,
    pub(in crate::tui) prefix_w: usize,
    pub(in crate::tui) account: (usize, usize),
    pub(in crate::tui) agent: (usize, usize),
    pub(in crate::tui) state: (usize, usize),
    pub(in crate::tui) window: (usize, usize),
    pub(in crate::tui) quota: (usize, usize),
    pub(in crate::tui) meter_w: usize,
    pub(in crate::tui) reset: Option<(usize, usize)>,
    pub(in crate::tui) age: Option<(usize, usize)>,
    pub(in crate::tui) compact_labels: bool,
}

#[allow(dead_code)]
impl AccountTableCols {
    /// Computes column start offsets and widths for a table of `table_width` cells.
    pub(in crate::tui) fn compute(table_width: u16) -> Self {
        let w = usize::from(table_width);
        let row = Rect::new(0, 0, table_width, 1);
        let gap: u16 = if table_width >= 100 { 2 } else { 1 };
        let show_reset = table_width >= TABLE_RESET_MIN_WIDTH;
        let show_age = table_width >= TABLE_AGE_MIN_WIDTH;
        let meter_w = (table_width / 8).clamp(MIN_METER_WIDTH, MAX_METER_WIDTH);
        let quota_w =
            (meter_w + QUOTA_PCT_SUFFIX_WIDTH).max(if table_width >= 85 { 14 } else { 12 });
        let state_w = if table_width >= 75 {
            STATE_WIDE_WIDTH
        } else {
            STATE_NARROW_WIDTH
        };

        let [prefix_r, body_r] =
            Layout::horizontal([Constraint::Length(2), Constraint::Fill(1)]).areas(row);

        let span = |r: Rect| (usize::from(r.x), usize::from(r.width));

        if show_age {
            let [acct, agent, state, win, quota, reset, age] = Layout::horizontal([
                Constraint::Fill(3),
                Constraint::Fill(2),
                Constraint::Length(state_w),
                Constraint::Fill(2),
                Constraint::Length(quota_w),
                Constraint::Length(RESET_COL_WIDTH),
                Constraint::Length(AGE_COL_WIDTH),
            ])
            .spacing(gap)
            .areas(body_r);
            Self {
                width: w,
                prefix_w: usize::from(prefix_r.width),
                account: span(acct),
                agent: span(agent),
                state: span(state),
                window: span(win),
                quota: span(quota),
                meter_w: usize::from(meter_w),
                reset: Some(span(reset)),
                age: Some(span(age)),
                compact_labels: false,
            }
        } else if show_reset {
            let [acct, agent, state, win, quota, reset] = Layout::horizontal([
                Constraint::Fill(3),
                Constraint::Fill(2),
                Constraint::Length(state_w),
                Constraint::Fill(2),
                Constraint::Length(quota_w),
                Constraint::Length(RESET_COL_WIDTH),
            ])
            .spacing(gap)
            .areas(body_r);
            Self {
                width: w,
                prefix_w: usize::from(prefix_r.width),
                account: span(acct),
                agent: span(agent),
                state: span(state),
                window: span(win),
                quota: span(quota),
                meter_w: usize::from(meter_w),
                reset: Some(span(reset)),
                age: None,
                compact_labels: false,
            }
        } else {
            let [acct, agent, state, win, quota] = Layout::horizontal([
                Constraint::Fill(3),
                Constraint::Fill(2),
                Constraint::Length(state_w),
                Constraint::Fill(2),
                Constraint::Length(quota_w),
            ])
            .spacing(gap)
            .areas(body_r);
            Self {
                width: w,
                prefix_w: usize::from(prefix_r.width),
                account: span(acct),
                agent: span(agent),
                state: span(state),
                window: span(win),
                quota: span(quota),
                meter_w: usize::from(meter_w),
                reset: None,
                age: None,
                compact_labels: table_width < 88,
            }
        }
    }
}

/// Right-aligns `text` inside `col_width` display cells, clipping if needed.
#[allow(dead_code)]
pub(in crate::tui) fn fit_right(text: &str, col_width: usize) -> String {
    let fitted = fit_cells(text, col_width);
    let pad = col_width.saturating_sub(display_width(&fitted));
    format!("{}{fitted}", " ".repeat(pad))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn thin_meter_renders_half_cap_when_remainder_reaches_half_cell() {
        let render = |pct, width| {
            let (filled, empty) = thin_meter_segments(pct, width);
            format!("{filled}{empty}")
        };
        assert_eq!(render(0, 10), "──────────");
        assert_eq!(render(4, 10), "──────────");
        assert_eq!(render(5, 10), "╸─────────");
        assert_eq!(render(10, 10), "━─────────");
        assert_eq!(render(72, 10), "━━━━━━━───");
        assert_eq!(render(75, 10), "━━━━━━━╸──");
        assert_eq!(render(99, 10), "━━━━━━━━━╸");
        assert_eq!(render(100, 10), "━━━━━━━━━━");
        assert_eq!(render(120, 10), "━━━━━━━━━━");
        assert_eq!(render(50, 0), "");

        let theme = Theme::default();
        let spans = thin_meter_spans(
            10,
            75,
            ThemeRole::Healthy,
            ThemeRole::Supporting,
            false,
            &theme,
        );
        assert_eq!(spans.len(), 2);
        assert_eq!(spans[0].content.as_ref(), "━━━━━━━╸");
        assert_eq!(spans[0].style, theme.role(ThemeRole::Healthy));
        assert_eq!(spans[1].content.as_ref(), "──");
        assert_eq!(spans[1].style, theme.role(ThemeRole::Supporting));

        let selected = thin_meter_spans(
            10,
            75,
            ThemeRole::Healthy,
            ThemeRole::Supporting,
            true,
            &theme,
        );
        assert_eq!(selected.len(), 1);
        assert_eq!(selected[0].content.as_ref(), "━━━━━━━╸──");
        assert_eq!(selected[0].style, theme.role(ThemeRole::Selection));
    }
}
