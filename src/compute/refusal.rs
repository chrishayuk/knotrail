//! Why a pass can end without a result.
use super::budget::{Measure, Resource, Work};
use crate::{Error, Id};
use std::{error, fmt};

/// Something that a call names and that is not there.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Absent {
    /// This tick is still to come.
    Tick(u64),
    /// The graph of this tick has no such occurrence.
    Occurrence {
        /// The number given.
        node: Id,
        /// The tick given.
        tick: u64,
    },
    /// Nothing was observed there. To take a replacement back, intervene with
    /// None.
    Observation {
        /// The occurrence given.
        node: Id,
        /// The tick given.
        tick: u64,
    },
    /// This result was [released](super::Session::release).
    Result {
        /// The occurrence it belongs to.
        node: Id,
        /// The tick it belongs to.
        tick: u64,
    },
}
impl fmt::Display for Absent {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Tick(tick) => write!(f, "there is no tick {tick} yet"),
            Self::Occurrence { node, tick } => {
                write!(f, "the graph of tick {tick} has no occurrence {node}")
            }
            Self::Observation { node, tick } => {
                write!(f, "nothing was observed for {node} at tick {tick}")
            }
            Self::Result { node, tick } => {
                write!(f, "the result of {node} at tick {tick} was released")
            }
        }
    }
}
/// Why an [index](super::Options::index) cannot be used. Opening reads its root
/// alone, so damage further down shows when a call needs that part.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Unindexed {
    /// The options name none.
    Unnamed,
    /// The store of the graph does not have it.
    Lost,
    /// It is not an index, or its bytes are not those that were written.
    Damaged,
    /// It describes another graph.
    OtherGraph,
    /// It describes another [version](super::Operations::version) of the
    /// operations.
    OtherVersion,
}
impl fmt::Display for Unindexed {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Unnamed => "no index was named, and opening needs one",
            Self::Lost => "the index is not in the store",
            Self::Damaged => "the index is damaged",
            Self::OtherGraph => "the index describes another graph",
            Self::OtherVersion => "the index describes another version of the operations",
        })
    }
}
/// Why a pass produced nothing. The session is unchanged.
#[derive(Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Refusal<E> {
    /// The graph could not be read, or a commit is refused.
    ///
    /// In an evolution also if an edit that an operation proposed does not fit
    /// the graph, for example `Missing` if it names a use that is not there.
    Graph(Error),
    /// The graph given is not the one the session follows.
    OtherGraph,
    /// The call names something that is not there.
    Absent(Absent),
    /// A value was supplied to this occurrence, and the new graph lacks it.
    Stranded(Id),
    /// An operation selected, or waits for, something it does not have.
    Foreign {
        /// The occurrence that answered so.
        node: Id,
        /// The tick it was asked about.
        tick: u64,
    },
    /// An operation declares another delay, topic or watch than the index says
    /// that the session opened with. So the operations changed and
    /// [their version](super::Operations::version) did not.
    Redeclared {
        /// The occurrence that was asked.
        node: Id,
        /// The tick it was to run at.
        tick: u64,
    },
    /// Opening [needs an index](super::Options::needs_index) and has none.
    Unindexed(Unindexed),
    /// Undelayed uses form a cycle.
    Cycle,
    /// The pass would examine more operations than [`super::Options::operations`].
    Limit,
    /// The call would need more than its [`super::Budget`].
    Budget(Measure, Resource),
    /// [Settling](super::Session::settle) and [learning
    /// again](super::Evolution::learn_again) go on where they were refused, but a limit is
    /// too small for the next step alone. Calling again without a larger limit would do
    /// the same work for nothing.
    NoProgress {
        /// The tick that it stands at. None if everything lost is back, and what is left
        /// is one step for all ticks, or if learning again could not even begin.
        tick: Option<u64>,
        /// Whether it is the [limit on restoring](super::Options::restoring), a
        /// [budget](super::Options::budget) or the [size of a pass](super::Options::operations).
        measure: Measure,
        /// What there was too little of.
        resource: Resource,
        /// What the step needs at least. It can turn out to be more, because an
        /// operation is only asked once its inputs are there.
        needs: Work,
        /// What the options allow.
        allowed: Work,
    },
    /// The call needs this result and found no way to have it. Going on would do the same
    /// again for ever. **That is a fault of Knotrail and not of the call,** so please report
    /// it. Without [`super::Options::held_ticks`] the same call can succeed.
    Stuck {
        /// The occurrence whose result is needed.
        node: Id,
        /// The tick at which it is needed.
        tick: u64,
    },
    /// The caller stopped the call. See [`super::Stop`].
    Stopped,
    /// A saved result was found to be wrong, so the graphs that this evolution learned
    /// may be wrong too. It can still be read and saved.
    /// [`Evolution::learn_again`](super::Evolution::learn_again) mends it.
    Doubtful,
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
            Self::Graph(error) => write!(f, "the graph cannot be used: {error}"),
            Self::OtherGraph => f.write_str("this is not the graph that the session follows"),
            Self::Absent(absent) => absent.fmt(f),
            Self::Stranded(node) => {
                write!(f, "a value was given to {node}, which the new graph lacks")
            }
            Self::Foreign { node, tick } => {
                write!(
                    f,
                    "operation {node} named a use at tick {tick} that it does not have"
                )
            }
            Self::Redeclared { node, tick } => write!(
                f,
                "operation {node} declares something else at tick {tick} than its index says: \
                the operations changed and their version did not"
            ),
            Self::Unindexed(why) => why.fmt(f),
            Self::Doubtful => f.write_str(
                "a saved result was found to be wrong, so the graphs learned here may be wrong \
                 too. Learn them again before any change",
            ),
            Self::Cycle => f.write_str("undelayed uses form a cycle"),
            Self::Limit => f.write_str("the pass would examine too many operations"),
            Self::Budget(measure, resource) => {
                write!(f, "the budget has too few {measure} {resource}")
            }
            Self::NoProgress {
                measure,
                resource,
                needs,
                allowed,
                ..
            } => write!(
                f,
                "too few {measure} {resource} for even one step, so nothing was done: it needs \
                 at least {}, and {} are allowed",
                needs.of(*resource),
                allowed.of(*resource)
            ),
            Self::Stuck { node, tick } => write!(
                f,
                "the call found no way to have the result of {node} at tick {tick} that it \
                 needs. This is a fault of Knotrail, please report it"
            ),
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
            // The message has told this error already.
            Self::Graph(e) => e.source(),
            _ => None,
        }
    }
}
impl<E> From<Absent> for Refusal<E> {
    fn from(absent: Absent) -> Self {
        Self::Absent(absent)
    }
}
impl<E> Refusal<E> {
    /// Whether an occurrence is there, with the given refusal if not.
    pub(super) fn unless<T>(found: Result<Option<T>, Error>, otherwise: Self) -> Result<T, Self> {
        found?.ok_or(otherwise)
    }
}
impl<E> From<Error> for Refusal<E> {
    fn from(e: Error) -> Self {
        Self::Graph(e)
    }
}
