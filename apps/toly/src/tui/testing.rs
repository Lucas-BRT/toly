//! `TestBackend` drawing, cell/style assertions, viewport fixtures, and deterministic text output
//! for TUI screen tests.

use super::theme::Theme;
use ratatui::Frame;
use ratatui::Terminal;
use ratatui::backend::TestBackend;
use ratatui::buffer::{Buffer, Cell};
use ratatui::layout::Rect;
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::Line;
use std::ffi::OsString;
use std::fmt;
use toly_store::ThemeSetting;

pub(super) mod fixtures;
mod tests;

/// Minimum supported terminal columns (`80x24`).
pub(super) const COLUMNS: u16 = 80;
/// Minimum supported terminal rows (`80x24`).
pub(super) const ROWS: u16 = 24;
/// Wide split-pane terminal columns (`128x38`).
pub(super) const WIDE_COLUMNS: u16 = 128;
/// Wide split-pane terminal rows (`128x38`).
pub(super) const WIDE_ROWS: u16 = 38;
/// Default ASCII selection prefix reserved at the start of an active row.
pub(super) const SELECTION_MARKER: &str = "> ";

/// Standard terminal viewports exercising stacked (`80x24`) and split-pane (`128x38`) layouts.
pub(super) const VIEWPORTS: [(u16, u16); 2] = [(COLUMNS, ROWS), (WIDE_COLUMNS, WIDE_ROWS)];

/// Named viewport dimensions for minimum (`80x24`) and wide (`128x38`) layout tests.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Viewport {
    pub(super) columns: u16,
    pub(super) rows: u16,
}

impl Viewport {
    /// Minimum supported stacked layout viewport (`80x24`).
    pub(super) const MINIMUM: Self = Self {
        columns: COLUMNS,
        rows: ROWS,
    };
    /// Wide split-pane layout viewport (`128x38`).
    pub(super) const WIDE: Self = Self {
        columns: WIDE_COLUMNS,
        rows: WIDE_ROWS,
    };
    /// Both standard layout viewports in `[MINIMUM, WIDE]` order.
    pub(super) const ALL: [Self; 2] = [Self::MINIMUM, Self::WIDE];

    /// Constructs a custom viewport of `columns` by `rows`.
    pub(super) const fn new(columns: u16, rows: u16) -> Self {
        Self { columns, rows }
    }

    /// Full terminal rectangle for this viewport.
    pub(super) const fn area(self) -> Rect {
        Rect::new(0, 0, self.columns, self.rows)
    }

    /// Zero-based row index of the reserved footer (always the last physical row).
    pub(super) const fn footer_row(self) -> u16 {
        self.rows.saturating_sub(1)
    }
}

impl fmt::Display for Viewport {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}x{}", self.columns, self.rows)
    }
}

/// Explicit terminal colour capability fixtures for style and escape-degradation assertions.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum ColorCapability {
    /// `NO_COLOR=1`: no foreground or background colours may be emitted.
    Monochrome,
    /// Basic 16-color ANSI palette only (no `Color::Indexed` or `Color::Rgb`).
    Basic16,
    /// Up to 256 indexed colours (no `Color::Rgb`).
    Ansi256,
    /// Full 24-bit RGB colour support.
    TrueColor,
}

impl ColorCapability {
    /// Environment variables representing this terminal capability.
    pub(super) const fn env_vars(self) -> &'static [(&'static str, &'static str)] {
        match self {
            Self::Monochrome => &[("NO_COLOR", "1")],
            Self::Basic16 => &[("TERM", "ansi")],
            Self::Ansi256 => &[("TERM", "xterm-256color")],
            Self::TrueColor => &[("COLORTERM", "truecolor")],
        }
    }

    /// Resolves a [`Theme`] under `setting` with this capability's environment variables.
    pub(super) fn theme(self, setting: ThemeSetting) -> Theme {
        let vars = self.env_vars();
        Theme::resolve(setting, |name| {
            vars.iter()
                .find(|(key, _)| *key == name)
                .map(|(_, value)| OsString::from(value))
        })
    }

    /// Resolves the default native (`ThemeSetting::Auto`) theme for this capability.
    pub(super) fn native_theme(self) -> Theme {
        self.theme(ThemeSetting::Auto)
    }

    /// Whether `color` is permitted under this terminal capability.
    pub(super) const fn allows_color(self, color: Color) -> bool {
        match self {
            Self::Monochrome => matches!(color, Color::Reset),
            Self::Basic16 => !matches!(color, Color::Rgb(_, _, _) | Color::Indexed(_)),
            Self::Ansi256 => !matches!(color, Color::Rgb(_, _, _)),
            Self::TrueColor => true,
        }
    }

    /// Checks every cell in `buffer` for colours forbidden by this capability.
    pub(super) fn check_buffer(self, buffer: &Buffer) -> Result<(), String> {
        let area = buffer.area;
        for y in area.top()..area.bottom() {
            for x in area.left()..area.right() {
                let cell = &buffer[(x, y)];
                if !self.allows_color(cell.fg) || !self.allows_color(cell.bg) {
                    return Err(format!(
                        "disallowed colour under {self:?} at ({x}, {y}) symbol={:?} fg={:?} bg={:?}",
                        cell.symbol(),
                        cell.fg,
                        cell.bg
                    ));
                }
            }
        }
        Ok(())
    }
}

/// Display width of `text` in terminal cells, accounting for wide glyphs and zero-width
/// combining marks.
pub(super) fn display_cells(text: &str) -> usize {
    Line::raw(text).width()
}

/// Deterministic row strings extracted from `buffer`, skipping trailing empty continuation cells
/// placed after multi-width glyphs.
pub(super) fn buffer_to_rows(buffer: &Buffer) -> Vec<String> {
    let area = buffer.area;
    let mut rows = Vec::with_capacity(usize::from(area.height));
    for y in area.top()..area.bottom() {
        let mut line = String::with_capacity(usize::from(area.width));
        let mut skip = 0usize;
        for x in area.left()..area.right() {
            let cell = &buffer[(x, y)];
            let sym = cell.symbol();
            if skip > 0 {
                skip -= 1;
                if sym == " " {
                    continue;
                }
            }
            line.push_str(sym);
            let width = display_cells(sym);
            if width > 1 {
                skip = width - 1;
            }
        }
        rows.push(line);
    }
    rows
}

/// Deterministic whole-screen text with trailing spaces trimmed on each line and a trailing newline.
pub(super) fn buffer_to_text(buffer: &Buffer) -> String {
    let trimmed: Vec<String> = buffer_to_rows(buffer)
        .into_iter()
        .map(|row| row.trim_end().to_owned())
        .collect();
    format!("{}\n", trimmed.join("\n"))
}

/// Captured `TestBackend` frame supporting exact cell/style, viewport bounds, footer, and
/// selection-marker assertions.
#[derive(Debug, Clone)]
pub(super) struct RenderedFrame {
    viewport: Viewport,
    buffer: Buffer,
}

impl RenderedFrame {
    /// Draws a frame into a `TestBackend` sized to `viewport` and captures the resulting buffer.
    pub(super) fn draw(viewport: Viewport, draw: impl FnOnce(&mut Frame<'_>)) -> Self {
        let mut terminal = Terminal::new(TestBackend::new(viewport.columns, viewport.rows))
            .expect("test terminal");
        terminal.draw(draw).expect("draw");
        Self {
            viewport,
            buffer: terminal.backend().buffer().clone(),
        }
    }

    /// Draws a frame into a `TestBackend` of `columns`x`rows`.
    pub(super) fn draw_at(columns: u16, rows: u16, draw: impl FnOnce(&mut Frame<'_>)) -> Self {
        Self::draw(Viewport::new(columns, rows), draw)
    }

    /// Draws the same render closure across both standard viewports (`80x24` and `128x38`).
    pub(super) fn draw_both_viewports(
        mut draw: impl FnMut(Viewport, &mut Frame<'_>),
    ) -> [(Viewport, Self); 2] {
        [
            (
                Viewport::MINIMUM,
                Self::draw(Viewport::MINIMUM, |frame| draw(Viewport::MINIMUM, frame)),
            ),
            (
                Viewport::WIDE,
                Self::draw(Viewport::WIDE, |frame| draw(Viewport::WIDE, frame)),
            ),
        ]
    }

    /// Wraps an already constructed `Buffer` for direct cell/bounds testing.
    pub(super) const fn from_buffer(buffer: Buffer) -> Self {
        let viewport = Viewport::new(buffer.area.width, buffer.area.height);
        Self { viewport, buffer }
    }

    /// Viewport dimensions used to render this frame.
    pub(super) const fn viewport(&self) -> Viewport {
        self.viewport
    }

    /// Underlying `TestBackend` buffer.
    pub(super) const fn buffer(&self) -> &Buffer {
        &self.buffer
    }

    /// Deterministic row strings at full viewport width.
    pub(super) fn rows(&self) -> Vec<String> {
        buffer_to_rows(&self.buffer)
    }

    /// Deterministic trimmed text representation ending with a newline.
    pub(super) fn text(&self) -> String {
        buffer_to_text(&self.buffer)
    }

    /// Rows joined with collapsed internal whitespace, independent of spacing layout.
    pub(super) fn single_spaced_text(&self) -> String {
        with_single_spaces(&self.rows())
    }

    /// Returns the rendered cell at `(x, y)`, or `None` if out of bounds.
    pub(super) fn cell(&self, x: u16, y: u16) -> Option<&Cell> {
        self.buffer.cell((x, y))
    }

    /// Finds the first `(x, y)` cell coordinates of `needle`, using display-cell width for `x`.
    pub(super) fn find_text(&self, needle: &str) -> Option<(u16, u16)> {
        if needle.is_empty() {
            return None;
        }
        for (row_idx, row) in self.rows().iter().enumerate() {
            if let Some(byte_idx) = row.find(needle) {
                let x = u16::try_from(display_cells(&row[..byte_idx])).ok()?;
                let y = u16::try_from(row_idx).ok()?;
                return Some((self.buffer.area.x + x, self.buffer.area.y + y));
            }
        }
        None
    }

    /// Returns `(start_x, y, cells)` for the grapheme-leading cells covered by `needle`.
    pub(super) fn cells_for_text(&self, needle: &str) -> Option<(u16, u16, Vec<&Cell>)> {
        let (start_x, y) = self.find_text(needle)?;
        let width = u16::try_from(display_cells(needle)).ok()?;
        let mut cells = Vec::new();
        let mut x = start_x;
        let end_x = start_x.saturating_add(width);
        while x < end_x {
            let cell = self.cell(x, y)?;
            let step = u16::try_from(display_cells(cell.symbol()).max(1)).ok()?;
            cells.push(cell);
            x = x.saturating_add(step);
        }
        Some((start_x, y, cells))
    }

    /// Verifies that the cell at `(x, y)` exists and has `expected_symbol`.
    pub(super) fn check_cell_symbol(
        &self,
        x: u16,
        y: u16,
        expected_symbol: &str,
    ) -> Result<(), String> {
        let Some(cell) = self.cell(x, y) else {
            return Err(format!(
                "cell ({x}, {y}) is out of bounds for viewport {}",
                self.viewport
            ));
        };
        if cell.symbol() != expected_symbol {
            return Err(format!(
                "cell ({x}, {y}) symbol mismatch at {}: expected {:?}, got {:?}",
                self.viewport,
                expected_symbol,
                cell.symbol()
            ));
        }
        Ok(())
    }

    /// Asserts that `(x, y)` is in bounds and holds `expected_symbol`.
    #[track_caller]
    pub(super) fn assert_cell_symbol(&self, x: u16, y: u16, expected_symbol: &str) {
        if let Err(err) = self.check_cell_symbol(x, y, expected_symbol) {
            panic!("{err}");
        }
    }

    /// Verifies that the cell at `(x, y)` matches `expected_style` (`fg`, `bg`, `modifier`).
    pub(super) fn check_cell_style(
        &self,
        x: u16,
        y: u16,
        expected_style: Style,
    ) -> Result<(), String> {
        let Some(cell) = self.cell(x, y) else {
            return Err(format!(
                "cell ({x}, {y}) is out of bounds for viewport {}",
                self.viewport
            ));
        };
        let actual = cell.style();
        let want_foreground = expected_style.fg.unwrap_or(Color::Reset);
        let want_background = expected_style.bg.unwrap_or(Color::Reset);
        if actual.fg != Some(want_foreground)
            || actual.bg != Some(want_background)
            || actual.add_modifier != expected_style.add_modifier
        {
            return Err(format!(
                "cell ({x}, {y}) style mismatch at {}: expected fg={want_foreground:?} bg={want_background:?} mods={:?}, got fg={:?} bg={:?} mods={:?}",
                self.viewport, expected_style.add_modifier, cell.fg, cell.bg, cell.modifier
            ));
        }
        Ok(())
    }

    /// Asserts that `(x, y)` matches `expected_style`.
    #[track_caller]
    pub(super) fn assert_cell_style(&self, x: u16, y: u16, expected_style: Style) {
        if let Err(err) = self.check_cell_style(x, y, expected_style) {
            panic!("{err}");
        }
    }

    /// Verifies that `(x, y)` includes all bits of `modifier`.
    pub(super) fn check_cell_modifier(
        &self,
        x: u16,
        y: u16,
        modifier: Modifier,
    ) -> Result<(), String> {
        let Some(cell) = self.cell(x, y) else {
            return Err(format!(
                "cell ({x}, {y}) is out of bounds for viewport {}",
                self.viewport
            ));
        };
        if !cell.modifier.contains(modifier) {
            return Err(format!(
                "cell ({x}, {y}) missing modifier {modifier:?} at {} (actual: {:?})",
                self.viewport, cell.modifier
            ));
        }
        Ok(())
    }

    /// Asserts that every cell covering `needle` satisfies `predicate`.
    #[track_caller]
    pub(super) fn assert_text_style(
        &self,
        needle: &str,
        predicate: impl Fn(&Cell) -> bool,
        description: &str,
    ) {
        let Some((start_x, y, cells)) = self.cells_for_text(needle) else {
            panic!(
                "missing text `{needle}` when checking style ({description}) at {}:\n{}",
                self.viewport,
                self.text()
            );
        };
        for (idx, cell) in cells.iter().enumerate() {
            assert!(
                predicate(cell),
                "style check `{description}` failed for `{needle}` cell #{idx} at ({}, {y}) in {}: fg={:?} bg={:?} mod={:?}",
                usize::from(start_x) + idx,
                self.viewport,
                cell.fg,
                cell.bg,
                cell.modifier
            );
        }
    }

    /// Verifies that every cell in the buffer conforms to `capability`.
    pub(super) fn check_color_capability(&self, capability: ColorCapability) -> Result<(), String> {
        capability.check_buffer(&self.buffer)
    }

    /// Asserts that every cell in the buffer conforms to `capability`.
    #[track_caller]
    pub(super) fn assert_color_capability(&self, capability: ColorCapability) {
        if let Err(err) = self.check_color_capability(capability) {
            panic!("{err}");
        }
    }

    /// Shorthand asserting no foreground or background colours were emitted (`NO_COLOR`).
    #[track_caller]
    pub(super) fn assert_monochrome(&self) {
        self.assert_color_capability(ColorCapability::Monochrome);
    }

    /// Verifies viewport bounds, display-cell widths per row, and intact multi-width glyphs.
    pub(super) fn check_bounds(&self) -> Result<(), String> {
        let area = self.buffer.area;
        if area.width != self.viewport.columns || area.height != self.viewport.rows {
            return Err(format!(
                "buffer size {}x{} does not match viewport {}",
                area.width, area.height, self.viewport
            ));
        }
        for y in area.top()..area.bottom() {
            let mut skip = 0usize;
            for x in area.left()..area.right() {
                let cell = &self.buffer[(x, y)];
                let sym = cell.symbol();
                if skip > 0 {
                    skip -= 1;
                    if sym != " " {
                        return Err(format!(
                            "wide-glyph continuation cell overwritten at ({x}, {y}) by {sym:?} in {}",
                            self.viewport
                        ));
                    }
                    continue;
                }
                let width = display_cells(sym);
                if width > 1 {
                    let span_end = usize::from(x) + width;
                    if span_end > usize::from(area.right()) {
                        return Err(format!(
                            "wide glyph {sym:?} (width {width}) overflows right edge at ({x}, {y}) in {}",
                            self.viewport
                        ));
                    }
                    skip = width - 1;
                }
            }
        }
        let rows = self.rows();
        if rows.len() != usize::from(self.viewport.rows) {
            return Err(format!(
                "unexpected row count: expected {}, got {}",
                self.viewport.rows,
                rows.len()
            ));
        }
        for (idx, row) in rows.iter().enumerate() {
            let cells = display_cells(row);
            if cells != usize::from(self.viewport.columns) {
                return Err(format!(
                    "row {idx} display-cell width mismatch at {}: expected {}, got {cells}: {row}",
                    self.viewport, self.viewport.columns
                ));
            }
        }
        Ok(())
    }

    /// Asserts viewport bounds, row display-cell widths, and wide-glyph integrity.
    #[track_caller]
    pub(super) fn assert_bounds(&self) {
        if let Err(err) = self.check_bounds() {
            panic!("{err}");
        }
    }

    /// Verifies that the reserved bottom footer row (`y = rows - 1`) is non-empty and contains all
    /// `required_hints`.
    pub(super) fn check_reserved_footer(&self, required_hints: &[&str]) -> Result<(), String> {
        let rows = self.rows();
        let footer_idx = usize::from(self.viewport.footer_row());
        let Some(raw_footer) = rows.get(footer_idx) else {
            return Err(format!(
                "missing footer row {footer_idx} for viewport {}",
                self.viewport
            ));
        };
        let normalized: String = raw_footer.split_whitespace().collect::<Vec<_>>().join(" ");
        if normalized.is_empty() {
            return Err(format!(
                "reserved footer row {footer_idx} is blank at {}",
                self.viewport
            ));
        }
        for hint in required_hints {
            if !normalized.contains(hint) {
                return Err(format!(
                    "reserved footer missing `{hint}` on row {footer_idx} at {}; got: `{normalized}`",
                    self.viewport
                ));
            }
        }
        Ok(())
    }

    /// Asserts that the reserved bottom footer row contains every hint in `required_hints`.
    #[track_caller]
    pub(super) fn assert_reserved_footer(&self, required_hints: &[&str]) {
        if let Err(err) = self.check_reserved_footer(required_hints) {
            panic!("{err}");
        }
    }

    /// Verifies that `marker` appears exactly once across the rendered screen.
    pub(super) fn check_unique_marker(&self, marker: &str) -> Result<(), String> {
        if marker.is_empty() {
            return Err("unique marker must not be empty".to_owned());
        }
        let rows = self.rows();
        let mut positions = Vec::new();
        for (row_idx, row) in rows.iter().enumerate() {
            let count = row.matches(marker).count();
            for _ in 0..count {
                positions.push(row_idx);
            }
        }
        match positions.len() {
            1 => Ok(()),
            0 => Err(format!(
                "missing unique marker `{marker}` at {} in:\n{}",
                self.viewport,
                self.text()
            )),
            total => Err(format!(
                "expected unique marker `{marker}` once at {}, found {total} times on rows {positions:?}:\n{}",
                self.viewport,
                self.text()
            )),
        }
    }

    /// Asserts that `marker` appears exactly once across the rendered screen.
    #[track_caller]
    pub(super) fn assert_unique_marker(&self, marker: &str) {
        if let Err(err) = self.check_unique_marker(marker) {
            panic!("{err}");
        }
    }

    /// Asserts border-agnostic layout invariants (bounds, colour capability, reserved footer,
    /// unique selection marker, and required fragments) and returns single-spaced text.
    #[track_caller]
    pub(super) fn assert_layout_invariants(
        &self,
        capability: ColorCapability,
        footer_hints: &[&str],
        marker: &str,
        required: &[&str],
    ) -> String {
        self.assert_bounds();
        self.assert_color_capability(capability);
        self.assert_reserved_footer(footer_hints);
        self.assert_unique_marker(marker);
        let text = self.single_spaced_text();
        for needle in required {
            assert!(
                text.contains(needle),
                "missing `{needle}` at {} in:\n{text}",
                self.viewport
            );
        }
        text
    }
}

/// The rows of a screen of size `columns`x`rows` after `draw`, with every cell.
pub(super) fn rows_drawn_at(
    columns: u16,
    rows: u16,
    draw: impl FnOnce(&mut Frame<'_>),
) -> Vec<String> {
    RenderedFrame::draw_at(columns, rows, draw).rows()
}

/// The rows of a screen of the minimum `80x24` size after `draw`, with every cell.
pub(super) fn rows_drawn(draw: impl FnOnce(&mut Frame<'_>)) -> Vec<String> {
    rows_drawn_at(COLUMNS, ROWS, draw)
}

/// `rows` as one text, each run of spaces as one, so that a test does not depend on how
/// a line is laid out.
pub(super) fn with_single_spaces(rows: &[String]) -> String {
    rows.iter()
        .map(|row| row.split_whitespace().collect::<Vec<_>>().join(" "))
        .collect::<Vec<_>>()
        .join("\n")
}

/// Asserts panel border integrity and presence of `required` fragments completely in RAM.
#[track_caller]
pub(super) fn assert_frame_invariants(
    columns: u16,
    rows: u16,
    required: &[&str],
    draw: impl FnOnce(&mut Frame<'_>),
) -> String {
    let captured = RenderedFrame::draw_at(columns, rows, draw);
    captured.assert_bounds();
    let raw_rows = captured.rows();
    assert_eq!(raw_rows.len(), usize::from(rows), "unexpected row count");
    assert!(
        raw_rows
            .first()
            .is_some_and(|r| r.starts_with('╭') && r.ends_with('╮')),
        "top panel border broken at {columns}x{rows}:\n{}",
        raw_rows.join("\n")
    );
    assert!(
        raw_rows
            .last()
            .is_some_and(|r| r.starts_with('╰') && r.ends_with('╯')),
        "bottom panel border broken at {columns}x{rows}:\n{}",
        raw_rows.join("\n")
    );
    for (idx, row) in raw_rows.iter().enumerate() {
        assert_eq!(
            display_cells(row),
            usize::from(columns),
            "row {idx} width mismatch at {columns}x{rows}: {row}"
        );
        if idx > 0 && idx + 1 < raw_rows.len() {
            assert!(
                row.starts_with('│') && row.ends_with('│'),
                "side border overwritten on row {idx} at {columns}x{rows}: {row}"
            );
        }
    }
    let text = with_single_spaces(&raw_rows);
    for needle in required {
        assert!(
            text.contains(needle),
            "missing `{needle}` at {columns}x{rows} in:\n{text}"
        );
    }
    text
}
