//! Large Launch armadillo art.

use crate::color::Coat;
use crate::motion::Motion;
use crate::pigment::Pigment;
use crate::widget::Mascot;
use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::style::Style;
use ratatui::widgets::Widget;
use std::time::Duration;

const LAPTOP_WIDTH: u16 = 28;
const LAPTOP_HEIGHT: u16 = 7;
const FULL_WIDTH: u16 = 60;
const FULL_HEIGHT: u16 = 14;
const TROT_BEAT: u128 = 180;
#[cfg(test)]
const APPROVED_HERO_FINGERPRINT: u64 = 0xb598_ce80_8d16_8892;

const READY: [&str; 7] = [
    "       _________",
    "   ___/==|==|==\\___",
    " _/###|###|###\\___>",
    "~|###|###|###|___/",
    "  \\______________/",
    "   /\\   /\\   /\\",
    "  v v v v v v",
];
const BALL: [&str; 7] = [
    "       .------.",
    "     .-########-.",
    "   .'###|###|###'.",
    "  /###|###|###\\",
    "  \\###|###|###/",
    "   '._##########_.-'",
    "      '------'",
];
const PEEK: [&str; 7] = [
    "       _________",
    "   ___/==|==|==\\___",
    " _/###|###|###\\__",
    "~|###|###|###|_ o>",
    "  \\______________/",
    "   /\\   /\\   /\\",
    "  v v v v v v",
];
const TROT: [&str; 7] = [
    "       _________",
    "   ___/==|==|==\\___",
    " _/###|###|###\\___>",
    "~|###|###|###|___/",
    "  \\______________/",
    "    /\\     /\\",
    "  v     v v     v",
];

/// Launch decision represented by the large armadillo.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum HeroPose {
    /// A runnable recommendation.
    Ready,
    /// Cooldown or exhausted recommendation.
    Curled,
    /// Login is required.
    Peeking,
    /// A quota probe is in flight.
    Trotting,
}

impl HeroPose {
    /// Every Launch pose.
    pub const ALL: [Self; 4] = [Self::Ready, Self::Curled, Self::Peeking, Self::Trotting];

    /// Chooses the visual state from probe, login, and cooldown state.
    #[must_use]
    pub const fn for_state(probing: bool, login_required: bool, cooling_down: bool) -> Self {
        if probing {
            Self::Trotting
        } else if login_required {
            Self::Peeking
        } else if cooling_down {
            Self::Curled
        } else {
            Self::Ready
        }
    }

    const fn art(self) -> &'static [&'static str; 7] {
        match self {
            Self::Ready => &READY,
            Self::Curled => &BALL,
            Self::Peeking => &PEEK,
            Self::Trotting => &TROT,
        }
    }

    const fn label(self) -> &'static str {
        match self {
            Self::Ready => "Ready",
            Self::Curled => "Cooldown",
            Self::Peeking => "Login required",
            Self::Trotting => "Checking",
        }
    }
}

/// Native-size Launch hero slot.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum HeroTier {
    /// 28×7 laptop rendition.
    Laptop,
    /// 60×14 full-screen artwork.
    FullScreen,
}

impl HeroTier {
    /// Slot width and height in terminal cells.
    #[must_use]
    pub const fn dimensions(self) -> (u16, u16) {
        match self {
            Self::Laptop => (LAPTOP_WIDTH, LAPTOP_HEIGHT),
            Self::FullScreen => (FULL_WIDTH, FULL_HEIGHT),
        }
    }
}

/// Draws a Launch pose without changing the legacy account mascot.
#[derive(Debug, Clone, Copy)]
pub struct HeroWidget {
    mascot: Mascot,
    tier: HeroTier,
    pose: HeroPose,
    coat: Coat,
    stride_frame: usize,
}

impl HeroWidget {
    pub(crate) fn new(
        mascot: Mascot,
        tier: HeroTier,
        pose: HeroPose,
        coat: Coat,
        now: Duration,
    ) -> Self {
        let stride_frame = if pose == HeroPose::Trotting && mascot.motion == Motion::Full {
            usize::try_from(now.as_millis() / TROT_BEAT).unwrap_or(0) % 2
        } else {
            0
        };
        Self {
            mascot,
            tier,
            pose,
            coat,
            stride_frame,
        }
    }

    fn paint(self, pigment: Pigment) -> Style {
        self.mascot
            .color
            .paint(self.coat.color_of(pigment))
            .map_or_else(Style::default, |color| Style::default().fg(color))
    }
}

impl Widget for HeroWidget {
    fn render(self, area: Rect, buffer: &mut Buffer) {
        let area = area.intersection(buffer.area);
        if area.is_empty() {
            return;
        }
        if self.mascot.appearance == crate::widget::Appearance::TextOnly {
            buffer.set_stringn(
                area.x,
                area.y,
                self.pose.label(),
                usize::from(area.width),
                Style::default(),
            );
            return;
        }
        let art = self.pose.art();
        for (row, line) in art.iter().enumerate() {
            let row = u16::try_from(row).expect("hero art rows fit a terminal rectangle");
            let shifted;
            let source = if self.stride_frame == 0 {
                *line
            } else {
                shifted = if row >= 5 {
                    shift_legs(line)
                } else {
                    (*line).to_owned()
                };
                &shifted
            };
            if self.tier == HeroTier::Laptop {
                draw_line(buffer, area, row, source, self);
            } else {
                for y in [row * 2, row * 2 + 1] {
                    draw_scaled_line(buffer, area, y, source, self);
                }
            }
        }
    }
}

fn shift_legs(line: &str) -> String {
    line.chars()
        .map(|character| match character {
            'v' => '/',
            '/' => 'v',
            other => other,
        })
        .collect()
}

fn draw_line(buffer: &mut Buffer, area: Rect, row: u16, line: &str, widget: HeroWidget) {
    draw_chars(buffer, area, row, line.chars(), widget);
}

fn draw_scaled_line(buffer: &mut Buffer, area: Rect, row: u16, line: &str, widget: HeroWidget) {
    draw_chars(
        buffer,
        area,
        row,
        line.chars().flat_map(|character| [character, character]),
        widget,
    );
}

fn draw_chars(
    buffer: &mut Buffer,
    area: Rect,
    row: u16,
    chars: impl Iterator<Item = char>,
    widget: HeroWidget,
) {
    if row >= area.height {
        return;
    }
    for (column, character) in chars.enumerate() {
        let Ok(column) = u16::try_from(column) else {
            break;
        };
        if column >= area.width {
            break;
        }
        let pigment = match character {
            '#' => Some(Pigment::Shell),
            '=' => Some(Pigment::Plate),
            '|' => Some(Pigment::Groove),
            'o' => Some(Pigment::Eye),
            '>' | 'O' => Some(Pigment::Nose),
            '~' | 'v' | '/' | '\\' => Some(Pigment::Leg),
            _ => None,
        };
        if let Some(pigment) = pigment {
            buffer[(area.x + column, area.y + row)]
                .set_char(character)
                .set_style(widget.paint(pigment));
        } else if character != ' ' {
            buffer[(area.x + column, area.y + row)].set_char(character);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Appearance, ColorMode, Motion};
    use std::fmt::Write as _;
    use toly_core::ProviderKind;

    const FNV_OFFSET: u64 = 0xcbf2_9ce4_8422_2325;
    const FNV_PRIME: u64 = 0x0100_0000_01b3;

    #[test]
    fn hero_pose_tracks_probe_and_login() {
        assert_eq!(HeroPose::for_state(true, false, false), HeroPose::Trotting);
        assert_eq!(HeroPose::for_state(false, true, false), HeroPose::Peeking);
        assert_eq!(HeroPose::for_state(false, false, true), HeroPose::Curled);
        assert_eq!(HeroPose::for_state(false, false, false), HeroPose::Ready);
    }

    #[test]
    fn hero_frames_stay_in_slot() {
        for tier in [HeroTier::Laptop, HeroTier::FullScreen] {
            for pose in HeroPose::ALL {
                let (width, height) = tier.dimensions();
                let mut buffer = Buffer::empty(Rect::new(0, 0, width, height));
                Mascot::new(Motion::Off, ColorMode::Monochrome)
                    .hero_widget(tier, pose, Coat::natural(), Duration::ZERO)
                    .render(buffer.area, &mut buffer);
                assert!(buffer.content.iter().any(|cell| cell.symbol() != " "));
                assert_eq!(
                    buffer.content.len(),
                    usize::from(width) * usize::from(height)
                );
            }
        }
    }

    #[test]
    fn static_trot_reads_without_colour() {
        let mut buffer = Buffer::empty(Rect::new(0, 0, FULL_WIDTH, FULL_HEIGHT));
        Mascot::new(Motion::Reduced, ColorMode::Monochrome)
            .hero_widget(
                HeroTier::FullScreen,
                HeroPose::Trotting,
                Coat::natural(),
                Duration::ZERO,
            )
            .render(buffer.area, &mut buffer);
        let text = buffer
            .content
            .iter()
            .map(ratatui::buffer::Cell::symbol)
            .collect::<String>();
        assert!(text.contains('>'));
        assert!(
            buffer
                .content
                .iter()
                .all(|cell| cell.fg == ratatui::style::Color::Reset)
        );
    }

    #[test]
    fn every_hero_has_native_footprint_and_visible_body_occupancy() {
        for pose in HeroPose::ALL {
            for tier in [HeroTier::Laptop, HeroTier::FullScreen] {
                let (width, height) = tier.dimensions();
                assert!(
                    pose.art()
                        .iter()
                        .all(|line| line.chars().count() <= usize::from(LAPTOP_WIDTH))
                );
                let mut buffer = Buffer::empty(Rect::new(0, 0, width, height));
                Mascot::new(Motion::Off, ColorMode::Monochrome)
                    .hero_widget(tier, pose, Coat::natural(), Duration::ZERO)
                    .render(buffer.area, &mut buffer);
                let occupied = buffer
                    .content
                    .iter()
                    .filter(|cell| cell.symbol() != " ")
                    .count();
                assert!(
                    occupied * 3 >= buffer.content.len(),
                    "{tier:?} {pose:?}: {occupied}"
                );
            }
        }
    }

    #[test]
    fn hero_frames_match_approved_fingerprint() {
        let mut text = String::new();
        for tier in [HeroTier::Laptop, HeroTier::FullScreen] {
            for pose in HeroPose::ALL {
                let (width, height) = tier.dimensions();
                let mut buffer = Buffer::empty(Rect::new(0, 0, width, height));
                Mascot::new(Motion::Off, ColorMode::Monochrome)
                    .hero_widget(tier, pose, Coat::natural(), Duration::ZERO)
                    .render(buffer.area, &mut buffer);
                for cell in &buffer.content {
                    write!(text, "{}", cell.symbol()).expect("writing frame fingerprint");
                }
                text.push(';');
            }
        }
        let fingerprint = text.bytes().fold(FNV_OFFSET, |hash, byte| {
            (hash ^ u64::from(byte)).wrapping_mul(FNV_PRIME)
        });
        assert_eq!(
            fingerprint, APPROVED_HERO_FINGERPRINT,
            "{fingerprint:#018x}"
        );
    }

    #[test]
    fn target_host_buffers_clip_and_preserve_the_slot() {
        for (host_width, host_height) in [(80, 24), (120, 40), (200, 55)] {
            let (slot_width, slot_height) = if host_width == 80 {
                HeroTier::Laptop.dimensions()
            } else {
                HeroTier::FullScreen.dimensions()
            };
            let slot = Rect::new(2, 2, slot_width, slot_height);
            let mut buffer = Buffer::empty(Rect::new(0, 0, host_width, host_height));
            Mascot::new(Motion::Reduced, ColorMode::Monochrome)
                .hero_widget(
                    if host_width == 80 {
                        HeroTier::Laptop
                    } else {
                        HeroTier::FullScreen
                    },
                    HeroPose::Ready,
                    Coat::natural(),
                    Duration::ZERO,
                )
                .render(slot, &mut buffer);
            assert!(buffer.content.iter().any(|cell| cell.symbol() != " "));
            assert!(buffer.content.iter().enumerate().all(|(index, cell)| {
                let x = u16::try_from(index % usize::from(host_width)).unwrap_or(0);
                let y = u16::try_from(index / usize::from(host_width)).unwrap_or(0);
                slot.contains(ratatui::layout::Position { x, y }) || cell.symbol() == " "
            }));
        }
    }

    #[test]
    fn every_coat_keeps_shape_in_ansi256_and_no_color_and_text_only() {
        let providers = [
            ProviderKind::Claude,
            ProviderKind::Codex,
            ProviderKind::Agy,
            ProviderKind::Copilot,
            ProviderKind::Opencode,
        ];
        for coat in
            std::iter::once(Coat::natural()).chain(providers.into_iter().flat_map(|provider| {
                (0..Coat::shade_count(provider)).map(move |shade| Coat::companion(provider, shade))
            }))
        {
            let mut colored = Buffer::empty(Rect::new(0, 0, LAPTOP_WIDTH, LAPTOP_HEIGHT));
            Mascot::new(Motion::Off, ColorMode::Ansi256)
                .hero_widget(HeroTier::Laptop, HeroPose::Ready, coat, Duration::ZERO)
                .render(colored.area, &mut colored);
            let mut monochrome = Buffer::empty(Rect::new(0, 0, LAPTOP_WIDTH, LAPTOP_HEIGHT));
            Mascot::new(Motion::Off, ColorMode::Monochrome)
                .hero_widget(HeroTier::Laptop, HeroPose::Ready, coat, Duration::ZERO)
                .render(monochrome.area, &mut monochrome);
            assert_eq!(
                colored
                    .content
                    .iter()
                    .map(ratatui::buffer::Cell::symbol)
                    .collect::<String>(),
                monochrome
                    .content
                    .iter()
                    .map(ratatui::buffer::Cell::symbol)
                    .collect::<String>()
            );
            assert!(
                monochrome
                    .content
                    .iter()
                    .all(|cell| cell.fg == ratatui::style::Color::Reset)
            );
        }
        let mut text = Buffer::empty(Rect::new(0, 0, LAPTOP_WIDTH, LAPTOP_HEIGHT));
        let mut mascot = Mascot::new(Motion::Off, ColorMode::Monochrome);
        mascot.appearance = Appearance::TextOnly;
        mascot
            .hero_widget(
                HeroTier::Laptop,
                HeroPose::Peeking,
                Coat::natural(),
                Duration::ZERO,
            )
            .render(text.area, &mut text);
        assert_eq!(text[(0, 0)].symbol(), "L");
    }
}
