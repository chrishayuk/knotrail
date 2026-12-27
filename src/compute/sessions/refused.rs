//! Why a saved session was not opened.
use crate::{
    compute::{tables::Failed, Refusal, Unmade},
    ordered2::Failure,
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
    /// The budget did not allow it, or the graph cannot be used.
    Refused(Refusal<E>),
}
impl<E: fmt::Display> fmt::Display for Unopened<E> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Saved(e) => write!(f, "the saved session cannot be read: {e}"),
            Self::Unmade(e) => write!(f, "the saved session cannot go on: {e}"),
            Self::Refused(e) => write!(f, "opening the saved session was refused: {e}"),
        }
    }
}
impl<E: fmt::Debug + fmt::Display + 'static> error::Error for Unopened<E> {
    fn source(&self) -> Option<&(dyn error::Error + 'static)> {
        match self {
            Self::Saved(e) => e.source(),
            Self::Unmade(e) => e.source(),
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
