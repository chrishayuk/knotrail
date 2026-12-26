//! Leaving nothing half done if an operation panics.
use std::panic::{catch_unwind, resume_unwind, AssertUnwindSafe};

/// Run something, then conclude it whatever happened. It counts as failed if
/// it panicked, and the panic goes on afterwards.
pub(super) fn concluded<S, T, E>(
    state: &mut S,
    run: impl FnOnce(&mut S) -> Result<T, E>,
    conclude: impl FnOnce(&mut S, bool),
) -> Result<T, E> {
    // Sound to look at afterwards, because concluding restores it.
    let outcome = catch_unwind(AssertUnwindSafe(|| run(state)));
    conclude(state, matches!(outcome, Ok(Ok(_))));
    outcome.unwrap_or_else(|panic| resume_unwind(panic))
}
