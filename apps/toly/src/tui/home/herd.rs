//! Single still or calmly idling armadillo drawn beside the Launch decision.

use super::model::LaunchMascot;
use crate::tui::view::draws_armadillos;
use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::widgets::Widget;
use std::time::Duration;
use toly_mascot::{
    Armadillo, HeroTier, MAIN_COLUMNS, Mascot, Posture, SPRITE_ROWS, SpriteSize,
};

/// A ready account takes a few steps on arrival, then settles into its idle pose.
const ARRIVAL: Duration = Duration::from_millis(800);
/// Minimum headline text budget beside the 60-column `HeroTier::FullScreen` sprite.
const MIN_FULL_HERO_TEXT_WIDTH: usize = 40;

/// Selected mascot tier for the available Launch top band.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum LaunchMascotSize {
    Hero(HeroTier),
    Small,
}

impl LaunchMascotSize {
    pub(super) const fn dimensions(self) -> (u16, u16) {
        match self {
            // The pixel armadillo scaled by whole cells: 3x and 2x of the 17x4 sprite.
            Self::Hero(HeroTier::FullScreen) => (MAIN_COLUMNS * 3, SPRITE_ROWS * 3),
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
                let scale = if tier == HeroTier::FullScreen { 3 } else { 2 };
                let mut scratch = Buffer::empty(Rect::new(0, 0, MAIN_COLUMNS, SPRITE_ROWS));
                self.mascot
                    .widget(&self.armadillo(), self.state.coat, self.now)
                    .render(scratch.area, &mut scratch);
                for y in 0..SPRITE_ROWS * scale {
                    for x in 0..MAIN_COLUMNS * scale {
                        let cell = scratch[(x / scale, y / scale)].clone();
                        buffer[(area.x + x, area.y + y)] = cell;
                    }
                }
            }
            LaunchMascotSize::Small => {
                self.mascot
                    .widget(&self.armadillo(), self.state.coat, self.now)
                    .render(area, buffer);
            }
        }
    }
}
