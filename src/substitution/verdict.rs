//! What a trial can come to.
use std::fmt;

/// What a contract concludes from the evidence about both versions.
#[derive(Clone, Debug, PartialEq)]
pub enum Verdict {
    /// The candidate may replace the original. A [`Panel`](super::Panel) says so
    /// if nothing differed at all.
    Accepted,
    /// The candidate may replace the original, although something differed, or
    /// was allowed to. Published too, and never the same as [`Self::Accepted`].
    Within {
        /// What the consumer allowed.
        terms: Terms,
        /// The largest difference that the consumer reported. None if it
        /// reported none, for example because nothing differed. Never NaN, which
        /// cannot be stored.
        furthest: Option<f64>,
    },
    /// The candidate behaves otherwise, and may replace the original because the
    /// consumer's own objective prefers it. Published too. **It says nothing
    /// about being the same**, and no contract of this crate concludes it.
    Preferred {
        /// What the consumer compared them by.
        objective: Objective,
        /// The score of the original, in the consumer's own form.
        original: String,
        /// The score of the candidate, in the consumer's own form.
        candidate: String,
    },
    /// The evidence speaks against the candidate.
    Rejected,
    /// The evidence decides neither way. The text says what is missing, in the
    /// consumer's words. Knotrail keeps it in the receipt and never reads it.
    Insufficient(String),
}
impl fmt::Display for Verdict {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Accepted => f.write_str("accepted"),
            Self::Within { terms, furthest } => {
                write!(f, "accepted within {terms}")?;
                match furthest {
                    Some(most) => write!(f, ", the furthest apart by {most}"),
                    None => Ok(()),
                }
            }
            Self::Preferred {
                objective,
                original,
                candidate,
            } => write!(
                f,
                "not the same, preferred by {objective}: {candidate:?} over {original:?}"
            ),
            Self::Rejected => f.write_str("rejected"),
            Self::Insufficient(missing) => write!(f, "insufficient evidence: {missing}"),
        }
    }
}
/// How a consumer names what it prefers by. Knotrail keeps it and never reads it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Objective {
    /// What is better, in the consumer's words.
    pub name: String,
    /// Changes whenever what is better does.
    pub version: u64,
}
impl fmt::Display for Objective {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:?}, version {}", self.name, self.version)
    }
}
/// How a consumer names a tolerance. Knotrail keeps it and never reads it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Terms {
    /// What is allowed, in the consumer's words.
    pub name: String,
    /// Changes whenever what is allowed does.
    pub version: u64,
}
impl fmt::Display for Terms {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:?}, version {}", self.name, self.version)
    }
}
impl Verdict {
    /// Whether [`substitute`](super::substitute) publishes it. Private, because
    /// either answer would be wrong for evidence that is not enough.
    pub(super) fn is_published(&self) -> bool {
        match self {
            Self::Accepted | Self::Within { .. } | Self::Preferred { .. } => true,
            Self::Rejected | Self::Insufficient(_) => false,
        }
    }
}
