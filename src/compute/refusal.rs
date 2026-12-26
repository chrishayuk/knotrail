//! Bounds, and why a pass can end without a result.
use super::budget::{Measure, Resource};
use crate::snapshot::{Error, Id};
use std::{error, fmt};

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
impl<E: fmt::Display> fmt::Display for Refusal<E> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Graph(_) => f.write_str("the graph cannot be used"),
            Self::Cycle => f.write_str("undelayed uses form a cycle"),
            Self::Limit => f.write_str("the pass would examine too many operations"),
            Self::Budget(measure, resource) => {
                write!(f, "the budget has too few {measure} {resource}")
            }
            Self::Stopped => f.write_str("the caller stopped the call"),
            Self::Operation { node, tick, error } => {
                write!(f, "operation {node} refused at tick {tick}: {error}")
            }
        }
    }
}
/// The consumer's reason is part of the message, since it need not be an error
/// type itself.
impl<E: fmt::Debug + fmt::Display> error::Error for Refusal<E> {
    fn source(&self) -> Option<&(dyn error::Error + 'static)> {
        match self {
            Self::Graph(e) => Some(e),
            _ => None,
        }
    }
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
