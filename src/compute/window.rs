//! The results that a call holds while it goes over more ticks than have room.
use super::{
    meter::Meter,
    names::Names,
    options::Limits,
    pass::{self, Payer},
    step::{Context, Fresh},
    timeline::{Kept, Placed},
    Operations, Place, Refusal, Schedule,
};
use std::{
    collections::BTreeSet,
    panic::{catch_unwind, AssertUnwindSafe},
};

/// Results of the ticks that the call can still read, and what it has to establish yet.
/// It moves upwards with the call.
pub(super) struct Window<V> {
    pub fresh: Fresh<V>,
    pub payer: Payer,
    /// What is to be established, from the lowest tick on.
    pub rest: Names,
    /// Those of them whose own needs nobody has looked at yet.
    pub todo: BTreeSet<Place>,
    /// Those that somebody has looked at before more was foreseen.
    pub again: Names,
    /// Lost results that an operation could choose, and what those need. They are taken in
    /// only so that the window need not begin again, and the call does without any that
    /// cannot be had.
    pub extra: Names,
    /// Those whose own needs nobody has looked at yet.
    pub more: BTreeSet<Place>,
    /// Those of them that are in the window.
    pub ahead: Names,
    /// How many results it has established and how many places it has looked at, again or
    /// for the first time, also if the call was refused then.
    pub moved: u64,
    /// What it has looked at, and what it has established.
    pub looked: Names,
    pub made: Names,
    /// What an operation chose although it was behind the window. **This stays as long as
    /// the window,** so one place makes it begin again only once.
    pub chosen: Names,
    pub choice: Choice,
    /// Whether a result in doubt could not be had beforehand. Then none is tried again.
    has_failed: bool,
    /// Whether the next call goes on where this one ends, if a limit on work ends it.
    pub is_stepped: bool,
    /// Where a slice begins that waits for something before it.
    pub ceiling: u64,
    /// What the call had no room for, if somebody still asks for it.
    pub passed: Option<Fresh<V>>,
    /// What the caller asked for by name, and those of them that the call had no room for. The
    /// window can begin again after it had one, and does not establish that twice.
    pub asked: BTreeSet<Place>,
    pub handed: Fresh<V>,
}
/// What a window does about results that an operation chooses by value.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Choice {
    /// Nobody has chosen a lost result behind the window yet.
    Unseen,
    /// Somebody did. From then on whatever lost result could be chosen is taken in
    /// beforehand, so that this happens once. A window that began again for each of them
    /// would go over all before it each time.
    Lost,
    /// The same for results in doubt, which nobody may ever ask for. Only after the call had
    /// repeated more than it had done for the first time, so this is less work than going on
    /// without it. What nobody chooses counts as restoring, and stays in doubt.
    All,
    /// One of the lost ones could not be had. The window begins again for each that is
    /// needed.
    AsNeeded,
}
impl<V> Default for Window<V> {
    fn default() -> Self {
        Self {
            fresh: Fresh::new(),
            payer: Payer::of_window(),
            rest: Names::default(),
            again: Names::default(),
            todo: BTreeSet::new(),
            moved: 0,
            looked: Names::default(),
            made: Names::default(),
            chosen: Names::default(),
            extra: Names::default(),
            more: BTreeSet::new(),
            ahead: Names::default(),
            choice: Choice::Unseen,
            has_failed: false,
            is_stepped: false,
            ceiling: u64::MAX,
            passed: None,
            asked: BTreeSet::new(),
            handed: Fresh::new(),
        }
    }
}
impl<V> Window<V> {
    /// Do something that only takes in results beforehand. If that is refused or panics, the
    /// call goes on without it. Somebody who needs the same runs into it by himself.
    pub fn foresee<T, E>(
        &mut self,
        meter: &Meter,
        run: impl FnOnce(&mut Self) -> Result<T, Refusal<E>>,
    ) -> Result<Option<T>, Refusal<E>> {
        match catch_unwind(AssertUnwindSafe(|| run(self))) {
            Ok(Ok(done)) => return Ok(Some(done)),
            Ok(Err(Refusal::Stopped)) => return Err(Refusal::Stopped),
            // The next call has the same to do and all of the limit for it.
            Ok(Err(refusal @ Refusal::Budget(..))) if self.is_stepped && self.moved > 0 => {
                return Err(refusal)
            }
            Ok(Err(_)) | Err(_) => {}
        }
        self.has_failed |= self.choice == Choice::All;
        self.choice = match self.choice {
            Choice::All => Choice::Unseen,
            _ => Choice::AsNeeded,
        };
        self.extra = Names::default();
        self.more.clear();
        meter.go_on();
        Ok(None)
    }
    /// What to look at next, from the highest tick down, so that most are looked at once.
    pub fn next(&mut self) -> Option<Place> {
        self.todo.pop_last().or_else(|| self.again.pop_first())
    }
    /// How much of its work was not done before.
    pub fn done(&self) -> u64 {
        self.looked.count() + self.made.count()
    }
    /// The result of a place if the call still has it.
    pub fn placed(&self, place: Place) -> Option<Placed<V>> {
        let done = self.fresh.get(&place).or_else(|| self.handed.get(&place))?;
        Some(Placed {
            kept: done.kept.clone(),
            provenance: done.provenance,
        })
    }
    /// A change reaches these, so what is here no longer holds.
    pub fn forget(&mut self, places: &[Place]) {
        for held in [&mut self.fresh, &mut self.handed] {
            if !held.is_empty() {
                places.iter().for_each(|place| _ = held.remove(place));
            }
        }
    }
    /// Establish these. Returns what they turned out to need from before a tick.
    pub fn run<O>(
        &mut self,
        context: &Context<'_, '_, O>,
        limits: Limits,
        slice: BTreeSet<Place>,
        first: u64,
    ) -> Result<BTreeSet<Place>, Refusal<O::Error>>
    where
        O: Operations<Value = V>,
    {
        let before = self.fresh.len();
        let (payer, fresh) = (&mut self.payer, &mut self.fresh);
        let behind = pass::slice(context, limits, slice, payer, fresh, first);
        self.moved += (self.fresh.len() - before) as u64;
        for (place, _) in self.fresh.range((first, 0)..) {
            self.made.insert(*place);
        }
        behind
    }
    /// Establish what a later slice could choose from these ticks. None of it is anything
    /// that the call pays for.
    pub fn look_ahead<O>(
        &mut self,
        context: &Context<'_, '_, O>,
        limits: Limits,
        (first, end): (u64, u64),
    ) -> Result<(), Refusal<O::Error>>
    where
        O: Operations<Value = V>,
    {
        let mut slice = self.extra.within(first, end);
        for place in &slice {
            self.ahead.insert(*place);
        }
        slice.retain(|place| !self.fresh.contains_key(place) && context.stale.contains(*place));
        let context = context.ahead();
        // One after another, whoever cannot be had ends the others too.
        let parts: Vec<BTreeSet<Place>> = match context.schedule {
            Schedule::Waves => vec![slice],
            Schedule::OneByOne => slice.into_iter().map(|place| [place].into()).collect(),
        };
        for part in parts.into_iter().filter(|part| !part.is_empty()) {
            let run = |window: &mut Self| window.run(&context, limits, part, first);
            if self.foresee(context.meter, run)?.is_none() {
                break;
            }
        }
        self.extra.cut(end);
        Ok(())
    }
    /// Operations chose these from before the window. Returns whether from now on more is
    /// taken in beforehand.
    pub fn note_chosen<O>(&mut self, context: &Context<'_, '_, O>, chosen: &BTreeSet<Place>) -> bool
    where
        O: Operations<Value = V>,
    {
        for place in chosen {
            self.chosen.insert(*place);
        }
        let are_free = chosen.iter().filter(|place| context.is_free(**place));
        let free = are_free.count();
        let repeats = self.moved > 2 * self.done();
        let before = self.choice;
        if free < chosen.len() && repeats && !self.has_failed {
            self.choice = Choice::All;
        } else if free > 0 && before == Choice::Unseen {
            self.choice = Choice::Lost;
        }
        self.choice != before
    }
    /// Let go of what is before a tick. Returns results that were only in doubt and that
    /// the call has not paid for.
    pub fn trim<O>(&mut self, context: &Context<'_, '_, O>, from: u64) -> Vec<Kept<V>>
    where
        O: Operations<Value = V>,
    {
        self.ahead.cut(from);
        let rest = self.fresh.split_off(&(from, 0));
        let old = std::mem::replace(&mut self.fresh, rest);
        let mut given_up = vec![];
        for (place, mut done) in old {
            // Whatever is paid for holds by now or is free.
            if context.stale.contains(place) && !context.is_free(place) {
                self.payer.put_aside(context, place, &mut done);
                given_up.push(done.kept);
            }
        }
        given_up
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::compute::{Budget, Options, Work};

    #[test]
    fn a_limit_that_only_foresight_meets_does_not_end_the_call() {
        let physical = Work {
            reads: 3,
            ..Work::UNLIMITED
        };
        let budget = Budget {
            physical,
            ..Budget::UNLIMITED
        };
        let mut meter = Meter::default();
        meter.set_limits(&Options {
            budget,
            ..Options::DEFAULT
        });
        let mut window = Window::<u64>::default();
        let foreseen = window.foresee(&meter, |_| meter.read::<()>(4));
        assert!(matches!(foreseen, Ok(None)));
        // What did not fit was not counted.
        assert!(meter.read::<()>(3).is_ok());
        assert!(meter.read::<()>(1).is_err());
    }
}
