//! Single still or calmly idling armadillo drawn beside the Launch decision.

use super::model::LaunchMascot;
use crate::tui::view::draws_armadillos;
use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::widgets::Widget;
use std::time::Duration;
use toly_mascot::{
    Armadillo, HeroPose, HeroTier, MAIN_COLUMNS, Mascot, Posture, SPRITE_ROWS, SpriteSize,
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
            // Hero art lines are at most 20 cells (40 scaled 2x), even though the padded slot is 28/60.
            Self::Hero(HeroTier::FullScreen) => (40, 14),
            Self::Hero(HeroTier::Laptop) => (20, 7),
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

    fn hero_pose(&self) -> HeroPose {
        HeroPose::for_state(
            self.state.posture == Posture::Trot || self.arriving(),
            self.state.posture == Posture::Peeking,
            self.state.posture == Posture::Ball,
        )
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
                self.mascot
                    .hero_widget(tier, self.hero_pose(), self.state.coat, self.now)
                    .render(area, buffer);
            }
            LaunchMascotSize::Small => {
                self.mascot
                    .widget(&self.armadillo(), self.state.coat, self.now)
                    .render(area, buffer);
            }
        }
    }
}
