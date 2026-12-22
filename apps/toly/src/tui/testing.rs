//! `TestBackend` drawing, cell/style assertions, viewport fixtures, and deterministic text output
//! for TUI screen tests.

use super::theme::{Theme, ThemeRole};
use ratatui::Frame;
use ratatui::Terminal;
use ratatui::backend::TestBackend;
use ratatui::buffer::{Buffer, Cell};
use ratatui::layout::Rect;
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::Line;
use std::ffi::OsString;
use std::fmt;
use std::path::PathBuf;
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
/// Compact target viewport columns (`80x24`).
pub(super) const COMPACT_COLUMNS: u16 = 80;
/// Compact target viewport rows (`80x24`).
pub(super) const COMPACT_ROWS: u16 = 24;
/// Laptop target viewport columns (`120x40`).
pub(super) const LAPTOP_COLUMNS: u16 = 120;
/// Laptop target viewport rows (`120x40`).
pub(super) const LAPTOP_ROWS: u16 = 40;
/// Full-screen target viewport columns (`200x55`).
pub(super) const FULL_SCREEN_COLUMNS: u16 = 200;
/// Full-screen target viewport rows (`200x55`).
pub(super) const FULL_SCREEN_ROWS: u16 = 55;
/// Default Unicode selection prefix reserved at the start of an active row.
pub(super) const SELECTION_MARKER: &str = "▸ ";

/// Standard terminal viewports exercising stacked (`80x24`) and split-pane (`128x38`) layouts.
pub(super) const VIEWPORTS: [(u16, u16); 2] = [(COLUMNS, ROWS), (WIDE_COLUMNS, WIDE_ROWS)];

/// Section 5 target viewports (`80x24`, `120x40`, `200x55`).
#[allow(dead_code)]
pub(super) const TARGET_VIEWPORTS: [(u16, u16); 3] = [
    (COMPACT_COLUMNS, COMPACT_ROWS),
    (LAPTOP_COLUMNS, LAPTOP_ROWS),
    (FULL_SCREEN_COLUMNS, FULL_SCREEN_ROWS),
];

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
    /// Compact tier target viewport (`80x24`).
    pub(super) const COMPACT: Self = Self {
        columns: COMPACT_COLUMNS,
        rows: COMPACT_ROWS,
    };
    /// Laptop tier target viewport (`120x40`).
    pub(super) const LAPTOP: Self = Self {
        columns: LAPTOP_COLUMNS,
        rows: LAPTOP_ROWS,
    };
    /// Full-screen tier target viewport (`200x55`).
    pub(super) const FULL_SCREEN: Self = Self {
        columns: FULL_SCREEN_COLUMNS,
        rows: FULL_SCREEN_ROWS,
    };
    /// Both legacy layout viewports in `[MINIMUM, WIDE]` order.
    pub(super) const ALL: [Self; 2] = [Self::MINIMUM, Self::WIDE];
    /// Three Section 5 target viewports in `[COMPACT, LAPTOP, FULL_SCREEN]` order.
    pub(super) const TARGETS: [Self; 3] = [Self::COMPACT, Self::LAPTOP, Self::FULL_SCREEN];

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
    /// Full 24-bit RGB colour support.
    TrueColor,
}

impl ColorCapability {
    /// Environment variables representing this terminal capability.
    pub(super) const fn env_vars(self) -> &'static [(&'static str, &'static str)] {
        match self {
            Self::Monochrome => &[("NO_COLOR", "1")],
            Self::TrueColor => &[],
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

/// Recorded useful content spans within a frame body, used to verify Section 5 density
/// and non-overlapping bounds.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(in crate::tui) struct RecordedExtents {
    rects: Vec<Rect>,
}

impl RecordedExtents {
    /// Creates an empty extent recorder.
    pub(in crate::tui) const fn new() -> Self {
        Self { rects: Vec::new() }
    }

    /// Records a rendered content rectangle (ignoring empty rects).
    pub(in crate::tui) fn record(&mut self, rect: Rect) {
        if rect.width > 0 && rect.height > 0 {
            self.rects.push(rect);
        }
    }

    /// Records a single-row horizontal span `(x..x+width)` at row `y`.
    pub(in crate::tui) fn record_span(&mut self, x: u16, y: u16, width: u16) {
        self.record(Rect::new(x, y, width, 1));
    }

    /// All recorded content rectangles.
    pub(in crate::tui) fn rects(&self) -> &[Rect] {
        &self.rects
    }

    /// Whether `(x, y)` falls inside at least one recorded extent.
    pub(in crate::tui) fn contains_cell(&self, x: u16, y: u16) -> bool {
        self.rects.iter().any(|rect| {
            x >= rect.left() && x < rect.right() && y >= rect.top() && y < rect.bottom()
        })
    }
}

/// Measured body occupancy metrics for the Section 5 density check.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::tui) struct BodyDensity {
    pub(in crate::tui) available_cells: usize,
    pub(in crate::tui) occupied_cells: usize,
    pub(in crate::tui) available_rows: usize,
    pub(in crate::tui) occupied_rows: usize,
    pub(in crate::tui) usable_width: usize,
    pub(in crate::tui) max_used_width: usize,
}

impl BodyDensity {
    /// Empty cells in the available body (excluding unused gutters).
    pub(in crate::tui) const fn empty_cells(&self) -> usize {
        self.available_cells.saturating_sub(self.occupied_cells)
    }

    /// Verifies Section 5 density: when applicable data is available (`has_more_data`),
    /// neither the whole body nor either axis leaves more than one third empty.
    pub(in crate::tui) fn check(&self, has_more_data: bool) -> Result<(), String> {
        if !has_more_data || self.available_cells == 0 {
            return Ok(());
        }
        if self.available_rows > 0 && self.occupied_rows * 3 < self.available_rows * 2 {
            return Err(format!(
                "vertical body density too low: occupied {}/{} rows (< 2/3)",
                self.occupied_rows, self.available_rows
            ));
        }
        if self.usable_width > 0 && self.max_used_width * 3 < self.usable_width * 2 {
            return Err(format!(
                "horizontal body density too low: used {}/{} columns (< 2/3)",
                self.max_used_width, self.usable_width
            ));
        }
        if self.occupied_cells * 3 < self.available_cells * 2 {
            return Err(format!(
                "body density too low: occupied {}/{} cells ({} empty > 1/3)",
                self.occupied_cells,
                self.available_cells,
                self.empty_cells()
            ));
        }
        Ok(())
    }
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

    /// Draws the same render closure across both legacy viewports (`80x24` and `128x38`).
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

    /// Draws the same render closure across all three Section 5 target viewports (`80x24`, `120x40`, `200x55`).
    pub(super) fn draw_target_viewports(
        mut draw: impl FnMut(Viewport, &mut Frame<'_>),
    ) -> [(Viewport, Self); 3] {
        [
            (
                Viewport::COMPACT,
                Self::draw(Viewport::COMPACT, |frame| draw(Viewport::COMPACT, frame)),
            ),
            (
                Viewport::LAPTOP,
                Self::draw(Viewport::LAPTOP, |frame| draw(Viewport::LAPTOP, frame)),
            ),
            (
                Viewport::FULL_SCREEN,
                Self::draw(Viewport::FULL_SCREEN, |frame| {
                    draw(Viewport::FULL_SCREEN, frame);
                }),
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

    /// Verifies that every cell covering `needle` matches the semantic `role` under `theme`.
    pub(super) fn check_text_role(
        &self,
        needle: &str,
        theme: &Theme,
        role: ThemeRole,
    ) -> Result<(), String> {
        let Some((start_x, y, cells)) = self.cells_for_text(needle) else {
            return Err(format!(
                "missing text `{needle}` when checking role {role:?} at {}:\n{}",
                self.viewport,
                self.text()
            ));
        };
        let expected = theme.role(role);
        let want_foreground = expected.fg.unwrap_or(Color::Reset);
        let want_background = expected.bg.unwrap_or(Color::Reset);
        for (idx, cell) in cells.iter().enumerate() {
            if cell.fg != want_foreground
                || cell.bg != want_background
                || !cell.modifier.contains(expected.add_modifier)
            {
                return Err(format!(
                    "semantic role {role:?} mismatch for `{needle}` cell #{idx} at ({}, {y}) in {}: expected fg={want_foreground:?} bg={want_background:?} mods>={:?}, got fg={:?} bg={:?} mods={:?}",
                    usize::from(start_x) + idx,
                    self.viewport,
                    expected.add_modifier,
                    cell.fg,
                    cell.bg,
                    cell.modifier
                ));
            }
        }
        Ok(())
    }

    /// Asserts that every cell covering `needle` matches the semantic `role` under `theme`.
    #[track_caller]
    pub(super) fn assert_text_role(&self, needle: &str, theme: &Theme, role: ThemeRole) {
        if let Err(err) = self.check_text_role(needle, theme, role) {
            panic!("{err}");
        }
    }

    /// Verifies that every cell covering `needle` includes `modifier`.
    pub(super) fn check_text_has_modifier(
        &self,
        needle: &str,
        modifier: Modifier,
    ) -> Result<(), String> {
        let Some((start_x, y, cells)) = self.cells_for_text(needle) else {
            return Err(format!(
                "missing text `{needle}` when checking modifier {modifier:?} at {}:\n{}",
                self.viewport,
                self.text()
            ));
        };
        for (idx, cell) in cells.iter().enumerate() {
            if !cell.modifier.contains(modifier) {
                return Err(format!(
                    "missing modifier {modifier:?} for `{needle}` cell #{idx} at ({}, {y}) in {} (actual: {:?})",
                    usize::from(start_x) + idx,
                    self.viewport,
                    cell.modifier
                ));
            }
        }
        Ok(())
    }

    /// Asserts that every cell covering `needle` includes `modifier`.
    #[track_caller]
    pub(super) fn assert_text_has_modifier(&self, needle: &str, modifier: Modifier) {
        if let Err(err) = self.check_text_has_modifier(needle, modifier) {
            panic!("{err}");
        }
    }

    /// Asserts multiple `(text, ThemeRole)` semantic colour expectations on this frame.
    #[track_caller]
    pub(super) fn assert_theme_roles(&self, theme: &Theme, checks: &[(&str, ThemeRole)]) {
        for &(needle, role) in checks {
            self.assert_text_role(needle, theme, role);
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

    /// Verifies that footer row `footer_y` is non-empty and contains all `required_hints`.
    pub(super) fn check_footer_at(
        &self,
        footer_y: u16,
        required_hints: &[&str],
    ) -> Result<(), String> {
        let rows = self.rows();
        let footer_idx = usize::from(footer_y);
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

    /// Asserts that footer row `footer_y` contains every hint in `required_hints`.
    #[track_caller]
    pub(super) fn assert_footer_at(&self, footer_y: u16, required_hints: &[&str]) {
        if let Err(err) = self.check_footer_at(footer_y, required_hints) {
            panic!("{err}");
        }
    }

    /// Verifies that the reserved bottom footer row (`y = rows - 1`) is non-empty and contains all
    /// `required_hints`.
    pub(super) fn check_reserved_footer(&self, required_hints: &[&str]) -> Result<(), String> {
        self.check_footer_at(self.viewport.footer_row(), required_hints)
    }

    /// Verifies that every recorded extent fits inside `body` and never overlaps `gutter`.
    pub(super) fn check_recorded_extents(
        &self,
        body: Rect,
        gutter: Option<Rect>,
        recorded: &RecordedExtents,
    ) -> Result<(), String> {
        for rect in recorded.rects() {
            if rect.left() < body.left()
                || rect.right() > body.right()
                || rect.top() < body.top()
                || rect.bottom() > body.bottom()
            {
                return Err(format!(
                    "recorded extent {rect:?} escapes body {body:?} at {}",
                    self.viewport
                ));
            }
            if let Some(g) = gutter
                && rect.intersects(g)
            {
                return Err(format!(
                    "recorded extent {rect:?} overlaps gutter {g:?} at {}",
                    self.viewport
                ));
            }
        }
        Ok(())
    }

    /// Measures occupied body cells, rows, and columns from non-whitespace rendered cells
    /// (excluding unused gutters, empty rows, and unrecorded padding).
    pub(super) fn measure_density(
        &self,
        body: Rect,
        gutter: Option<Rect>,
        recorded: Option<&RecordedExtents>,
    ) -> BodyDensity {
        let mut available_cells = 0usize;
        let mut occupied_cells = 0usize;
        let mut occupied_rows = 0usize;
        let mut max_used_width = 0usize;
        let gutter_w = gutter.map_or(0usize, |g| usize::from(g.width));
        let usable_width = usize::from(body.width).saturating_sub(gutter_w);

        for y in body.top()..body.bottom() {
            let gutter_active = gutter
                .filter(|g| y >= g.top() && y < g.bottom() && g.width > 0)
                .filter(|g| g.left() >= body.left() && g.right() <= body.right());
            let segments: [(u16, u16); 2] = match gutter_active {
                Some(g) => [(body.left(), g.left()), (g.right(), body.right())],
                None => [(body.left(), body.right()), (body.right(), body.right())],
            };
            let row_capacity = usize::from(body.width)
                .saturating_sub(gutter_active.map_or(0usize, |g| usize::from(g.width)));
            available_cells += row_capacity;

            let mut row_occupied = 0usize;
            for (seg_left, seg_right) in segments {
                if seg_left >= seg_right {
                    continue;
                }
                let mut leftmost: Option<u16> = None;
                let mut rightmost: Option<u16> = None;
                for x in seg_left..seg_right {
                    let Some(cell) = self.cell(x, y) else {
                        continue;
                    };
                    if cell.symbol().trim().is_empty() {
                        continue;
                    }
                    if let Some(extents) = recorded
                        && !extents.contains_cell(x, y)
                    {
                        continue;
                    }
                    leftmost = Some(leftmost.map_or(x, |min_x| min_x.min(x)));
                    rightmost = Some(rightmost.map_or(x, |max_x| max_x.max(x)));
                }
                if let (Some(l), Some(r)) = (leftmost, rightmost) {
                    row_occupied += usize::from(r - l + 1);
                }
            }
            if row_occupied > 0 {
                occupied_rows += 1;
                occupied_cells += row_occupied;
                max_used_width = max_used_width.max(row_occupied);
            }
        }

        BodyDensity {
            available_cells,
            occupied_cells,
            available_rows: usize::from(body.height),
            occupied_rows,
            usable_width,
            max_used_width,
        }
    }

    /// Checks recorded extent bounds and Section 5 body density across both axes.
    pub(super) fn check_body_density(
        &self,
        body: Rect,
        gutter: Option<Rect>,
        recorded: Option<&RecordedExtents>,
        has_more_data: bool,
    ) -> Result<BodyDensity, String> {
        if let Some(extents) = recorded {
            self.check_recorded_extents(body, gutter, extents)?;
        }
        let density = self.measure_density(body, gutter, recorded);
        density.check(has_more_data)?;
        Ok(density)
    }

    /// Asserts recorded extent bounds and Section 5 body density across both axes.
    #[track_caller]
    pub(super) fn assert_body_density(
        &self,
        body: Rect,
        gutter: Option<Rect>,
        recorded: Option<&RecordedExtents>,
        has_more_data: bool,
    ) -> BodyDensity {
        match self.check_body_density(body, gutter, recorded, has_more_data) {
            Ok(density) => density,
            Err(err) => panic!("{} at {}", err, self.viewport),
        }
    }

    /// Compares this frame's deterministic text output against `src/tui/snapshots/<name>.txt`.
    #[track_caller]
    pub(super) fn assert_snapshot(&self, name: &str) {
        assert_local_snapshot(name, &self.text());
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
        let mut positions = Vec::new();
        if marker == SELECTION_MARKER {
            let area = self.buffer.area;
            for y in area.top()..area.bottom() {
                for x in area.left()..area.right().saturating_sub(1) {
                    let cell = &self.buffer[(x, y)];
                    if cell.symbol() == "▸" && self.buffer[(x + 1, y)].symbol() == " " {
                        let disclosure_after_marker =
                            x >= area.left() + 2 && self.buffer[(x - 2, y)].symbol() == "▸";
                        let unstyled_disclosure =
                            x >= area.left() + 4 && !cell.modifier.contains(Modifier::REVERSED);
                        if !disclosure_after_marker && !unstyled_disclosure {
                            positions.push(usize::from(y - area.top()));
                        }
                    }
                }
            }
        } else {
            let rows = self.rows();
            for (row_idx, row) in rows.iter().enumerate() {
                let count = row.matches(marker).count();
                for _ in 0..count {
                    positions.push(row_idx);
                }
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

/// Compares `actual` against `src/tui/snapshots/<name>.txt` (writing when `UPDATE_SNAPSHOTS=1`).
///
/// Screen test modules call this helper so each PR owns its own golden registrations without
/// modifying `snapshots.rs`.
#[track_caller]
pub(in crate::tui) fn assert_local_snapshot(name: &str, actual: &str) {
    // A fixed marker, so that a version bump does not change a golden.
    let actual = actual.replace(
        concat!("toly v", env!("CARGO_PKG_VERSION"), ":"),
        "toly vX.Y.Z:",
    );
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("src/tui/snapshots")
        .join(format!("{name}.txt"));
    if std::env::var_os("UPDATE_SNAPSHOTS").is_some() {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).expect("create snapshot directory");
        }
        std::fs::write(&path, &actual).expect("write snapshot");
    }
    let expected = std::fs::read_to_string(&path)
        .unwrap_or_else(|err| panic!("read snapshot {}: {err}", path.display()));
    assert_eq!(actual, expected, "snapshot {name} changed");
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
