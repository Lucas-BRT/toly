//! Single still or calmly idling armadillo drawn beside the Launch decision.

use super::model::LaunchMascot;
use crate::tui::view::draws_armadillos;
use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::style::Color;
use ratatui::widgets::Widget;
use std::time::Duration;
use toly_mascot::{Armadillo, MAIN_COLUMNS, Mascot, Posture, QUADRANTS, SPRITE_ROWS, SpriteSize};

/// A ready account takes a few steps on arrival, then settles into its idle pose.
const ARRIVAL: Duration = Duration::from_millis(800);
/// Minimum headline text budget beside the 60-column `HeroTier::FullScreen` sprite.
const MIN_FULL_HERO_TEXT_WIDTH: usize = 40;

/// How far the pixel armadillo is enlarged on Launch.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum HeroTier {
    /// Every sub-pixel is one cell: 34x8.
    Laptop,
    /// Every sub-pixel is 2x2 cells: 68x16.
    FullScreen,
}

/// Selected mascot tier for the available Launch top band.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum LaunchMascotSize {
    Hero(HeroTier),
    Small,
}

impl LaunchMascotSize {
    pub(super) const fn dimensions(self) -> (u16, u16) {
        match self {
            // The pixel armadillo scaled by whole cells: 4x and 2x of the 17x4 sprite.
            Self::Hero(HeroTier::FullScreen) => (MAIN_COLUMNS * 4, SPRITE_ROWS * 4),
            Self::Hero(HeroTier::Laptop) => (MAIN_COLUMNS * 2, SPRITE_ROWS * 2),
            Self::Small => (MAIN_COLUMNS, SPRITE_ROWS),
        }
    }
}

/// The single Launch mascot positioned at the right side of the decision block.
pub(super) struct LaunchSprite {
    pub(super) state: LaunchMascot,
    pub(super) mascot: Mascot,
    pub(super) now: Duration,
}

impl LaunchSprite {
    fn arriving(&self) -> bool {
        self.now < ARRIVAL
            && self.mascot.motion.animates()
            && self.state.posture == Posture::Open
            && !self.state.has_alert
    }

    fn armadillo(&self) -> Armadillo {
        let posture = if self.arriving() {
            Posture::Trot
        } else {
            self.state.posture
        };
        Armadillo::new(SpriteSize::Main, posture)
    }

    /// Picks the largest mascot sprite that fits in `area` without crowding `headline_w`
    /// or `min_text_w`. When `allow_hero` is false (compact narrow view), only the 17×4 sprite is used.
    pub(super) fn choose_size(
        &self,
        area: Rect,
        gutter: usize,
        min_text_w: usize,
        headline_w: usize,
        allow_hero: bool,
    ) -> Option<LaunchMascotSize> {
        if !draws_armadillos(self.mascot) {
            return None;
        }
        let max_w = usize::from(area.width);
        if allow_hero {
            let (full_w, full_h) = LaunchMascotSize::Hero(HeroTier::FullScreen).dimensions();
            let full_text_w = max_w.saturating_sub(usize::from(full_w) + gutter);
            if area.height >= full_h
                && full_text_w >= MIN_FULL_HERO_TEXT_WIDTH.max(min_text_w)
                && headline_w <= full_text_w
            {
                return Some(LaunchMascotSize::Hero(HeroTier::FullScreen));
            }
            let (lap_w, lap_h) = LaunchMascotSize::Hero(HeroTier::Laptop).dimensions();
            let lap_text_w = max_w.saturating_sub(usize::from(lap_w) + gutter);
            if area.height >= lap_h && lap_text_w >= min_text_w && headline_w <= lap_text_w {
                return Some(LaunchMascotSize::Hero(HeroTier::Laptop));
            }
        }
        let small_text_w = max_w.saturating_sub(usize::from(MAIN_COLUMNS) + gutter);
        if area.height >= SPRITE_ROWS && small_text_w >= min_text_w && headline_w <= small_text_w {
            return Some(LaunchMascotSize::Small);
        }
        None
    }

    /// How long until the mascot changes by itself; `None` when still or text-only.
    pub(super) fn next_change(&self) -> Option<Duration> {
        let sprite = self.armadillo();
        self.mascot.next_change([&sprite], self.now)
    }

    /// Draws the chosen mascot size inside `area`.
    pub(super) fn render_sized(&self, size: LaunchMascotSize, area: Rect, buffer: &mut Buffer) {
        if !draws_armadillos(self.mascot) {
            return;
        }
        let (need_w, need_h) = size.dimensions();
        if area.width < need_w || area.height < need_h {
            return;
        }
        match size {
            LaunchMascotSize::Hero(tier) => {
                let scale = if tier == HeroTier::FullScreen { 2 } else { 1 };
                let mut scratch = Buffer::empty(Rect::new(0, 0, MAIN_COLUMNS, SPRITE_ROWS));
                self.mascot
                    .widget(&self.armadillo(), self.state.coat, self.now)
                    .render(scratch.area, &mut scratch);
                enlarge(&scratch, scale, area, buffer);
            }
            LaunchMascotSize::Small => {
                self.mascot
                    .widget(&self.armadillo(), self.state.coat, self.now)
                    .render(area, buffer);
            }
        }
    }
}

/// Paints every quadrant of `source` as a solid `scale`x`scale` block of cells,
/// so the pixel art stays crisp instead of stretching its quadrant glyphs.
fn enlarge(source: &Buffer, scale: u16, area: Rect, buffer: &mut Buffer) {
    for cy in 0..source.area.height {
        for cx in 0..source.area.width {
            let cell = &source[(cx, cy)];
            let glyph = cell.symbol().chars().next().unwrap_or(' ');
            let bits = QUADRANTS.iter().position(|q| *q == glyph).unwrap_or(0);
            for quadrant in 0..4u16 {
                let lit = bits >> quadrant & 1 == 1;
                let color = if lit { cell.fg } else { cell.bg };
                if color == Color::Reset && !lit {
                    continue;
                }
                let x0 = (cx * 2 + quadrant % 2) * scale;
                let y0 = (cy * 2 + quadrant / 2) * scale;
                for dy in 0..scale {
                    for dx in 0..scale {
                        let (x, y) = (area.x + x0 + dx, area.y + y0 + dy);
                        if x < area.right() && y < area.bottom() {
                            if color == Color::Reset {
                                buffer[(x, y)].set_symbol("█");
                            } else {
                                buffer[(x, y)].set_symbol(" ").set_bg(color);
                            }
                        }
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn enlarge_paints_each_quadrant_as_a_solid_block() {
        let mut source = Buffer::empty(Rect::new(0, 0, 1, 1));
        source[(0, 0)].set_symbol("▀").set_fg(Color::Red);
        let mut out = Buffer::empty(Rect::new(0, 0, 4, 4));
        enlarge(&source, 2, Rect::new(0, 0, 4, 4), &mut out);
        assert_eq!(out[(3, 1)].bg, Color::Red);
        assert_eq!(out[(0, 0)].bg, Color::Red);
        assert_eq!(out[(0, 2)].bg, Color::Reset);
    }
}
