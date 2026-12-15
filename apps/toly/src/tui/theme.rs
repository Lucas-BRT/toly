//! The Mata colour themes and how they reach the terminal.

use ratatui::style::{Color, Modifier, Style};
use std::ffi::OsString;
use toly_mascot::{ColorMode, Rgb};
use toly_store::ThemeSetting;

/// Variable in which some terminals report their colours as `foreground;background`.
const COLORFGBG_VAR: &str = "COLORFGBG";
/// Variable that disables all colour output when set to a non-empty value.
const NO_COLOR_VAR: &str = "NO_COLOR";
/// Variable advertising terminal capabilities.
const TERM_VAR: &str = "TERM";
/// `TERM` value for dumb terminals without colour support.
const DUMB_TERM: &str = "dumb";

/// `COLORFGBG` background indexes that stand for a light background.
const LIGHT_BACKGROUNDS: [&str; 2] = ["7", "15"];

/// Terminal colour depth supported by the current session.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum ColorCapability {
    TrueColor,
    Monochrome,
}

impl ColorCapability {
    /// Detects colour capability from environment variables.
    ///
    /// Non-empty `NO_COLOR` or `TERM=dumb` forces [`Self::Monochrome`];
    /// otherwise [`Self::TrueColor`] is assumed.
    pub(super) fn detect(env: impl Fn(&str) -> Option<OsString>) -> Self {
        if env(NO_COLOR_VAR).is_some_and(|value| !value.is_empty()) {
            return Self::Monochrome;
        }
        let dumb = env(TERM_VAR)
            .and_then(|value| value.into_string().ok())
            .is_some_and(|name| name.eq_ignore_ascii_case(DUMB_TERM));
        if dumb {
            Self::Monochrome
        } else {
            Self::TrueColor
        }
    }

    #[allow(dead_code)]
    const fn from_mascot_mode(mode: ColorMode) -> Self {
        match mode {
            ColorMode::TrueColor => Self::TrueColor,
            ColorMode::Monochrome => Self::Monochrome,
        }
    }

    /// Maps this capability to the mascot crate's `ColorMode`.
    pub(super) const fn mascot_mode(self) -> ColorMode {
        match self {
            Self::TrueColor => ColorMode::TrueColor,
            Self::Monochrome => ColorMode::Monochrome,
        }
    }
}

/// Semantic UI roles mapped uniformly across `TrueColor` and `NO_COLOR`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[allow(dead_code)]
pub(super) enum ThemeRole {
    Paper,
    Ink,
    Supporting,
    Boundary,
    Action,
    Heading,
    Healthy,
    Attention,
    Failure,
    Selection,
}

/// The colours of one theme, by role.
#[derive(Debug, Clone, Copy)]
pub(super) struct Palette {
    pub(super) background: Rgb,
    pub(super) ink: Rgb,
    pub(super) muted: Rgb,
    pub(super) line: Rgb,
    pub(super) accent: Rgb,
    pub(super) leaf: Rgb,
    pub(super) warn: Rgb,
    pub(super) danger: Rgb,
    pub(super) selection: Rgb,
}

impl Palette {
    pub(super) const DARK: Self = Self {
        background: Rgb::new(0x17, 0x1c, 0x16),
        ink: Rgb::new(0xe8, 0xe2, 0xcc),
        muted: Rgb::new(0x9a, 0xa3, 0x88),
        line: Rgb::new(0x3b, 0x45, 0x33),
        accent: Rgb::new(0xe0, 0xac, 0x4a),
        leaf: Rgb::new(0x8f, 0xb5, 0x73),
        warn: Rgb::new(0xef, 0x8f, 0x5f),
        danger: Rgb::new(0xf0, 0x71, 0x6a),
        selection: Rgb::new(0x2a, 0x33, 0x24),
    };

    pub(super) const LIGHT: Self = Self {
        background: Rgb::new(0xf4, 0xf1, 0xe4),
        ink: Rgb::new(0x23, 0x2a, 0x1f),
        muted: Rgb::new(0x55, 0x5e, 0x47),
        line: Rgb::new(0xc4, 0xc2, 0xa8),
        accent: Rgb::new(0x7a, 0x4f, 0x00),
        leaf: Rgb::new(0x35, 0x60, 0x22),
        warn: Rgb::new(0x96, 0x3a, 0x12),
        danger: Rgb::new(0x9c, 0x1f, 0x1f),
        selection: Rgb::new(0xe4, 0xdd, 0xc0),
    };
}

/// Whether the theme leaves the terminal's own background and text alone or paints a full
/// Mata surface.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Surface {
    /// Keep the terminal's native background and foreground; only semantic accents are coloured.
    Native,
    /// Paint an explicit opaque Mata dark or light palette.
    Filled,
}

/// A palette painted for one terminal's colour support.
#[derive(Debug, Clone, Copy)]
pub(super) struct Theme {
    palette: Palette,
    capability: ColorCapability,
    surface: Surface,
}

impl Default for Theme {
    fn default() -> Self {
        Self::native(Palette::DARK, ColorCapability::TrueColor)
    }
}

impl Theme {
    #[allow(dead_code)]
    pub(super) const fn new(palette: Palette, mode: ColorMode) -> Self {
        Self {
            palette,
            capability: ColorCapability::from_mascot_mode(mode),
            surface: Surface::Filled,
        }
    }

    /// Constructs a theme for an explicit [`ColorCapability`] and light/dark preference.
    #[allow(dead_code)]
    pub(super) const fn with_capability(
        setting: ThemeSetting,
        capability: ColorCapability,
        light_background: bool,
    ) -> Self {
        match setting {
            ThemeSetting::Light => Self {
                palette: Palette::LIGHT,
                capability,
                surface: Surface::Filled,
            },
            ThemeSetting::Dark => Self {
                palette: Palette::DARK,
                capability,
                surface: Surface::Filled,
            },
            ThemeSetting::Auto => Self::native(
                if light_background {
                    Palette::LIGHT
                } else {
                    Palette::DARK
                },
                capability,
            ),
        }
    }

    const fn native(palette: Palette, capability: ColorCapability) -> Self {
        Self {
            palette,
            capability,
            surface: Surface::Native,
        }
    }

    /// Picks the palette and surface from `setting` and the colour support from the environment.
    ///
    /// `ThemeSetting::Auto` leaves the terminal's native background and foreground untouched
    /// while adapting semantic accents to `COLORFGBG`. Explicit `Dark` and `Light` paint the
    /// full Mata palettes. `NO_COLOR` overrides every setting and degrades to monochrome.
    pub(super) fn resolve(setting: ThemeSetting, env: impl Fn(&str) -> Option<OsString>) -> Self {
        let capability = ColorCapability::detect(&env);
        let light = env(COLORFGBG_VAR)
            .and_then(|value| value.into_string().ok())
            .and_then(|value| value.rsplit(';').next().map(str::to_owned))
            .is_some_and(|background| LIGHT_BACKGROUNDS.contains(&background.as_str()));
        Self::with_capability(setting, capability, light)
    }

    /// How much colour the mascot gets.
    pub(super) const fn color_mode(&self) -> ColorMode {
        self.capability.mascot_mode()
    }

    /// The resolved terminal colour capability.
    #[allow(dead_code)]
    pub(super) const fn capability(&self) -> ColorCapability {
        self.capability
    }

    /// Whether the theme keeps the terminal's own surface instead of filling a background.
    #[cfg(test)]
    pub(super) const fn is_native(&self) -> bool {
        matches!(self.surface, Surface::Native)
    }

    const fn to_rgb_color(rgb: Rgb) -> Color {
        Color::Rgb(rgb.red(), rgb.green(), rgb.blue())
    }

    /// Resolves a semantic [`ThemeRole`] to a ratatui [`Style`].
    #[allow(dead_code)]
    pub(super) fn role(&self, role: ThemeRole) -> Style {
        match role {
            ThemeRole::Paper => self.base(),
            ThemeRole::Ink => self.ink(),
            ThemeRole::Supporting => self.muted(),
            ThemeRole::Boundary => self.line(),
            ThemeRole::Action => self.accent(),
            ThemeRole::Heading => self.heading(),
            ThemeRole::Healthy => self.leaf(),
            ThemeRole::Attention => self.warn(),
            ThemeRole::Failure => self.danger(),
            ThemeRole::Selection => self.selected(),
        }
    }

    /// Style for a foreground role across capabilities.
    fn role_fg(&self, rgb: Rgb) -> Style {
        match self.capability {
            ColorCapability::TrueColor => Style::default().fg(Self::to_rgb_color(rgb)),
            ColorCapability::Monochrome => Style::default(),
        }
    }

    /// The style of the whole screen.
    pub(super) fn base(&self) -> Style {
        if matches!(self.surface, Surface::Native) {
            return Style::default();
        }
        match self.capability {
            ColorCapability::TrueColor => Style::default()
                .fg(Self::to_rgb_color(self.palette.ink))
                .bg(Self::to_rgb_color(self.palette.background)),
            ColorCapability::Monochrome => Style::default(),
        }
    }

    pub(super) fn ink(&self) -> Style {
        if matches!(self.surface, Surface::Native) {
            return Style::default();
        }
        self.role_fg(self.palette.ink)
    }

    pub(super) fn muted(&self) -> Style {
        if matches!(self.surface, Surface::Native) {
            return match self.capability {
                ColorCapability::Monochrome => Style::default(),
                ColorCapability::TrueColor => Style::default().add_modifier(Modifier::DIM),
            };
        }
        self.role_fg(self.palette.muted)
    }

    pub(super) fn line(&self) -> Style {
        if matches!(self.surface, Surface::Native) {
            return match self.capability {
                ColorCapability::Monochrome => Style::default(),
                ColorCapability::TrueColor => Style::default().add_modifier(Modifier::DIM),
            };
        }
        self.role_fg(self.palette.line)
    }

    pub(super) fn accent(&self) -> Style {
        self.role_fg(self.palette.accent)
    }

    pub(super) fn leaf(&self) -> Style {
        self.role_fg(self.palette.leaf)
    }

    pub(super) fn warn(&self) -> Style {
        self.role_fg(self.palette.warn)
    }

    pub(super) fn danger(&self) -> Style {
        self.role_fg(self.palette.danger)
    }

    /// Titles and key names.
    pub(super) fn heading(&self) -> Style {
        self.accent().add_modifier(Modifier::BOLD)
    }

    /// Supporting/secondary text.
    #[allow(dead_code)]
    pub(super) fn supporting(&self) -> Style {
        self.muted()
    }

    /// Primary action accent.
    #[allow(dead_code)]
    pub(super) fn action(&self) -> Style {
        self.accent()
    }

    /// Healthy state accent.
    #[allow(dead_code)]
    pub(super) fn healthy(&self) -> Style {
        self.leaf()
    }

    /// Attention/warning state accent.
    #[allow(dead_code)]
    pub(super) fn attention(&self) -> Style {
        self.warn()
    }

    /// Failure/error state accent.
    #[allow(dead_code)]
    pub(super) fn failure(&self) -> Style {
        self.danger()
    }

    /// The selected row. Native and monochrome modes use reverse video for guaranteed contrast.
    pub(super) fn selected(&self) -> Style {
        if matches!(self.surface, Surface::Native) {
            return Style::default().add_modifier(Modifier::REVERSED | Modifier::BOLD);
        }
        match self.capability {
            ColorCapability::TrueColor => {
                Style::default().bg(Self::to_rgb_color(self.palette.selection))
            }
            ColorCapability::Monochrome => Style::default().add_modifier(Modifier::REVERSED),
        }
        .add_modifier(Modifier::BOLD)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// WCAG AA contrast for normal text.
    const MIN_TEXT_CONTRAST: f64 = 4.5;

    /// WCAG relative luminance.
    fn luminance(color: Rgb) -> f64 {
        let channel = |value: u8| {
            let value = f64::from(value) / f64::from(u8::MAX);
            if value <= 0.040_45 {
                value / 12.92
            } else {
                ((value + 0.055) / 1.055).powf(2.4)
            }
        };
        // `Rgb` prints as `#rrggbb`.
        let hex = color.to_string();
        let part = |start: usize| u8::from_str_radix(&hex[start..start + 2], 16).expect("hex");
        0.2126 * channel(part(1)) + 0.7152 * channel(part(3)) + 0.0722 * channel(part(5))
    }

    fn contrast(left: Rgb, right: Rgb) -> f64 {
        let (a, b) = (luminance(left), luminance(right));
        (a.max(b) + 0.05) / (a.min(b) + 0.05)
    }

    #[test]
    fn every_text_colour_is_readable_on_the_background_and_on_the_selection() {
        for (name, palette) in [("dark", Palette::DARK), ("light", Palette::LIGHT)] {
            for (role, color) in [
                ("ink", palette.ink),
                ("muted", palette.muted),
                ("accent", palette.accent),
                ("leaf", palette.leaf),
                ("warn", palette.warn),
                ("danger", palette.danger),
            ] {
                for background in [palette.background, palette.selection] {
                    let ratio = contrast(color, background);
                    assert!(
                        ratio >= MIN_TEXT_CONTRAST,
                        "{name} {role}: {ratio:.2} on {background}"
                    );
                }
            }
        }
    }

    #[test]
    fn the_theme_follows_the_setting_and_the_terminal() {
        let env = |pairs: &[(&'static str, &'static str)]| {
            let owned: Vec<(&'static str, &'static str)> = pairs.to_vec();
            move |name: &str| {
                owned
                    .iter()
                    .find(|(key, _)| *key == name)
                    .map(|(_, value)| OsString::from(value))
            }
        };
        let resolve = |setting, pairs| Theme::resolve(setting, env(pairs));
        let (dark, light) = (Palette::DARK.background, Palette::LIGHT.background);

        // Auto keeps the terminal's native surface while adapting accent palette to COLORFGBG.
        let auto_dark = resolve(ThemeSetting::Auto, &[("COLORTERM", "truecolor")]);
        assert!(auto_dark.is_native());
        assert_eq!(auto_dark.base(), Style::default());
        assert_eq!(auto_dark.ink(), Style::default());
        assert_eq!(auto_dark.palette.background, dark);
        assert!(
            auto_dark
                .selected()
                .add_modifier
                .contains(Modifier::REVERSED)
        );

        let auto_light = resolve(
            ThemeSetting::Auto,
            &[("COLORTERM", "truecolor"), ("COLORFGBG", "0;15")],
        );
        assert!(auto_light.is_native());
        assert_eq!(auto_light.base(), Style::default());
        assert_eq!(auto_light.palette.background, light);
        assert_eq!(
            auto_light.accent().fg,
            ColorMode::TrueColor.paint(Palette::LIGHT.accent)
        );

        // Explicit dark and light paint their full Mata surfaces.
        let explicit_dark = resolve(
            ThemeSetting::Dark,
            &[("COLORTERM", "truecolor"), ("COLORFGBG", "0;15")],
        );
        assert!(!explicit_dark.is_native());
        assert_eq!(explicit_dark.base().bg, ColorMode::TrueColor.paint(dark));
        assert_eq!(
            explicit_dark.selected().bg,
            ColorMode::TrueColor.paint(Palette::DARK.selection)
        );

        let explicit_light = resolve(ThemeSetting::Light, &[("COLORTERM", "truecolor")]);
        assert!(!explicit_light.is_native());
        assert_eq!(explicit_light.base().bg, ColorMode::TrueColor.paint(light));
        assert_eq!(
            explicit_light.selected().bg,
            ColorMode::TrueColor.paint(Palette::LIGHT.selection)
        );

        let plain = resolve(ThemeSetting::Auto, &[("NO_COLOR", "1")]);
        assert_eq!(plain.color_mode(), ColorMode::Monochrome);
        assert_eq!(plain.base(), Style::default());
        assert_eq!(plain.muted(), Style::default());
        assert_eq!(plain.danger(), Style::default());
        assert!(plain.selected().add_modifier.contains(Modifier::REVERSED));

        let dumb = resolve(ThemeSetting::Dark, &[("TERM", "dumb")]);
        assert_eq!(dumb.color_mode(), ColorMode::Monochrome);
        assert_eq!(dumb.base(), Style::default());

        let default_truecolor = resolve(ThemeSetting::Dark, &[]);
        assert_eq!(default_truecolor.capability(), ColorCapability::TrueColor);
        assert_eq!(
            default_truecolor.base().bg,
            ColorMode::TrueColor.paint(dark)
        );
    }

    #[test]
    fn no_color_and_dumb_term_beat_explicit_theme() {
        let env = |pairs: &[(&'static str, &'static str)]| {
            let owned: Vec<(&'static str, &'static str)> = pairs.to_vec();
            move |name: &str| {
                owned
                    .iter()
                    .find(|(key, _)| *key == name)
                    .map(|(_, value)| OsString::from(value))
            }
        };

        for setting in [ThemeSetting::Auto, ThemeSetting::Dark, ThemeSetting::Light] {
            for pairs in [
                &[("NO_COLOR", "1"), ("COLORTERM", "truecolor")][..],
                &[("TERM", "dumb"), ("COLORTERM", "truecolor")][..],
            ] {
                let mono = Theme::resolve(setting, env(pairs));
                assert_eq!(mono.color_mode(), ColorMode::Monochrome);
                for style in [
                    mono.base(),
                    mono.ink(),
                    mono.muted(),
                    mono.line(),
                    mono.accent(),
                    mono.leaf(),
                    mono.warn(),
                    mono.danger(),
                    mono.heading(),
                    mono.selected(),
                ] {
                    assert_eq!(style.fg, None, "monochrome must not emit fg: {style:?}");
                    assert_eq!(style.bg, None, "monochrome must not emit bg: {style:?}");
                }
            }
        }
        assert_eq!(
            Theme::new(Palette::DARK, ColorMode::TrueColor).capability(),
            ColorCapability::TrueColor
        );
        assert_eq!(
            Theme::new(Palette::DARK, ColorMode::Monochrome).capability(),
            ColorCapability::Monochrome
        );
    }

    proptest::proptest! {
        #![proptest_config(proptest::test_runner::Config::with_cases(32))]

        #[test]
        fn native_default_never_paints_background_and_explicit_palettes_do(
            setting_idx in 0usize..3,
            light_fgbg in proptest::bool::ANY,
            no_color in proptest::bool::ANY,
            dumb_term in proptest::bool::ANY,
        ) {
            let setting = [ThemeSetting::Auto, ThemeSetting::Dark, ThemeSetting::Light][setting_idx];
            let theme = Theme::resolve(setting, |name| match name {
                "NO_COLOR" if no_color => Some(OsString::from("1")),
                "TERM" if dumb_term => Some(OsString::from("dumb")),
                "COLORFGBG" if light_fgbg => Some(OsString::from("0;15")),
                "COLORFGBG" => Some(OsString::from("15;0")),
                _ => None,
            });
            if no_color || dumb_term {
                proptest::prop_assert_eq!(theme.color_mode(), ColorMode::Monochrome);
                proptest::prop_assert_eq!(theme.base(), Style::default());
                proptest::prop_assert!(theme.selected().add_modifier.contains(Modifier::REVERSED));
            } else if setting == ThemeSetting::Auto {
                proptest::prop_assert!(theme.is_native());
                proptest::prop_assert_eq!(theme.base().bg, None);
                proptest::prop_assert_eq!(theme.ink().fg, None);
                proptest::prop_assert!(theme.selected().add_modifier.contains(Modifier::REVERSED));
            } else {
                proptest::prop_assert!(!theme.is_native());
                proptest::prop_assert!(theme.base().bg.is_some());
                proptest::prop_assert!(theme.selected().bg.is_some());
            }
        }
    }
}
