//! What a session may use. Everything about the engine's options is here.
use crate::{
    refused::Refused,
    wire::{count, only, size},
};
use knotrail::compute::{Budget, Evaluation, Options};
use serde_json::Value;
use std::sync::{
    atomic::{AtomicBool, Ordering::Relaxed},
    Arc,
};

/// Raised to end the call that is running.
pub(crate) type Flag = Arc<AtomicBool>;

/// The host's function runs under a lock of its own, as Python's does, so more
/// than one worker would only wait. One also keeps it on the calling thread.
const WORKERS: usize = 1;

/// Compute with each change, also after a restart, and stop when asked.
pub(crate) fn options(request: &Value, stop: &Flag) -> Result<Options, Refused> {
    let (limits, stop) = (&request["limits"], stop.clone());
    only(limits, "limits", &["operations", "remembered"])?;
    Ok(Options {
        operations: size(limits, "operations")?,
        workers: WORKERS,
        remembered: size(limits, "remembered")?,
        evaluation: Evaluation::Eager,
        budget: Budget {
            stop: Some(Arc::new(move || stop.load(Relaxed))),
            ..Budget::UNLIMITED
        },
        ..Options::DEFAULT
    })
}
/// The most bytes that everything derived may take, for all sessions of a repository.
pub(crate) fn capacity(request: &Value) -> Result<u64, Refused> {
    count(request, "capacity")
}
