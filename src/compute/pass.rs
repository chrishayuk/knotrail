//! Runs wanted operations and whatever they turn out to need.
use super::{
    step::{Context, Done, Established, Fresh, Step},
    Limits, Operations, Outcome, Place, Refusal,
};
use crate::snapshot::Pin;
use std::{
    collections::{btree_map::Entry, BTreeMap, BTreeSet},
    thread,
};

/// What one wave found out about one operation.
enum Found<V> {
    Done(Done<V>),
    Needs(BTreeSet<Place>),
}
/// Places that wait for results, and for how many.
#[derive(Default)]
struct Waiting {
    left: BTreeMap<Place, usize>,
    readers: BTreeMap<Place, Vec<Place>>,
}
impl Waiting {
    fn wait(&mut self, reader: Place, inputs: &BTreeSet<Place>) {
        self.left.insert(reader, inputs.len());
        for input in inputs {
            self.readers.entry(*input).or_default().push(reader);
        }
    }
    /// Readers for which this was the last missing result.
    fn arrive(&mut self, input: Place) -> Vec<Place> {
        let mut readers = self.readers.remove(&input).unwrap_or_default();
        readers.retain(|reader| {
            let left = self.left.entry(*reader).or_default();
            *left = left.saturating_sub(1);
            *left == 0
        });
        readers
    }
}
/// Establish every wanted result, in waves of operations that can run at the
/// same time. Inputs are discovered as operations ask for them.
///
/// The waves, the limit and the reported refusal do not depend on the number
/// of workers. Nothing is kept unless the whole pass succeeds.
pub(super) fn run<O: Operations>(
    context: &Context<'_, '_, O>,
    limits: Limits,
    wanted: BTreeSet<Place>,
) -> Result<Fresh<O::Value>, Refusal<O::Error>> {
    let mut fresh = Fresh::new();
    let mut waiting = Waiting::default();
    let mut ready = wanted.clone();
    let mut known = wanted;
    while !ready.is_empty() {
        // Reuse counts too, so a refusal does not depend on what was kept.
        if known.len() > limits.operations {
            return Err(Refusal::Limit);
        }
        let wave: Vec<Place> = std::mem::take(&mut ready).into_iter().collect();
        for (place, found) in wave.iter().zip(attempt(context, limits, &fresh, &wave)?) {
            match found {
                Found::Done(done) => {
                    fresh.insert(*place, done);
                    ready.extend(waiting.arrive(*place));
                }
                Found::Needs(mut inputs) => {
                    // Some may have arrived earlier in this wave.
                    inputs.retain(|input| !fresh.contains_key(input));
                    if inputs.is_empty() {
                        ready.insert(*place);
                    }
                    waiting.wait(*place, &inputs);
                    ready.extend(inputs.iter().filter(|input| !known.contains(input)));
                    known.extend(inputs);
                }
            }
        }
    }
    // Whatever is still waiting is waiting for itself.
    match fresh.len() == known.len() {
        true => Ok(fresh),
        false => Err(Refusal::Cycle),
    }
}
/// Try a wave of operations. Each distinct cause is established once, however
/// many ticks it holds at. The first refusal in place order is reported.
fn attempt<O: Operations>(
    context: &Context<'_, '_, O>,
    limits: Limits,
    fresh: &Fresh<O::Value>,
    wave: &[Place],
) -> Result<Vec<Found<O::Value>>, Refusal<O::Error>> {
    let resolved = spread(limits.workers, wave, |place| context.resolve(fresh, *place));
    let mut steps = vec![];
    for step in resolved {
        steps.push(step?);
    }
    let mut unique = vec![];
    let mut indices: BTreeMap<Pin, usize> = BTreeMap::new();
    for step in &steps {
        if let Step::Ready(ready) = step {
            if let Entry::Vacant(entry) = indices.entry(ready.cause) {
                entry.insert(unique.len());
                unique.push(ready);
            }
        }
    }
    let established: Vec<Established<O>> =
        spread(limits.workers, &unique, |ready| context.establish(ready));
    let mut results = BTreeMap::new();
    for done in established {
        let done = done?;
        results.insert(done.kept.cause, (false, done));
    }
    let find = |step| match step {
        Step::Done(done) => Some(Found::Done(done)),
        Step::Needs(inputs) => Some(Found::Needs(inputs)),
        Step::Ready(ready) => {
            let (is_reported, done) = results.get_mut(&ready.cause)?;
            let mut done = done.clone();
            if std::mem::replace(is_reported, true) {
                done.outcome = Outcome::SameCause(ready.cause);
                done.took = None;
            }
            Some(Found::Done(done))
        }
    };
    let found: Option<Vec<_>> = steps.into_iter().map(find).collect();
    Ok(found.expect("every cause was established"))
}
/// Map independent items in order, on several threads if that was allowed.
fn spread<T: Sync, R: Send>(workers: usize, items: &[T], work: impl Fn(&T) -> R + Sync) -> Vec<R> {
    let workers = workers.clamp(1, items.len().max(1));
    if workers == 1 {
        return items.iter().map(work).collect();
    }
    let work = &work;
    thread::scope(|scope| {
        let parts = items.chunks(items.len().div_ceil(workers));
        let running: Vec<_> = parts
            .map(|part| scope.spawn(move || part.iter().map(work).collect::<Vec<_>>()))
            .collect();
        running
            .into_iter()
            .flat_map(|r| r.join().unwrap_or_else(|e| std::panic::resume_unwind(e)))
            .collect()
    })
}
