//! What a trial can come to.
use std::fmt;

/// What a contract concludes from the evidence about both versions.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Verdict {
    /// The candidate may replace the original. Only this is ever published.
    Accepted,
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
            Self::Rejected => f.write_str("rejected"),
            Self::Insufficient(missing) => write!(f, "insufficient evidence: {missing}"),
        }
    }
}
