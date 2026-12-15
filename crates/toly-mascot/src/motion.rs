//! How much the armadillos move.

use std::ffi::OsString;
use std::fmt;
use std::str::FromStr;

/// Spelling of [`Motion::Full`].
const FULL_NAME: &str = "full";
/// Spelling of [`Motion::Reduced`].
const REDUCED_NAME: &str = "reduced";
/// Spelling of [`Motion::Off`].
const OFF_NAME: &str = "off";

/// The animation level. `Reduced` and `Off` draw the same still armadillos.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Motion {
    /// Calm idle, trot, and rolling.
    #[default]
    Full,
    /// No movement: every posture shows its final pose.
    Reduced,
    /// Animations disabled.
    Off,
}

impl Motion {
    /// The level to use: an explicit choice wins, and `Auto` defaults to full motion.
    #[must_use]
    pub fn resolve(chosen: Option<Self>, _env: impl Fn(&str) -> Option<OsString>) -> Self {
        chosen.unwrap_or(Self::Full)
    }

    /// Whether anything moves.
    #[must_use]
    pub const fn animates(self) -> bool {
        matches!(self, Self::Full)
    }
}

impl fmt::Display for Motion {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(match self {
            Self::Full => FULL_NAME,
            Self::Reduced => REDUCED_NAME,
            Self::Off => OFF_NAME,
        })
    }
}

/// A motion level name that is not recognized.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("unknown motion level `{0}`: expected {FULL_NAME}, {REDUCED_NAME} or {OFF_NAME}")]
pub struct UnknownMotion(String);

impl FromStr for Motion {
    type Err = UnknownMotion;

    fn from_str(name: &str) -> Result<Self, Self::Err> {
        match name {
            FULL_NAME => Ok(Self::Full),
            REDUCED_NAME => Ok(Self::Reduced),
            OFF_NAME => Ok(Self::Off),
            other => Err(UnknownMotion(other.to_owned())),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::environment;

    /// Every level.
    const EVERY_LEVEL: [Motion; 3] = [Motion::Full, Motion::Reduced, Motion::Off];

    #[test]
    fn auto_motion_always_defaults_to_full() {
        for variables in [
            &[][..],
            &[("SSH_AUTH_SOCK", "value")],
            &[("SSH_CONNECTION", "value")],
            &[("SSH_CLIENT", "value")],
            &[("SSH_TTY", "value")],
        ] {
            assert_eq!(
                Motion::resolve(None, environment(variables)),
                Motion::Full,
                "{variables:?}"
            );
        }
    }

    #[test]
    fn an_explicit_choice_is_preserved() {
        for chosen in EVERY_LEVEL {
            assert_eq!(Motion::resolve(Some(chosen), environment(&[])), chosen);
        }
    }

    #[test]
    fn names_round_trip_and_only_full_animates() {
        for motion in EVERY_LEVEL {
            assert_eq!(motion.to_string().parse(), Ok(motion));
            assert_eq!(motion.animates(), motion == Motion::Full);
        }
        assert!("slow".parse::<Motion>().is_err());
    }
}
