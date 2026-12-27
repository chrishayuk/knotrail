//! What a consumer decides.
use super::{boundary::Part, Verdict};
use crate::{ordered2::Graph, Pin};
use std::ops::Range;

/// The history that a contract judges a replacement on.
///
/// A replacement can behave otherwise if it is taken up later, because it then
/// has no results of its own at the ticks before. So what was judged for one
/// first tick says nothing about another.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Span {
    /// The first tick that runs on the replacement. Before it the original runs.
    /// Zero means that the replacement was there from the start.
    pub from: u64,
    /// The ticks whose results were compared.
    pub judged: Range<u64>,
}

/// Says when one version of a region may stand in for another.
///
/// Observing must be deterministic and must not change anything outside.
pub trait Contract {
    /// What an observation saw.
    type Evidence;
    /// Why an observation could not be made.
    type Error;
    /// Identifies everything that decides: the code that runs, the inputs
    /// and the comparison. Change it whenever one of them changes.
    fn version(&self) -> Pin;
    /// From which tick the candidate runs, and which ticks are judged. A receipt
    /// names both, and is never asked again under a contract with another first
    /// tick. A contract that runs nothing says zero and no ticks.
    ///
    /// The engine keeps this and does not check it, so it is your word.
    /// [`Panel`](super::Panel) says what it really does.
    fn span(&self) -> Span;
    /// Look at one version. Both get the same treatment, starting afresh.
    ///
    /// A replacement can read what depends on the region, if the region did so
    /// before, and so close a cycle through the outside. Only running the
    /// graph shows that, because delays are the consumer's.
    fn observe(&self, graph: &Graph<'_>, part: &Part) -> Result<Self::Evidence, Self::Error>;
    /// Whether the candidate may replace the original, may not, or whether this
    /// evidence cannot tell. Equal evidence must give an equal verdict, with the
    /// same reason.
    fn judge(&self, original: &Self::Evidence, candidate: &Self::Evidence) -> Verdict;
    /// Bytes to keep. Equal evidence must give equal bytes, so leave out
    /// anything that varies from run to run, such as time.
    fn encode(&self, evidence: &Self::Evidence) -> Vec<u8>;
}
