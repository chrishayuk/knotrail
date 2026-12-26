//! What a consumer decides.
use super::boundary::Boundary;
use crate::{ordered2::Graph, snapshot::Pin};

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
    /// Look at one version. Both get the same treatment, starting afresh.
    fn observe(
        &self,
        graph: &Graph<'_>,
        boundary: &Boundary,
    ) -> Result<Self::Evidence, Self::Error>;
    /// Whether the candidate may replace the original.
    fn accepts(&self, original: &Self::Evidence, candidate: &Self::Evidence) -> bool;
    /// Bytes to keep. Equal evidence must give equal bytes, so leave out
    /// anything that varies from run to run, such as time.
    fn encode(&self, evidence: &Self::Evidence) -> Vec<u8>;
}
