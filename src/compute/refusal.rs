//! Bounds, and why a pass can end without a result.
use super::budget::{Measure, Resource};
use crate::snapshot::{Error, Id};

/// Why a pass produced nothing. The session is unchanged.
#[derive(Debug, PartialEq, Eq)]
pub enum Refusal<E> {
    /// The graph could not be read, or is not the one the session follows.
    Graph(Error),
    /// Undelayed uses form a cycle.
    Cycle,
    /// The pass would examine more operations than [`Limits::operations`].
    Limit,
    /// The call would need more than its [`super::Budget`].
    Budget(Measure, Resource),
    /// The caller stopped the call. See [`super::Stop`].
    Stopped,
    /// An operation refused.
    Operation {
        /// The occurrence that refused.
        node: Id,
        /// The tick it was computing.
        tick: u64,
        /// The consumer's reason.
        error: E,
    },
}
impl<E> From<Error> for Refusal<E> {
    fn from(e: Error) -> Self {
        Self::Graph(e)
    }
}
/// Bounds on one pass and on memory between passes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Limits {
    /// Operations examined in one pass, whether run or reused.
    pub operations: usize,
    /// Threads used for independent operations. Results do not depend on it.
    pub workers: usize,
    /// Bytes of superseded results held in case a later revision needs them,
    /// as measured by [`super::Operations::size`].
    pub remembered: usize,
}
