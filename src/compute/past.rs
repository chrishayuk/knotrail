//! What is known of ticks that nobody has gone over.
//!
//! Verifying a checkpoint starts from an earlier one that counts. All that was declared
//! before that is in the graphs of those ticks, and to go over them would take longer the
//! more ticks there are. So a session can be made that knows its ticks from one on only.
//!
//! **Unavailable is not absent.** Whoever asks about an earlier tick gets [`Past::Unlooked`]
//! and never an empty answer. The only way on is [`Past::or_ask`], which ends the call and
//! leaves word that more is needed. Results need no such answer: before that tick all are in
//! doubt that are not there, so somebody computes them, and that asks as well.
use super::{meter::Meter, Refusal};

/// An answer about a tick.
#[must_use]
pub(super) enum Past<T> {
    /// What there is, which can be nothing.
    Looked(T),
    /// Nobody has looked there. This does not say that there is nothing.
    Unlooked,
}
impl<T> Past<T> {
    pub fn at(tick: u64, since: u64, look: impl FnOnce() -> T) -> Self {
        match tick < since {
            true => Self::Unlooked,
            false => Self::Looked(look()),
        }
    }
    /// The answer, or the end of this call.
    pub fn or_ask<E>(self, meter: &Meter) -> Result<T, Refusal<E>> {
        match self {
            Self::Looked(answer) => Ok(answer),
            Self::Unlooked => Err(meter.lacks_past()),
        }
    }
}
