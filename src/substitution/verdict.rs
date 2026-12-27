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
            Self::Rejected => f.write_str("rejected"),
            Self::Insufficient(missing) => write!(f, "insufficient evidence: {missing}"),
        }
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
