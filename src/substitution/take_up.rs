//! A replacement that a running session takes up with its evidence.
use super::{trial::admit, Receipt, Rules, Verdict};
use crate::{
    compute::{Operations, Refusal, Session, Trace},
    ordered2::{Graph, Store},
    Error, Pin,
};
use std::{error, fmt};

/// Why a session did not take a replacement up. It is as it was.
#[derive(Debug, PartialEq)]
#[non_exhaustive]
pub enum NotTaken<E> {
    /// The receipt has a verdict that is not published either.
    Verdict(Verdict),
    /// The receipt does not say what it was judged with.
    Undeclared,
    /// It was judged with other operations.
    OtherOperations {
        /// Their version in the receipt.
        receipt: Pin,
        /// Their version in the session.
        session: Pin,
    },
    /// It was judged under other numerical rules.
    OtherNumerics {
        /// Those of the receipt.
        receipt: Option<Pin>,
        /// Those of the session.
        session: Option<Pin>,
    },
    /// It replaces a part of another commit than the next tick runs on.
    OtherCommit {
        /// The original of the receipt.
        receipt: Pin,
        /// What the session follows.
        session: Pin,
    },
    /// This earlier tick ran on another commit than the original, and the trial
    /// knew only the original.
    OtherPast(u64),
    /// It was judged from another tick on than the next one.
    OtherStart {
        /// The first tick of the candidate in the receipt.
        receipt: u64,
        /// The next tick of the session.
        session: u64,
    },
    /// The edits do not lead to the candidate, or the store could not be read.
    Failed(Error),
    /// The session refused to move, as it can with any other commit.
    Session(Refusal<E>),
}
impl<E: fmt::Display> fmt::Display for NotTaken<E> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Verdict(verdict) => write!(f, "the verdict is: {verdict}"),
            Self::Undeclared => f.write_str("the receipt does not say what it was judged with"),
            Self::OtherOperations { .. } => f.write_str("it was judged with other operations"),
            Self::OtherNumerics { .. } => f.write_str("it was judged under other numerical rules"),
            Self::OtherCommit { .. } => f.write_str("it replaces a part of another commit"),
            Self::OtherPast(tick) => {
                write!(f, "tick {tick} ran on another commit than was judged")
            }
            Self::OtherStart { receipt, session } => write!(
                f,
                "it was judged from tick {receipt} on, and the next tick is {session}"
            ),
            Self::Failed(e) => write!(f, "the replacement could not be built: {e}"),
            Self::Session(refusal) => write!(f, "the session refused it: {refusal}"),
        }
    }
}
impl<E: fmt::Debug + fmt::Display + 'static> error::Error for NotTaken<E> {
    fn source(&self) -> Option<&(dyn error::Error + 'static)> {
        match self {
            Self::Failed(e) => Some(e),
            Self::Session(refusal) => refusal.source(),
            _ => None,
        }
    }
}
impl<E> From<Error> for NotTaken<E> {
    fn from(e: Error) -> Self {
        Self::Failed(e)
    }
}
impl<O: Operations> Session<O> {
    /// Let the ticks to come run on a replacement, if its receipt is about
    /// exactly that: judged with these operations, on the commit that every tick
    /// so far ran on, from the next tick on, and with a verdict that is published.
    /// Everything else is refused before anything changes.
    ///
    /// The [identity](Receipt::identity) of the receipt goes into the log as the
    /// reason. [`Session::revise_from`] still moves without evidence, and what it
    /// writes there is the caller's. So keep the receipt: the log holds only its
    /// digest. The candidate is added to the store if it is not there.
    ///
    /// **Not checked:** whether the session was told what the contract observed.
    /// The receipt has no form of that which the engine could compare. A later
    /// correction of an earlier tick is not covered by the receipt either.
    pub fn take_up(
        &mut self,
        store: &mut Store<'_>,
        receipt: &Receipt,
    ) -> Result<Trace, NotTaken<O::Error>> {
        self.is_judged(receipt)?;
        let reason = receipt.identity()?;
        let candidate = receipt.rebuild(store)?;
        let candidate = admit(store, candidate)?;
        let graph = Graph::open(store, candidate)?;
        let next = self.ticks();
        self.revise_from(&graph, next, Some(reason))
            .map_err(NotTaken::Session)
    }
    fn is_judged(&self, receipt: &Receipt) -> Result<(), NotTaken<O::Error>> {
        if !receipt.verdict.is_published() {
            return Err(NotTaken::Verdict(receipt.verdict.clone()));
        }
        let judged = receipt.rules.ok_or(NotTaken::Undeclared)?;
        let now = Rules::of(self.operations());
        if judged.operations != now.operations {
            return Err(NotTaken::OtherOperations {
                receipt: judged.operations,
                session: now.operations,
            });
        }
        if judged.numerics != now.numerics {
            return Err(NotTaken::OtherNumerics {
                receipt: judged.numerics,
                session: now.numerics,
            });
        }
        let original = receipt.original;
        if self.revision() != original {
            return Err(NotTaken::OtherCommit {
                receipt: original,
                session: self.revision(),
            });
        }
        let (from, next) = (receipt.from(), self.ticks());
        if from != next {
            return Err(NotTaken::OtherStart {
                receipt: from,
                session: next,
            });
        }
        let is_other = |tick: &u64| self.revision_at(*tick) != Some(original);
        match (0..next).find(is_other) {
            Some(tick) => Err(NotTaken::OtherPast(tick)),
            None => Ok(()),
        }
    }
}
