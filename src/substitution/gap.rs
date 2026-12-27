//! What a panel lacks.
use super::panel::Point;
use std::fmt;

/// Why agreement on a [`Panel`](super::Panel) does not settle anything.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Gap {
    /// No tick was observed, or nothing reads the region and nothing is watched.
    Nothing,
    /// Something had a value in too few ticks. In the others it waited.
    Values {
        /// What was compared.
        point: Point,
        /// Ticks in which it had a value.
        seen: u64,
        /// See [`Panel::needed`](super::Panel::needed).
        needed: u64,
    },
}
impl fmt::Display for Gap {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Nothing => f.write_str("nothing was compared"),
            Self::Values {
                point,
                seen,
                needed,
            } => write!(f, "{point} had a value in {seen} of {needed} ticks needed"),
        }
    }
}
