//! How a session or an evolution works.
use super::{Budget, Evaluation, Schedule};
use crate::Pin;

/// How a session or an evolution works. Results, causes and provenance never
/// depend on any of this. What is refused, and when it is computed, can.
///
/// ```
/// use knotrail::compute::Options;
/// const OPTIONS: Options = Options {
///     operations: 10_000,
///     workers: 4,
///     ..Options::DEFAULT
/// };
/// # assert_eq!((OPTIONS.workers, OPTIONS.remembered), (4, 0));
/// ```
#[derive(Clone, Debug)]
pub struct Options {
    /// The most operations examined in one pass, whether run or reused. Beyond
    /// it a call ends with [`super::Refusal::Limit`].
    ///
    /// A call can take several passes. An evolution takes one or more for each
    /// tick, so this need not grow with its history. It does not depend on what
    /// is held. [Stopping early](super::Session::skip_provenance) examines
    /// less, and goes on under this bound.
    pub operations: usize,
    /// Threads used for independent operations.
    pub workers: usize,
    /// Bytes of superseded results held in case a later revision needs them,
    /// as measured by [`super::Operations::size`].
    pub remembered: usize,
    /// When affected results are computed.
    pub evaluation: Evaluation,
    /// In which order operations run.
    pub schedule: Schedule,
    /// What each call may spend, with everything that it wakes. Creating or
    /// resuming a session is the first call.
    ///
    /// Following a commit counts as well: physical reads include the uses
    /// compared with the commit before and those searched for delays. Saving
    /// is not covered.
    pub budget: Budget,
    /// A [`super::DeclaredIndex`] of the commit that a session starts from or
    /// resumes with. The store of the graph has to hold it.
    ///
    /// With one, opening asks the consumer about no occurrence. An evolution
    /// needs one [made for it](super::DeclaredIndex::build_evolving), or it asks
    /// each whether it [edits](super::Evolve::is_editor). An index is used only
    /// if it is there and describes this graph and
    /// [version](super::Operations::version). Otherwise every occurrence is asked,
    /// as without one, and [`super::Session::is_indexed`] tells which it was. Later
    /// changes of this have no effect.
    pub index: Option<Pin>,
    /// Whether to refuse to open without [`Options::index`], in place of asking
    /// about every occurrence. [`super::Refusal::Unindexed`] then says why it
    /// cannot be used. Later changes of this have no effect.
    pub needs_index: bool,
    /// An [`super::OrderIndex`] of the commit for which
    /// [`super::Session::skip_provenance`] is called. With one that fits, that
    /// call looks at no use. It still reads the whole index into memory. One that
    /// is lost, damaged or of something else is not used.
    pub order: Option<Pin>,
}
impl Options {
    /// Bounds nothing, uses one worker, remembers nothing that was superseded
    /// and computes with each change.
    pub const DEFAULT: Self = Self {
        operations: usize::MAX,
        workers: 1,
        remembered: 0,
        evaluation: Evaluation::Eager,
        schedule: Schedule::Waves,
        budget: Budget::UNLIMITED,
        index: None,
        needs_index: false,
        order: None,
    };
    pub(super) fn limits(&self) -> Limits {
        Limits {
            operations: self.operations,
            workers: self.workers,
        }
    }
}
impl Default for Options {
    fn default() -> Self {
        Self::DEFAULT
    }
}
/// Bounds on one pass.
#[derive(Clone, Copy)]
pub(super) struct Limits {
    pub operations: usize,
    pub workers: usize,
}
