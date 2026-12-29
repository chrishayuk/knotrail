//! How a session or an evolution works.
use super::{Budget, Evaluation, Schedule, Work};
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
    /// How many ticks keep their results after each call, the latest ones first. At
    /// least the last one does, and as many as the longest delay reads back.
    ///
    /// A result that has not changed since an earlier tick stays for that one too. What
    /// goes counts as [lost](super::Status::Lost): something that needs it
    /// restores it, which [`Options::restoring`] bounds. No answer, cause or commit
    /// depends on this, and neither does the logical work that a call is charged.
    /// Evidence is not concerned. See [`Options::held_evidence`].
    ///
    /// [`Session::demand`](super::Session::demand) lets the caller read what it asked for
    /// until the next call, however old it is.
    /// [`Session::settle`](super::Session::settle) restores only what stays.
    ///
    /// To restore something can take a result that was [released](super::Session::release).
    /// That counts as restoring too, unless the call needs that result itself, and
    /// it stays released.
    pub held_ticks: u64,
    /// Bytes of saved evidence that stay in memory, counted as the log holds it. What
    /// goes is read again from the repository when something needs it, and compared with
    /// its digest. If that fails the call is refused and nothing has changed.
    ///
    /// This counts for sessions that [`Sessions`](super::Sessions) saves or opens, from
    /// the next save on. What no save has taken stays, and so do replacements. Without a
    /// limit nothing goes. No answer and no charge depends on it.
    pub held_evidence: usize,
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
    /// The most logical work of one call to restore results that were lost when a
    /// session was [made again](super::Log::session) or that
    /// [`Options::held_ticks`] left no room for. See [`super::Measure::Restoring`].
    pub restoring: Work,
    /// A [`super::DeclaredIndex`] of the commit that a session starts from or
    /// resumes with. The store of the graph has to hold it.
    ///
    /// With one, opening asks the consumer about no occurrence, except that an
    /// evolution still asks each whether it [edits](super::Evolve::is_editor). It is used only
    /// if it is there and describes this graph and
    /// [version](super::Operations::version). Otherwise every occurrence is asked,
    /// as without one, and [`super::Session::is_indexed`] tells which it was. Later
    /// changes of this have no effect.
    pub index: Option<Pin>,
    /// Whether to refuse to open without [`Options::index`], in place of asking
    /// about every occurrence. [`super::Refusal::Unindexed`] then says why it
    /// cannot be used. Later changes of this have no effect.
    pub needs_index: bool,
}
impl Options {
    /// Bounds nothing, uses one worker, remembers nothing that was superseded
    /// and computes with each change.
    pub const DEFAULT: Self = Self {
        operations: usize::MAX,
        workers: 1,
        remembered: 0,
        held_ticks: u64::MAX,
        held_evidence: usize::MAX,
        evaluation: Evaluation::Eager,
        schedule: Schedule::Waves,
        budget: Budget::UNLIMITED,
        restoring: Work::UNLIMITED,
        index: None,
        needs_index: false,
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
