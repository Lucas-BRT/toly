//! Coats, color depth, and the monochrome fallback when color is disabled.

use crate::pigment::Pigment;
use ratatui::style::Color;
use std::ffi::OsString;
use std::fmt;
use std::str::FromStr;
use toly_core::ProviderKind;

/// Variable that disables color when set to any non-empty value
/// (<https://no-color.org>).
const NO_COLOR_VAR: &str = "NO_COLOR";
/// Terminal type variable.
const TERM_VAR: &str = "TERM";
/// `TERM` value for dumb terminals without color support.
const DUMB_TERM: &str = "dumb";

/// Percentage of white mixed into a companion color to light its plates.
const PLATE_LIGHTENING: u8 = 38;
/// Percentage of black mixed into a companion color to shade its grooves.
const GROOVE_DARKENING: u8 = 55;
/// The whole of a mix, as a percentage.
const FULL_SHARE: u16 = 100;
/// White, mixed into plates.
const WHITE: Rgb = Rgb::new(0xff, 0xff, 0xff);
/// Black, mixed into grooves.
const BLACK: Rgb = Rgb::new(0, 0, 0);

/// Shell colors of Claude companions, in the order accounts take them.
const CLAUDE_SHADES: [Rgb; 3] = [
    Rgb::new(0xd9, 0x77, 0x57),
    Rgb::new(0xeb, 0xa1, 0x84),
    Rgb::new(0xb4, 0x5a, 0x3d),
];
/// Shell colors of Codex companions.
const CODEX_SHADES: [Rgb; 3] = [
    Rgb::new(0x3f, 0xae, 0x94),
    Rgb::new(0x7c, 0xcf, 0xba),
    Rgb::new(0x2c, 0x85, 0x70),
];
/// Shell colors of Antigravity companions.
const AGY_SHADES: [Rgb; 3] = [
    Rgb::new(0x5a, 0x8b, 0xe8),
    Rgb::new(0x93, 0xb3, 0xf2),
    Rgb::new(0x40, 0x6c, 0xc0),
];
/// Shell colors of Copilot companions.
const COPILOT_SHADES: [Rgb; 2] = [Rgb::new(0xa4, 0x7a, 0xd6), Rgb::new(0xc3, 0xa3, 0xe8)];
/// Shell colors of `OpenCode` companions.
const OPENCODE_SHADES: [Rgb; 2] = [Rgb::new(0xb9, 0xc0, 0xc9), Rgb::new(0x8e, 0x97, 0xa3)];

/// A 24-bit color.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Rgb {
    red: u8,
    green: u8,
    blue: u8,
}

impl Rgb {
    /// A color from its channels.
    #[must_use]
    pub const fn new(red: u8, green: u8, blue: u8) -> Self {
        Self { red, green, blue }
    }

    /// Red channel.
    #[must_use]
    pub const fn red(self) -> u8 {
        self.red
    }

    /// Green channel.
    #[must_use]
    pub const fn green(self) -> u8 {
        self.green
    }

    /// Blue channel.
    #[must_use]
    pub const fn blue(self) -> u8 {
        self.blue
    }

    pub(crate) fn distance_squared(self, other: Self) -> u32 {
        let square = |a: u8, b: u8| u32::from(a.abs_diff(b)).pow(2);
        square(self.red, other.red)
            + square(self.green, other.green)
            + square(self.blue, other.blue)
    }

    /// Moves `percent` (at most [`FULL_SHARE`]) of the way towards `other`, rounding
    /// halves up.
    fn mix(self, other: Self, percent: u8) -> Self {
        let share = u16::from(percent).min(FULL_SHARE);
        let channel = |from: u8, to: u8| {
            let sum = u16::from(from) * (FULL_SHARE - share) + u16::from(to) * share;
            // A weighted mean of two channels stays within a channel.
            u8::try_from((sum + FULL_SHARE / 2) / FULL_SHARE).unwrap_or(u8::MAX)
        };
        Self::new(
            channel(self.red, other.red),
            channel(self.green, other.green),
            channel(self.blue, other.blue),
        )
    }
}

impl fmt::Display for Rgb {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            formatter,
            "#{:02x}{:02x}{:02x}",
            self.red, self.green, self.blue
        )
    }
}

/// The colors one armadillo wears. Only the carapace changes between coats;
/// legs, face, claws, eye, nose, and ear stay natural.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Coat {
    shell: Rgb,
    plate: Rgb,
    groove: Rgb,
}

impl Coat {
    /// The natural coat, worn by the main armadillo.
    #[must_use]
    pub const fn natural() -> Self {
        Self {
            shell: Pigment::Shell.natural(),
            plate: Pigment::Plate.natural(),
            groove: Pigment::Groove.natural(),
        }
    }

    /// The coat of a companion: the family of `provider`, in the shade of its
    /// `shade`-th companion account (from zero). Shades repeat once the family
    /// runs out, see [`Coat::shade_count`].
    #[must_use]
    pub fn companion(provider: ProviderKind, shade: usize) -> Self {
        let family = Self::family(provider);
        let shell = family[shade % family.len()];
        Self {
            shell,
            plate: shell.mix(WHITE, PLATE_LIGHTENING),
            groove: shell.mix(BLACK, GROOVE_DARKENING),
        }
    }

    /// How many distinct shades the family of `provider` has.
    #[must_use]
    pub const fn shade_count(provider: ProviderKind) -> usize {
        Self::family(provider).len()
    }

    /// Coats for accounts listed in connection order. The first is the main
    /// armadillo and stays natural; it does not use up a shade of its family.
    #[must_use]
    pub fn for_connected(providers: &[ProviderKind]) -> Vec<Self> {
        providers
            .iter()
            .enumerate()
            .map(|(position, &provider)| {
                if position == 0 {
                    return Self::natural();
                }
                let earlier = providers[1..position]
                    .iter()
                    .filter(|&&other| other == provider)
                    .count();
                Self::companion(provider, earlier)
            })
            .collect()
    }

    const fn family(provider: ProviderKind) -> &'static [Rgb] {
        match provider {
            ProviderKind::Claude => &CLAUDE_SHADES,
            ProviderKind::Codex => &CODEX_SHADES,
            ProviderKind::Agy => &AGY_SHADES,
            ProviderKind::Copilot => &COPILOT_SHADES,
            ProviderKind::Opencode => &OPENCODE_SHADES,
        }
    }

    /// The color of `pigment` on this coat.
    #[must_use]
    pub const fn color_of(&self, pigment: Pigment) -> Rgb {
        match pigment {
            Pigment::Shell => self.shell,
            Pigment::Plate => self.plate,
            Pigment::Groove => self.groove,
            other => other.natural(),
        }
    }
}

/// Spelling of [`ColorMode::TrueColor`].
const TRUECOLOR_NAME: &str = "truecolor";
/// Spelling of [`ColorMode::Monochrome`].
const MONOCHROME_NAME: &str = "none";

/// How much color the terminal gets.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ColorMode {
    /// 24-bit color.
    TrueColor,
    /// No color at all: a silhouette in the terminal foreground with eyes and
    /// grooves left as holes. Coats cannot be told apart.
    Monochrome,
}

impl ColorMode {
    /// Chooses from the environment: `NO_COLOR` or `TERM=dumb` disables color;
    /// otherwise 24-bit color is used.
    #[must_use]
    pub fn detect(env: impl Fn(&str) -> Option<OsString>) -> Self {
        let dumb = env(TERM_VAR)
            .and_then(|value| value.into_string().ok())
            .is_some_and(|term| term.eq_ignore_ascii_case(DUMB_TERM));
        if env(NO_COLOR_VAR).is_some_and(|value| !value.is_empty()) || dumb {
            Self::Monochrome
        } else {
            Self::TrueColor
        }
    }

    /// The terminal color for `rgb`; `None` when nothing may be colored.
    #[must_use]
    pub const fn paint(self, rgb: Rgb) -> Option<Color> {
        match self {
            Self::TrueColor => Some(Color::Rgb(rgb.red, rgb.green, rgb.blue)),
            Self::Monochrome => None,
        }
    }
}

/// A color mode name that is not recognized.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("unknown color mode `{0}`: expected {TRUECOLOR_NAME} or {MONOCHROME_NAME}")]
pub struct UnknownColorMode(String);

impl FromStr for ColorMode {
    type Err = UnknownColorMode;

    fn from_str(name: &str) -> Result<Self, Self::Err> {
        match name {
            TRUECOLOR_NAME => Ok(Self::TrueColor),
            MONOCHROME_NAME => Ok(Self::Monochrome),
            other => Err(UnknownColorMode(other.to_owned())),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::environment;
    use std::collections::HashSet;

    /// Accounts of one provider, enough to walk past the end of every family.
    const MANY_ACCOUNTS: usize = 7;
    /// Parts of the carapace that must stay apart.
    const CARAPACE: [Pigment; 3] = [Pigment::Shell, Pigment::Plate, Pigment::Groove];
    /// Pure red.
    const RED: Rgb = Rgb::new(255, 0, 0);

    #[test]
    fn companion_coat_tints_only_the_carapace_like_the_prototype() {
        let coat = Coat::companion(ProviderKind::Codex, 0);
        assert_eq!(
            CARAPACE.map(|pigment| coat.color_of(pigment).to_string()),
            ["#3fae94", "#88cdbd", "#1c4e43"]
        );
        for pigment in [Pigment::Leg, Pigment::Face, Pigment::Eye, Pigment::Ear] {
            assert_eq!(coat.color_of(pigment), pigment.natural());
        }
    }

    #[test]
    fn further_accounts_of_a_provider_take_further_shades_then_repeat() {
        for provider in ProviderKind::ALL {
            let coats = Coat::for_connected(&[provider; MANY_ACCOUNTS]);
            assert_eq!(coats[0], Coat::natural());
            let shades = Coat::shade_count(provider);
            let distinct: HashSet<_> = coats[1..=shades].iter().collect();
            assert_eq!(distinct.len(), shades);
            assert_eq!(coats[1], coats[1 + shades]);
        }
    }

    #[test]
    fn shades_are_counted_per_provider_and_skip_the_main_account() {
        let coats = Coat::for_connected(&[
            ProviderKind::Claude,
            ProviderKind::Codex,
            ProviderKind::Claude,
            ProviderKind::Codex,
        ]);
        assert_eq!(coats[1], Coat::companion(ProviderKind::Codex, 0));
        assert_eq!(coats[2], Coat::companion(ProviderKind::Claude, 0));
        assert_eq!(coats[3], Coat::companion(ProviderKind::Codex, 1));
        assert_eq!(Coat::for_connected(&[]), Vec::new());
    }

    #[test]
    fn color_mode_follows_the_environment() {
        let cases: [(&[(&str, &str)], ColorMode); 5] = [
            (&[], ColorMode::TrueColor),
            (&[(TERM_VAR, "xterm-256color")], ColorMode::TrueColor),
            (&[(TERM_VAR, "dumb")], ColorMode::Monochrome),
            (&[(NO_COLOR_VAR, "1")], ColorMode::Monochrome),
            (&[(NO_COLOR_VAR, "")], ColorMode::TrueColor),
        ];
        for (variables, expected) in cases {
            assert_eq!(
                ColorMode::detect(environment(variables)),
                expected,
                "{variables:?}"
            );
        }
    }

    #[test]
    fn color_mode_paints_by_depth_and_parses_its_names() {
        assert_eq!(ColorMode::TrueColor.paint(RED), Some(Color::Rgb(255, 0, 0)));
        assert_eq!(ColorMode::Monochrome.paint(RED), None);
        for (name, mode) in [
            (TRUECOLOR_NAME, ColorMode::TrueColor),
            (MONOCHROME_NAME, ColorMode::Monochrome),
        ] {
            assert_eq!(name.parse(), Ok(mode));
        }
        assert!("256".parse::<ColorMode>().is_err());
        assert!("16".parse::<ColorMode>().is_err());
    }
}
