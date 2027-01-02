//! What a session may use. Everything about the engine's options is here.
use crate::{
    refused::Refused,
    wire::{count, flag, only, option, size},
};
use knotrail::compute::{Budget, Evaluation, Options, Work};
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
/// The same options for another session, which is stopped by a flag of its own.
pub(crate) fn with_stop(options: &Options, stop: &Flag) -> Options {
    let (mut options, stop) = (options.clone(), stop.clone());
    options.budget.stop = Some(Arc::new(move || stop.load(Relaxed)));
    options
}
/// The same options with what the request names. Whatever it leaves out stays.
pub(crate) fn changed(from: &Value, options: &Options) -> Result<Options, Refused> {
    let mut options = options.clone();
    if !from["on_demand"].is_null() {
        options.evaluation = match flag(from, "on_demand")? {
            true => Evaluation::OnDemand,
            false => Evaluation::Eager,
        };
    }
    let budget = &mut options.budget;
    budget.logical = work(from, "logical", budget.logical)?;
    budget.physical = work(from, "physical", budget.physical)?;
    Ok(options)
}
/// Bounds on work. An object replaces all of them, and what it leaves out is
/// then unbounded.
fn work(from: &Value, name: &str, before: Work) -> Result<Work, Refused> {
    let work = option(&from[name], |bounds| {
        only(bounds, name, &["operations", "reads", "bytes"])?;
        let most = |field| {
            let most = option(&bounds[field], |_| count(bounds, field))?;
            Ok::<_, Refused>(most.unwrap_or(u64::MAX))
        };
        Ok(Work {
            operations: most("operations")?,
            reads: most("reads")?,
            bytes: most("bytes")?,
            ..Work::UNLIMITED
        })
    })?;
    Ok(work.unwrap_or(before))
}
/// The most bytes that everything derived may take, for all sessions of a repository.
pub(crate) fn capacity(request: &Value) -> Result<u64, Refused> {
    count(request, "capacity")
}
