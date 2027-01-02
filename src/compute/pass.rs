//! Runs wanted operations and whatever they turn out to need.
use super::{
    budget::Work,
    meter::Meter,
    names::Names,
    options::Limits,
    step::{Context, Done, Fresh, Prepared, Step},
    timeline::Kept,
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

/// Which places the call itself needs. That is what is wanted and whatever those read,
/// but nothing behind a result that is lost and free: a session that never stopped still
/// has that one and does not look further. All the rest only restores something.
///
/// A place can be reached both ways, and first from what is lost. Then the call pays
/// for it as soon as it turns out to need it too.
#[derive(Default)]
pub(super) struct Payer {
    own: Option<Names>,
    /// What was computed only for something lost and is not in the window any more, in
    /// case the call turns out to need it. Only for a window.
    aside: BTreeMap<Place, Aside>,
    /// What the call has paid for that way. If it runs again, that only restores it.
    settled: Names,
    /// What the call turned out to need after it was established.
    late: Vec<Place>,
}
/// All of a result but the result.
struct Aside {
    /// With its size.
    work: Work,
    read: Vec<Place>,
}
impl Payer {
    /// For a window that moves over the ticks. The caller names what the call pays for.
    pub fn of_window() -> Self {
        Self {
            own: Some(Names::default()),
            ..Self::default()
        }
    }
    /// The call wants these. Returns the work of those that are there already because only
    /// something lost needed them so far.
    pub fn want<O: Operations>(
        &mut self,
        context: &Context<'_, '_, O>,
        fresh: &Fresh<O::Value>,
        places: &BTreeSet<Place>,
    ) -> Work {
        let places: Vec<Place> = places.iter().copied().collect();
        self.need(context, fresh, &places)
    }
    /// The call pays for this place, unless it is free or holds. Returns whether that is
    /// new.
    pub fn take<O: Operations>(&mut self, context: &Context<'_, '_, O>, place: Place) -> bool {
        let is_open = context.stale.contains(place) && !context.is_free(place);
        is_open && self.own.as_mut().is_some_and(|own| own.insert(place))
    }
    /// A result goes that only something lost has needed so far.
    pub fn put_aside<O: Operations>(
        &mut self,
        context: &Context<'_, '_, O>,
        place: Place,
        done: &mut Done<O::Value>,
    ) {
        let aside = Aside {
            work: done.work.plus(size(context, done)),
            read: std::mem::take(&mut done.read),
        };
        self.aside.insert(place, aside);
    }
    pub fn was_paid(&self, place: Place) -> bool {
        let own = self.own.as_ref();
        own.is_none_or(|own| own.contains(place))
    }
    /// What it turned out to pay for since this was asked, although it was there.
    pub fn late(&mut self) -> Vec<Place> {
        std::mem::take(&mut self.late)
    }
    fn new<O: Operations>(context: &Context<'_, '_, O>, wanted: &BTreeSet<Place>) -> Self {
        // Without anything lost it is every place.
        let own = context.has_lost().then(|| {
            let mut own = Names::default();
            let paid = wanted.iter().filter(|place| !context.is_free(**place));
            paid.for_each(|place| _ = own.insert(*place));
            own
        });
        Self {
            own,
            ..Self::default()
        }
    }
    /// What the call established itself and has no room for is free by now.
    pub fn pays<O: Operations>(&self, context: &Context<'_, '_, O>, place: Place) -> bool {
        let is_own = |own: &Names| {
            own.contains(place) && !self.settled.contains(place) && !context.is_free(place)
        };
        self.own.as_ref().is_none_or(is_own)
    }
    /// How many of those known the call itself has to examine. Reuse counts too, so a
    /// refusal does not depend on what was kept. What is only restored is bounded apart.
    fn examined(&self, known: &BTreeSet<Place>) -> usize {
        self.own
            .as_ref()
            .map_or(known.len(), |own| own.count() as usize)
    }
    /// A place that the call pays for reads these. Returns the work of those that were
    /// established before, when only something lost needed them.
    fn need<O: Operations>(
        &mut self,
        context: &Context<'_, '_, O>,
        fresh: &Fresh<O::Value>,
        read: &[Place],
    ) -> Work {
        let (Some(own), mut work) = (&mut self.own, Work::default()) else {
            return Work::default();
        };
        let mut todo = read.to_vec();
        while let Some(place) = todo.pop() {
            // What an earlier slice established holds by now, or is free.
            let is_open = context.stale.contains(place) && !context.is_free(place);
            if !is_open || !own.insert(place) {
                continue;
            }
            // One that is not established yet is paid for when it is.
            if let Some(done) = fresh.get(&place) {
                work = work.plus(done.work).plus(size(context, done));
                todo.extend(&done.read);
                self.late.push(place);
            } else if let Some(aside) = self.aside.remove(&place) {
                work = work.plus(aside.work);
                self.settled.insert(place);
                todo.extend(&aside.read);
                self.late.push(place);
            }
        }
        work
    }
}
/// What a pass established.
pub(super) struct Passed<V> {
    pub kept: Fresh<V>,
    /// Results that only something lost needed and that are not lost themselves. The
    /// session gave them up, so they stay in doubt, as in one that never stopped.
    pub given_up: Vec<Kept<V>>,
}
/// Establish every wanted result. Nothing is kept unless the whole pass succeeds.
pub(super) fn run<O: Operations>(
    context: &Context<'_, '_, O>,
    limits: Limits,
    wanted: BTreeSet<Place>,
) -> Result<Passed<O::Value>, Refusal<O::Error>> {
    let (mut payer, mut kept) = (Payer::new(context, &wanted), Fresh::new());
    let behind = slice(context, limits, wanted, &mut payer, &mut kept, 0)?;
    debug_assert!(behind.is_empty());
    let is_given_up = |place: &Place| !payer.pays(context, *place) && !context.is_free(*place);
    let given_up: Vec<Place> = kept.keys().copied().filter(is_given_up).collect();
    let given_up = given_up.iter().filter_map(|place| kept.remove(place));
    let given_up = given_up.map(|done| done.kept).collect();
    Ok(Passed { kept, given_up })
}
/// Establish these at ticks from the floor on, given what earlier slices have
/// established. Returns results before the floor that somebody needs first, and those that
/// must not run now. Then not
/// everything that was wanted is there. What is there was charged and stays, also if
/// this is refused.
pub(super) fn slice<O: Operations>(
    context: &Context<'_, '_, O>,
    limits: Limits,
    wanted: BTreeSet<Place>,
    payer: &mut Payer,
    fresh: &mut Fresh<O::Value>,
    floor: u64,
) -> Result<BTreeSet<Place>, Refusal<O::Error>> {
    match context.schedule {
        Schedule::Waves => in_waves(context, limits, wanted, payer, fresh, floor),
        Schedule::OneByOne => one_by_one(context, limits, wanted, payer, fresh, floor),
    }
}
/// Whether nobody may establish this now, because nobody has asked for it.
fn is_barred<O: Operations>(context: &Context<'_, '_, O>, place: Place) -> bool {
    context.is_ahead && !context.has_run(place)
}
/// One operation after another. If one lacks inputs, those come first, and
/// nothing else is looked at in between.
fn one_by_one<O: Operations>(
    context: &Context<'_, '_, O>,
    limits: Limits,
    wanted: BTreeSet<Place>,
    payer: &mut Payer,
    fresh: &mut Fresh<O::Value>,
    floor: u64,
) -> Result<BTreeSet<Place>, Refusal<O::Error>> {
    let mut earlier = Earlier::new();
    let mut known = wanted.clone();
    // The next one is last. Those that wait for an input stay below it.
    let mut next: Vec<Place> = wanted.into_iter().rev().collect();
    let mut waiting = BTreeSet::new();
    while let Some(place) = next.pop() {
        context
            .meter
            .pass(payer.examined(&known), limits.operations)?;
        if fresh.contains_key(&place) {
            continue;
        }
        for found in attempt(context, limits, fresh, &mut earlier, payer, &[place])? {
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
                    if payer.pays(context, place) {
                        let work = payer.need(context, fresh, &inputs);
                        context.meter.charge(work, Work::default())?;
                    }
                    let is_out = |input: &Place| input.0 < floor || is_barred(context, *input);
                    let behind = inputs.iter().copied().filter(is_out);
                    let behind: BTreeSet<Place> = behind.collect();
                    if !behind.is_empty() {
                        return Ok(behind);
                    }
                    known.extend(inputs.iter().copied());
                    next.push(place);
                    next.extend(inputs.iter().rev());
                }
            }
        }
    }
    context
        .meter
        .pass(payer.examined(&known), limits.operations)?;
    Ok(BTreeSet::new())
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
    payer: &mut Payer,
    fresh: &mut Fresh<O::Value>,
    floor: u64,
) -> Result<BTreeSet<Place>, Refusal<O::Error>> {
    let mut behind = BTreeSet::new();
    let mut waiting = Waiting::default();
    let mut ready = wanted.clone();
    let mut known = wanted;
    while !ready.is_empty() {
        context
            .meter
            .pass(payer.examined(&known), limits.operations)?;
        let wave: Vec<Place> = std::mem::take(&mut ready).into_iter().collect();
        let found = attempt(context, limits, fresh, &mut Earlier::new(), payer, &wave)?;
        let mut needed = vec![];
        for (place, found) in wave.iter().zip(found) {
            context.meter.proceed()?;
            match found {
                Found::Done(done) => {
                    fresh.insert(*place, done);
                    ready.extend(waiting.arrive(*place));
                }
                Found::Needs(inputs) => {
                    if payer.pays(context, *place) {
                        needed.extend(inputs.iter().copied());
                    }
                    // Some may have arrived earlier in this wave.
                    let mut inputs = inputs.into_vec();
                    inputs.retain(|input| !fresh.contains_key(input));
                    if inputs.is_empty() {
                        ready.insert(*place);
                    }
                    if inputs.iter().any(|input| is_barred(context, *input)) {
                        behind.extend(inputs);
                        continue;
                    }
                    waiting.wait(*place, &inputs);
                    // Whoever waits for one of these is asked again once it is there.
                    behind.extend(inputs.iter().filter(|input| input.0 < floor));
                    inputs.retain(|input| input.0 >= floor);
                    ready.extend(inputs.iter().filter(|input| !known.contains(input)));
                    known.extend(inputs);
                }
            }
        }
        // Only now is all of the wave there that somebody in it needs.
        let work = payer.need(context, fresh, &needed);
        context.meter.charge(work, Work::default())?;
    }
    context
        .meter
        .pass(payer.examined(&known), limits.operations)?;
    // If nothing is behind, whatever is still waiting is waiting for itself.
    match !behind.is_empty() || known.iter().all(|place| fresh.contains_key(place)) {
        true => Ok(behind),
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
    payer: &mut Payer,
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
                read: ready.read,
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
    // The call needs what its own places read, whoever needed that first.
    let mut needed = vec![];
    for (place, step) in wave.iter().zip(&steps) {
        if payer.pays(context, *place) {
            match step {
                Step::Done(done) => needed.extend(&done.read),
                Step::Ready(ready) => needed.extend(&ready.read),
                Step::Needs(_) => {}
            }
        }
    }
    let needed = payer.need(context, fresh, &needed);
    let is_own: Vec<bool> = wave
        .iter()
        .map(|place| payer.pays(context, *place))
        .collect();
    let logical = steps.iter().map(|step| match step {
        Step::Done(done) => done.work,
        Step::Needs(_) => Work::default(),
        Step::Ready(ready) => prepared[indices[&context.share(ready)]].work(),
    });
    let [restoring, logical] = apart(logical, &is_own);
    let logical = logical.plus(needed);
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
    let physical = sum(established.iter().map(|done| size(context, done)));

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
                done.read = ready.read;
                if std::mem::replace(&mut is_reported[index], true) {
                    done.outcome = Outcome::SameCause;
                    done.took = None;
                }
                Found::Done(done)
            }
        });
    }
    let logical = found.iter().map(|found| match found {
        Found::Done(done) => size(context, done),
        Found::Needs(_) => Work::default(),
    });
    let [restoring, logical] = apart(logical, &is_own);
    meter.charge(logical, physical)?;
    meter.restore(restoring)?;
    Ok(found)
}
/// What a result takes once it is there.
fn size<O: Operations>(context: &Context<'_, '_, O>, done: &Done<O::Value>) -> Work {
    Work {
        bytes: done.kept.value().map_or(0, |v| context.ops.size(v) as u64),
        ..Work::default()
    }
}
/// What only restores something lost, and what the call pays for.
fn apart(work: impl Iterator<Item = Work>, is_own: &[bool]) -> [Work; 2] {
    let mut sums = [Work::default(); 2];
    for (work, is_own) in work.zip(is_own) {
        let sum = &mut sums[usize::from(*is_own)];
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
