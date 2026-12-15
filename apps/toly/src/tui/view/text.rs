//! Display-cell width fitting, grapheme-safe clipping, wrapping, and selection prefixes.

#![cfg_attr(not(test), allow(dead_code))]

use crate::tui::theme::{Theme, ThemeRole};
use ratatui::style::Style;
use ratatui::text::{Line, Span};

/// Two-cell ASCII selection prefix for the single focused actionable row.
pub(in crate::tui) const SELECTION_PREFIX: &str = "> ";
/// Two-cell blank alignment prefix for unfocused peer rows.
pub(in crate::tui) const UNSELECTED_PREFIX: &str = "  ";
/// Single-cell ellipsis used when fitting text to a cell budget.
const CELL_ELLIPSIS: char = '\u{2026}';
/// Maximum prose wrapping width in display cells per Section 5.
const MAX_PROSE_WIDTH: usize = 72;

/// Returns `"> "` when `selected` is true and `"  "` otherwise.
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
