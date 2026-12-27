//! What a consumer decides.
use super::{boundary::Part, Verdict};
use crate::{
    compute::{Operations, Trace},
    ordered2::Graph,
    Pin,
};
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

/// What the values of a trial were computed with.
///
/// There is no codec here, because a trial compares values and writes none. A
/// log of a session refuses another one by itself.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rules {
    /// See [`Operations::version`](crate::compute::Operations::version).
    pub operations: Pin,
    /// See [`Operations::numerics`](crate::compute::Operations::numerics).
    pub numerics: Option<Pin>,
}
impl Rules {
    /// Those that operations declare.
    pub fn of<O: Operations>(operations: &O) -> Self {
        Self {
            operations: operations.version(),
            numerics: operations.numerics(),
        }
    }
}

/// One of two versions, as a contract gets to see it.
pub struct Version<'a> {
    /// The graph of the original. Before the [first tick](Span::from) of the
    /// candidate both versions run on it.
    pub original: &'a Graph<'a>,
    /// The graph of this version. It is in the same store.
    pub graph: &'a Graph<'a>,
    /// Its part of the region, and where that touches the rest.
    pub part: &'a Part,
    /// What looking took. A contract adds to it.
    pub effort: Effort,
}
/// How much a version took to run, for a consumer to weigh. It depends on what
/// was remembered, so it is no evidence, and no verdict of this crate rests on it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Effort {
    /// Operations looked at, whether they ran or not, once for each call.
    pub examined: u64,
    /// Operations that ran.
    pub ran: u64,
    /// Operations whose result was found instead.
    pub reused: u64,
}
impl Effort {
    /// Add what one call to a session did.
    pub fn add(&mut self, trace: &Trace) {
        self.examined += trace.events().count() as u64;
        self.ran += trace.ran() as u64;
        self.reused += trace.reused() as u64;
    }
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
    /// What it runs the versions with. None says nothing, and then no session
    /// [takes the replacement up](crate::compute::Session::take_up).
    ///
    /// The engine keeps this and does not check it either.
    fn rules(&self) -> Option<Rules> {
        None
    }
    /// Look at one version. Both get the same treatment, starting afresh.
    ///
    /// A replacement can read what depends on the region, if the region did so
    /// before, and so close a cycle through the outside. Only running the
    /// graph shows that, because delays are the consumer's.
    fn observe(&self, version: &mut Version<'_>) -> Result<Self::Evidence, Self::Error>;
    /// Whether the candidate may replace the original, may not, or whether this
    /// evidence cannot tell. Equal evidence must give an equal verdict, with the
    /// same reason.
    fn judge(&self, original: &Self::Evidence, candidate: &Self::Evidence) -> Verdict;
    /// Bytes to keep. Equal evidence must give equal bytes, so leave out
    /// anything that varies from run to run, such as time.
    fn encode(&self, evidence: &Self::Evidence) -> Vec<u8>;
}
