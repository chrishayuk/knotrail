//! Runs wanted operations and whatever they turn out to need.
use super::{
    budget::Work,
    meter::Meter,
    step::{Context, Done, Fresh, Prepared, Step},
    Limits, Operations, Outcome, Place, Refusal,
};
use crate::snapshot::Pin;
use std::{
    collections::{btree_map::Entry, BTreeMap, BTreeSet},
    thread,
};

/// What one wave found out about one operation.
enum Found<V> {
    Done(Box<Done<V>>),
    Needs(Box<[Place]>),
}
/// Places that wait for results, and for how many.
#[derive(Default)]
struct Waiting {
    left: BTreeMap<Place, usize>,
    readers: BTreeMap<Place, Vec<Place>>,
}
impl Waiting {
    fn wait(&mut self, reader: Place, inputs: &[Place]) {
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
        let found = attempt(context, limits, &fresh, &wave)?;
        for (place, found) in wave.iter().zip(found) {
            context.meter.proceed()?;
            match found {
                Found::Done(done) => {
                    fresh.insert(*place, done);
                    ready.extend(waiting.arrive(*place));
                }
                Found::Needs(inputs) => {
                    // Some may have arrived earlier in this wave.
                    let mut inputs = inputs.into_vec();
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
/// many ticks it holds at, unless the context shares nothing. The first refusal in place order is reported.
///
/// The wave is charged as a whole before any of it runs, so what a budget
/// allows depends neither on reuse nor on the number of workers.
fn attempt<O: Operations>(
    context: &Context<'_, '_, O>,
    limits: Limits,
    fresh: &Fresh<O::Value>,
    wave: &[Place],
) -> Result<Vec<Found<O::Value>>, Refusal<O::Error>> {
    let (meter, workers) = (context.meter, limits.workers);
    let steps = finish(
        meter,
        spread(workers, wave, |place| context.resolve(fresh, *place)),
    )?;
    let mut unique = vec![];
    let mut indices: BTreeMap<(Pin, Option<Place>), usize> = BTreeMap::new();
    for step in &steps {
        meter.proceed()?;
        if let Step::Ready(ready) = step {
            if let Entry::Vacant(entry) = indices.entry(context.share(ready)) {
                entry.insert(unique.len());
                unique.push(ready);
            }
        }
    }
    let prepared = finish(
        meter,
        spread(workers, &unique, |ready| context.prepare(ready)),
    )?;
    let logical = steps.iter().filter_map(|step| match step {
        Step::Done(done) => Some(done.work),
        Step::Needs(_) => None,
        Step::Ready(ready) => Some(prepared[indices[&context.share(ready)]].work()),
    });
    let physical = prepared.iter().filter_map(|prepared| match prepared {
        Prepared::Done(_) => None,
        // Its uses were counted when they were looked at.
        Prepared::Run(work) => Some(Work { reads: 0, ..*work }),
    });
    meter.charge(sum(logical), sum(physical))?;

    let todo: Vec<_> = unique.into_iter().zip(prepared).collect();
    let established = finish(
        meter,
        spread(workers, &todo, |(ready, prepared)| match prepared {
            Prepared::Done(done) => Ok(done.clone()),
            Prepared::Run(work) => context.run(ready, *work),
        }),
    )?;
    let size = |done: &Done<O::Value>| Work {
        bytes: done.kept.value().map_or(0, |v| context.ops.size(v) as u64),
        ..Work::default()
    };
    let physical = sum(established.iter().map(|done| size(done)));

    let mut is_reported = vec![false; established.len()];
    let mut found = vec![];
    for step in steps {
        meter.proceed()?;
        found.push(match step {
            Step::Done(done) => Found::Done(done),
            Step::Needs(inputs) => Found::Needs(inputs),
            Step::Ready(ready) => {
                let index = indices[&context.share(&ready)];
                let mut done = established[index].clone();
                // Places that share a cause can differ further back.
                done.provenance = ready.provenance;
                if std::mem::replace(&mut is_reported[index], true) {
                    done.outcome = Outcome::SameCause;
                    done.took = None;
                }
                Found::Done(done)
            }
        });
    }
    let logical = found.iter().filter_map(|found| match found {
        Found::Done(done) => Some(size(done)),
        Found::Needs(_) => None,
    });
    meter.charge(sum(logical), physical)?;
    Ok(found)
}
/// Collect one phase of a wave.
fn finish<T, E>(meter: &Meter, phase: Vec<Result<T, Refusal<E>>>) -> Result<Vec<T>, Refusal<E>> {
    meter.check()?;
    phase.into_iter().collect()
}
fn sum(work: impl Iterator<Item = Work>) -> Work {
    work.fold(Work::default(), Work::plus)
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
