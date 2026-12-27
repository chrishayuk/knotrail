//! Runs wanted operations and whatever they turn out to need.
use super::{
    budget::Work,
    meter::Meter,
    options::Limits,
    step::{Context, Done, Fresh, Prepared, Step},
    Operations, Outcome, Place, Refusal, Schedule,
};
use crate::Pin;
use std::{
    collections::{btree_map::Entry, BTreeMap, BTreeSet},
    panic::resume_unwind,
    sync::atomic::{AtomicUsize, Ordering::Relaxed},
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
/// Results of this pass by what identifies them, if later operations of the same
/// pass can share them. A wave shares within itself.
type Earlier<V> = BTreeMap<(Pin, Option<Place>), Done<V>>;

/// Establish every wanted result. Nothing is kept unless the whole pass succeeds.
pub(super) fn run<O: Operations>(
    context: &Context<'_, '_, O>,
    limits: Limits,
    wanted: BTreeSet<Place>,
) -> Result<Fresh<O::Value>, Refusal<O::Error>> {
    match context.schedule {
        Schedule::Waves => in_waves(context, limits, wanted),
        Schedule::OneByOne => one_by_one(context, limits, wanted),
    }
}
/// One operation after another. If one lacks inputs, those come first, and
/// nothing else is looked at in between.
fn one_by_one<O: Operations>(
    context: &Context<'_, '_, O>,
    limits: Limits,
    wanted: BTreeSet<Place>,
) -> Result<Fresh<O::Value>, Refusal<O::Error>> {
    let mut fresh = Fresh::new();
    let mut earlier = Earlier::new();
    let mut known = wanted.clone();
    // What is restored is bounded apart.
    let mut examined = own(context, &wanted);
    // The next one is last. Those that wait for an input stay below it.
    let mut next: Vec<Place> = wanted.into_iter().rev().collect();
    let mut waiting = BTreeSet::new();
    while let Some(place) = next.pop() {
        if examined > limits.operations {
            return Err(Refusal::Limit);
        }
        if fresh.contains_key(&place) {
            continue;
        }
        for found in attempt(context, limits, &fresh, &mut earlier, &[place])? {
            match found {
                Found::Done(done) => {
                    waiting.remove(&place);
                    fresh.insert(place, done);
                }
                Found::Needs(inputs) => {
                    waiting.insert(place);
                    if inputs.iter().any(|input| waiting.contains(input)) {
                        return Err(Refusal::Cycle);
                    }
                    let new: Vec<_> = inputs.iter().filter(|p| known.insert(**p)).collect();
                    examined += own(context, new);
                    next.push(place);
                    next.extend(inputs.iter().rev());
                }
            }
        }
    }
    Ok(fresh)
}
/// In waves of operations that can run at the same time. Inputs are discovered
/// as operations ask for them.
///
/// The waves, the limit and the reported refusal do not depend on the number
/// of workers.
fn in_waves<O: Operations>(
    context: &Context<'_, '_, O>,
    limits: Limits,
    wanted: BTreeSet<Place>,
) -> Result<Fresh<O::Value>, Refusal<O::Error>> {
    let mut fresh = Fresh::new();
    let mut waiting = Waiting::default();
    let mut ready = wanted.clone();
    let mut examined = own(context, &wanted);
    let mut known = wanted;
    while !ready.is_empty() {
        // Reuse counts too, so a refusal does not depend on what was kept.
        if examined > limits.operations {
            return Err(Refusal::Limit);
        }
        let wave: Vec<Place> = std::mem::take(&mut ready).into_iter().collect();
        let found = attempt(context, limits, &fresh, &mut Earlier::new(), &wave)?;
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
                    let new: Vec<_> = inputs.iter().filter(|p| known.insert(**p)).collect();
                    examined += own(context, new);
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
/// many ticks it holds at, unless the context shares nothing. The first refusal
/// in place order is reported.
///
/// The wave is charged as a whole before any of it runs, so what a budget
/// allows depends neither on reuse nor on the number of workers. That takes
/// three phases: resolve every operation, ask what each costs, run them. Each
/// phase ends at its first refusal, and then no later one begins.
fn attempt<O: Operations>(
    context: &Context<'_, '_, O>,
    limits: Limits,
    fresh: &Fresh<O::Value>,
    earlier: &mut Earlier<O::Value>,
    wave: &[Place],
) -> Result<Vec<Found<O::Value>>, Refusal<O::Error>> {
    let (meter, workers) = (context.meter, limits.workers);
    // Only this phase reads. If that is bounded, one after another, or work that
    // comes later in the order could use up what an earlier operation needs.
    let readers = if meter.bounds_reads() { 1 } else { workers };
    let steps = finish(
        meter,
        spread(readers, wave, |place| context.resolve(fresh, *place)),
    )?;
    let again = |step| match step {
        Step::Ready(ready) => match earlier.get(&context.share(&ready)) {
            Some(done) => Step::Done(Box::new(Done {
                provenance: ready.provenance,
                outcome: Outcome::SameCause,
                took: None,
                ..done.clone()
            })),
            None => Step::Ready(ready),
        },
        step => step,
    };
    let steps: Vec<_> = steps.into_iter().map(again).collect();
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
    let is_lost: Vec<bool> = wave.iter().map(|place| context.is_lost(*place)).collect();
    let logical = steps.iter().map(|step| match step {
        Step::Done(done) => done.work,
        Step::Needs(_) => Work::default(),
        Step::Ready(ready) => prepared[indices[&context.share(ready)]].work(),
    });
    let [logical, restoring] = apart(logical, &is_lost);
    let physical = prepared.iter().filter_map(|prepared| match prepared {
        Prepared::Done(_) => None,
        // Its uses were counted when they were looked at.
        Prepared::Run(work) => Some(Work { reads: 0, ..*work }),
    });
    meter.charge(logical, sum(physical))?;
    meter.restore(restoring)?;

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
                if context.schedule == Schedule::OneByOne {
                    earlier.insert(context.share(&ready), Done::clone(&done));
                }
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
    let logical = found.iter().map(|found| match found {
        Found::Done(done) => size(done),
        Found::Needs(_) => Work::default(),
    });
    let [logical, restoring] = apart(logical, &is_lost);
    meter.charge(logical, physical)?;
    meter.restore(restoring)?;
    Ok(found)
}
/// How many of these the call itself has to examine.
fn own<'a, O: Operations>(
    context: &Context<'_, '_, O>,
    places: impl IntoIterator<Item = &'a Place>,
) -> usize {
    let places = places.into_iter();
    places.filter(|place| !context.is_lost(**place)).count()
}
/// What the call pays for, and what only restores something lost.
fn apart(work: impl Iterator<Item = Work>, is_lost: &[bool]) -> [Work; 2] {
    let mut sums = [Work::default(); 2];
    for (work, is_lost) in work.zip(is_lost) {
        let sum = &mut sums[usize::from(*is_lost)];
        *sum = sum.plus(work);
    }
    sums
}
/// Conclude one phase of a wave.
fn finish<T, E>(meter: &Meter, phase: Result<Vec<T>, Refusal<E>>) -> Result<Vec<T>, Refusal<E>> {
    meter.check()?;
    phase
}
fn sum(work: impl Iterator<Item = Work>) -> Work {
    work.fold(Work::default(), Work::plus)
}
/// Map independent items in order, on several threads if that was allowed, up to
/// the first error in that order.
///
/// One worker calls nothing after an error. Several begin nothing that comes
/// later in the order than an error they know of, and everything before it is
/// still done. So all numbers of workers report the same error.
fn spread<T: Sync, R: Send, E: Send>(
    workers: usize,
    items: &[T],
    work: impl Fn(&T) -> Result<R, E> + Sync,
) -> Result<Vec<R>, E> {
    let workers = workers.clamp(1, items.len().max(1));
    if workers == 1 {
        return items.iter().map(work).collect();
    }
    let size = items.len().div_ceil(workers);
    let end = End(AtomicUsize::new(items.len()));
    let (work, end) = (&work, &end);
    let run = move |first: usize, part: &[T]| {
        let mut done = Vec::with_capacity(part.len());
        for (at, item) in (first..).zip(part) {
            if end.is_before(at) {
                break;
            }
            let guard = Failing { end, at };
            done.push(work(item)?);
            std::mem::forget(guard);
        }
        Ok(done)
    };
    thread::scope(|scope| {
        let parts = items.chunks(size).enumerate();
        let running: Vec<_> = parts
            .map(|(index, part)| scope.spawn(move || run(index * size, part)))
            .collect();
        // Join all of them, so that a panic is never lost behind an error.
        let parts: Vec<_> = running
            .into_iter()
            .map(|part| part.join().unwrap_or_else(|panic| resume_unwind(panic)))
            .collect();
        let mut all = Vec::with_capacity(items.len());
        for part in parts {
            all.extend(part?);
        }
        Ok(all)
    })
}
/// The first item known to have failed. Nothing after it needs to begin.
struct End(AtomicUsize);
impl End {
    fn is_before(&self, at: usize) -> bool {
        self.0.load(Relaxed) < at
    }
}
/// Reports an item that ends in an error or a panic.
struct Failing<'e> {
    end: &'e End,
    at: usize,
}
impl Drop for Failing<'_> {
    fn drop(&mut self) {
        self.end.0.fetch_min(self.at, Relaxed);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    const ITEMS: usize = 128;
    /// Which items began, and the outcome, if these fail with their number.
    fn begun(workers: usize, failing: &[usize]) -> (Vec<usize>, Result<Vec<usize>, usize>) {
        let begun = Mutex::new(vec![]);
        let items: Vec<usize> = (0..ITEMS).collect();
        let out = spread(workers, &items, |item| {
            begun.lock().unwrap().push(*item);
            match failing.contains(item) {
                true => Err(*item),
                false => Ok(item * 2),
            }
        });
        (begun.into_inner().unwrap(), out)
    }
    #[test]
    fn one_worker_begins_nothing_after_an_error() {
        for first in [0, 1, 64, ITEMS - 1] {
            let (begun, out) = begun(1, &[first, ITEMS - 1]);
            assert_eq!(out, Err(first));
            assert!(begun.into_iter().eq(0..=first));
        }
    }
    #[test]
    fn any_number_of_workers_reports_the_first_error_in_order() {
        for workers in [2, 3, 8, ITEMS, 2 * ITEMS] {
            for first in [0, 1, 40, 64, 100, ITEMS - 1] {
                let failing = [first, 90, 110, ITEMS - 1].map(|f| f.max(first));
                let (mut begun, out) = begun(workers, &failing);
                assert_eq!(out, Err(first), "{workers} workers");
                // Everything before it had to be done to know that.
                begun.sort_unstable();
                assert!(begun[..=first].iter().copied().eq(0..=first));
            }
            let (_, out) = begun(workers, &[]);
            assert!(out.unwrap().into_iter().eq((0..ITEMS).map(|i| 2 * i)));
        }
    }
    #[test]
    fn a_worker_stops_once_an_earlier_item_has_failed() {
        // The second worker waits in its first item until the first has failed.
        let end = std::sync::Barrier::new(2);
        let begun = Mutex::new(vec![]);
        let items: Vec<usize> = (0..ITEMS).collect();
        let out: Result<Vec<()>, usize> = spread(2, &items, |item| {
            begun.lock().unwrap().push(*item);
            match *item {
                0 => {
                    end.wait();
                    Err(0)
                }
                64 => {
                    end.wait();
                    // Reported when the closure returns, a moment later.
                    thread::sleep(std::time::Duration::from_millis(200));
                    Ok(())
                }
                _ => Ok(()),
            }
        });
        assert_eq!(out, Err(0));
        let mut begun = begun.into_inner().unwrap();
        begun.sort_unstable();
        assert_eq!(begun, [0, 64]);
    }
}
