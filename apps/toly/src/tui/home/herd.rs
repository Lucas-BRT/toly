//! Single still or calmly idling armadillo drawn beside the Launch decision.

use super::model::LaunchMascot;
use crate::tui::view::draws_armadillos;
use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::widgets::Widget;
use std::time::Duration;
use toly_mascot::{Armadillo, MAIN_COLUMNS, Mascot, Posture, SPRITE_ROWS, SpriteSize};

/// A ready account takes a few steps on arrival, then settles into its idle pose.
const ARRIVAL: Duration = Duration::from_millis(800);

/// The single Launch mascot positioned at the right side of the decision block.
pub(super) struct LaunchSprite {
    pub(super) state: LaunchMascot,
    pub(super) mascot: Mascot,
    pub(super) now: Duration,
}

impl LaunchSprite {
    fn armadillo(&self) -> Armadillo {
        let arriving = self.now < ARRIVAL
            && self.mascot.motion.animates()
            && self.state.posture == Posture::Open
            && !self.state.has_alert;
        let posture = if arriving {
            Posture::Trot
        } else {
            self.state.posture
        };
        Armadillo::new(SpriteSize::Main, posture)
    }

    /// How long until the mascot changes by itself; `None` when still or text-only.
    pub(super) fn next_change(&self) -> Option<Duration> {
        let sprite = self.armadillo();
        self.mascot.next_change([&sprite], self.now)
    }

    /// Draws the single mascot inside `area` when space permits and armadillos are enabled.
    pub(super) fn render(&self, area: Rect, buffer: &mut Buffer) {
        if !draws_armadillos(self.mascot) || area.width < MAIN_COLUMNS || area.height < SPRITE_ROWS
        {
            return;
        }
        self.mascot
            .widget(&self.armadillo(), self.state.coat, self.now)
            .render(area, buffer);
    }
}
