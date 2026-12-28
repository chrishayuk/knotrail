//! Why a saved session was not opened.
use crate::{
    compute::{tables::Failed, Refusal, Unmade},
    ordered2::Failure,
    Hex, Pin,
};
use std::{error, fmt};

/// Why a saved session or evolution could not go on.
#[derive(Debug)]
#[non_exhaustive]
pub enum Unopened<E> {
    /// It could not be read from the repository.
    Saved(Failed),
    /// It was read and does not fit the operations, the codec or the store given.
    Unmade(Unmade<E>),
    /// The repository lacks this commit, which the saved evolution builds on. v0.9.0 left
    /// it out of a save after a [rebase](crate::compute::Evolution::rebase) on a commit that
    /// the evolution had learned itself. Nothing of the evidence is lost, and the log makes
    /// it again. In a [copy](crate::ordered2::Repository::backup) of the file, load the
    /// store, follow the [log](super::Sessions::log) with
    /// [`Log::evolution`](crate::compute::Log::evolution) in it, and
    /// [compact](crate::ordered2::Repository::compact) the copy with that store.
    Lacking(Pin),
    /// The budget did not allow it, or the graph cannot be used.
    Refused(Refusal<E>),
}
impl<E: fmt::Display> fmt::Display for Unopened<E> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Saved(e) => write!(f, "the saved session cannot be read: {e}"),
            Self::Unmade(e) => write!(f, "the saved session cannot go on: {e}"),
            Self::Lacking(commit) => write!(
                f,
                "the repository lacks the commit {:?} that the saved evolution builds on. In a \
                 copy of the file its log can make it again: follow the log with \
                 Log::evolution, and compact the copy with the same store",
                Hex(commit)
            ),
            Self::Refused(e) => write!(f, "opening the saved session was refused: {e}"),
        }
    }
}
impl<E: fmt::Debug + fmt::Display + 'static> error::Error for Unopened<E> {
    fn source(&self) -> Option<&(dyn error::Error + 'static)> {
        match self {
            Self::Saved(e) => e.source(),
            Self::Unmade(e) => e.source(),
            Self::Lacking(_) => None,
            Self::Refused(e) => e.source(),
        }
    }
}
impl<E> From<Failed> for Unopened<E> {
    fn from(failed: Failed) -> Self {
        match failed {
            Failed::Stopped => Self::Refused(Refusal::Stopped),
            failed => Self::Saved(failed),
        }
    }
}
impl<E> From<Failure> for Unopened<E> {
    fn from(failure: Failure) -> Self {
        Self::Saved(failure.into())
    }
}
impl<E> From<Refusal<E>> for Unopened<E> {
    fn from(refusal: Refusal<E>) -> Self {
        Self::Refused(refusal)
    }
}
impl<E> From<Unmade<E>> for Unopened<E> {
    fn from(unmade: Unmade<E>) -> Self {
        // A caller that runs out of budget need not know what was read by then.
        match unmade {
            Unmade::Refused { refusal, .. } => Self::Refused(refusal),
            unmade => Self::Unmade(unmade),
        }
    }
}
