//! Computing at more ticks than have room for their results.
//!
//! The call goes upwards in slices of ticks and holds one window of results, those that
//! the next slice can read. What it establishes at ticks whose results do not stay is
//! lost at once. What it only restores on the way never becomes part of the session,
//! unless there is room for it.
use super::Session;
use crate::{
    compute::{
        options::Limits,
        pass,
        step::Context,
        window::{Choice, Window},
        Operations, Place, Refusal, Trace, Work,
    },
    ordered2::{Lookups, Store},
    Id,
};
use std::collections::BTreeSet;

/// Whether a call that began again gets any further by that.
#[derive(Default)]
struct Progress {
    /// How many places were chosen, how many were looked at or established, and how far back
    /// anybody reads. None of these ever goes down.
    known: (u64, u64, u64),
    /// The highest tick that it came to since one of these went up.
    highest: Option<u64>,
}
impl Progress {
    /// It begins again because of what it needed at this tick. That is of use only if it
    /// knows more than the last time, or came further with the same.
    fn is_further(&mut self, known: (u64, u64, u64), widens: bool, tick: u64) -> bool {
        let is_more = widens || known != self.known || self.highest < Some(tick);
        (self.known, self.highest) = (known, Some(tick));
        is_more
    }
}
impl<O: Operations> Session<O> {
    /// Whether there are ticks whose results do not stay.
    pub(super) fn is_windowed(&self) -> bool {
        self.held_from() > 0
    }
    /// Establish all of these, in slices of at most so many ticks. If this is refused,
    /// what was established so far is there, so a trial has to take it back.
    pub(super) fn evaluate_in_window(
        &mut self,
        graph: &Lookups<'_>,
        wanted: BTreeSet<Place>,
        limits: Limits,
        most: u64,
    ) -> Result<Trace, Refusal<O::Error>> {
        // If a consumer panics, the window is lost and begins empty again.
        let mut window = std::mem::take(&mut self.window);
        window.payer = pass::Payer::of_window();
        let mut trace = Trace::default();
        let done = self
            .plan(graph, &mut window, wanted, true)
            .and_then(|()| self.go_up(graph, limits, most, &mut window, Some(&mut trace)));
        self.window = window;
        done.map(|()| trace)
    }
    /// Compute again what was let go of, for this window alone. Nothing of it becomes part of
    /// the session, and all of it counts as restoring.
    pub(super) fn restore_beside(
        &mut self,
        graph: &Lookups<'_>,
        wanted: BTreeSet<Place>,
        window: &mut Window<O::Value>,
    ) -> Result<(), Refusal<O::Error>> {
        let limits = Limits {
            operations: usize::MAX,
            ..self.options.limits()
        };
        window.payer = pass::Payer::of_window();
        self.plan(graph, window, wanted, true)?;
        self.go_up(graph, limits, u64::MAX, window, None)
    }
    /// Add places to what has to be established, with all that they are certain to read
    /// and that is not there. This runs nothing.
    fn plan(
        &mut self,
        graph: &Lookups<'_>,
        window: &mut Window<O::Value>,
        places: BTreeSet<Place>,
        are_paid: bool,
    ) -> Result<(), Refusal<O::Error>> {
        let graphs = self.graphs_in(graph);
        let context = self.context(&graphs);
        if are_paid {
            // The window can hold some of them since an earlier call that did not pay.
            let work = window.payer.want(&context, &window.fresh, &places);
            context.meter.charge(work, Work::default())?;
        }
        // What an earlier call has looked at need not be looked at again.
        let is_new =
            |place: &Place| !window.rest.contains(*place) && !window.fresh.contains_key(place);
        let places: Vec<Place> = places.into_iter().filter(is_new).collect();
        window.todo.extend(places);
        loop {
            let Some(aside) = graph.graph().store().aside() else {
                return self.look(&context, window, || false);
            };
            // Not the one that is open, which reads all of the call in one store.
            let open = Lookups::new(*graph.graph());
            let graphs = self.graphs_in(&open).beside(Some(&aside));
            self.look(&self.context(&graphs), window, || aside.is_full())?;
            if !aside.is_full() {
                return Ok(());
            }
        }
    }
    /// Look at what is left to look at, until there is no more room for the graphs.
    fn look(
        &self,
        context: &Context<'_, '_, O>,
        window: &mut Window<O::Value>,
        is_full: impl Fn() -> bool,
    ) -> Result<(), Refusal<O::Error>> {
        // From the highest tick down, so that most are looked at once.
        while !is_full() {
            let Some(place) = window.next() else { break };
            if !context.stale.contains(place) || window.fresh.contains_key(&place) {
                continue;
            }
            let is_paid = window.payer.pays(context, place);
            let foresees = window.choice;
            let [reads, possible] = match context.lacks(&window.fresh, place, foresees) {
                Ok(reads) => reads,
                Err(refusal) => {
                    window.todo.insert(place);
                    return Err(refusal);
                }
            };
            window.extra.remove(place);
            window.rest.insert(place);
            window.moved += 1;
            window.looked.insert(place);
            for read in reads {
                let is_news = is_paid && window.payer.take(context, read);
                if is_news || !window.rest.contains(read) {
                    window.todo.insert(read);
                }
            }
            window.more.extend(possible);
        }
        window.foresee(context.meter, |window| {
            while !is_full() {
                let Some(place) = window.more.pop_last() else {
                    break;
                };
                let is_there = window.fresh.contains_key(&place)
                    || window.rest.contains(place)
                    || window.extra.contains(place);
                if is_there || !context.stale.contains(place) {
                    continue;
                }
                let needs = context.lacks(&window.fresh, place, window.choice);
                let needs = match needs {
                    // It cannot be had without running what nobody has asked for.
                    Ok([certain, _]) if !certain.iter().all(|read| context.has_run(*read)) => {
                        continue;
                    }
                    Ok(needs) => needs,
                    Err(refusal) => {
                        window.more.insert(place);
                        return Err(refusal);
                    }
                };
                window.extra.insert(place);
                window.moved += 1;
                window.looked.insert(place);
                window.more.extend(needs.into_iter().flatten());
            }
            Ok(())
        })?;
        Ok(())
    }
    /// Without a trace nothing becomes part of the session.
    fn go_up(
        &mut self,
        graph: &Lookups<'_>,
        limits: Limits,
        most: u64,
        window: &mut Window<O::Value>,
        mut trace: Option<&mut Trace>,
    ) -> Result<(), Refusal<O::Error>> {
        let held_from = self.held_from();
        let size = most.min(self.ticks() - held_from).max(1);
        let mut reach = self.state.delays.longest;
        let mut progress = Progress::default();
        // What the call wants and what was there already.
        if let Some(trace) = trace.as_deref_mut() {
            self.take_in(graph, window, (0, 0), trace)?;
        }
        while window.rest.first_tick().is_some() {
            // The graphs of the ticks, read as the call goes.
            let aside = graph.graph().store().aside();
            let is_full = || aside.as_ref().is_some_and(Store::is_full);
            let open = Lookups::new(*graph.graph());
            while !is_full() {
                let Some(needed) = window.rest.first_tick() else {
                    break;
                };
                let first = window
                    .extra
                    .first_tick()
                    .map_or(needed, |tick| needed.min(tick));
                if first >= window.ceiling {
                    window.ceiling = u64::MAX;
                }
                let end = first.saturating_add(size).min(window.ceiling);
                // Nobody asks for anything before that any more.
                let from = first.saturating_sub(reach).min(held_from);
                let mut widens = false;
                let behind = {
                    let graphs = self.graphs_in(&open).beside(aside.as_ref());
                    let context = self.context(&graphs);
                    let given_up = window.trim(&context, from);
                    let mut slice = window.rest.within(first, end);
                    slice.retain(|place| {
                        !window.fresh.contains_key(place) && context.stale.contains(*place)
                    });
                    let behind = window.run(&context, limits, slice, first);
                    if let Ok(chosen) = behind.as_ref() {
                        widens = window.note_chosen(&context, chosen);
                    }
                    let behind = match behind {
                        Ok(behind) if behind.is_empty() => {
                            let ahead = window.look_ahead(&context, limits, (first, end));
                            ahead.map(|()| behind)
                        }
                        behind => behind,
                    };
                    (behind, given_up)
                };
                let (behind, given_up) = behind;
                // Asked for again, these need not run again.
                given_up.into_iter().for_each(|kept| self.remember(kept));
                let behind = behind?;
                if let Some(trace) = trace.as_deref_mut() {
                    self.take_in(graph, window, (first, end), trace)?;
                }
                let Some((lowest, _)) = behind.first().copied() else {
                    window.rest.cut(end);
                    continue;
                };
                // An operation chose something that nobody could foresee. Begin again from
                // there. Only the names of what this slice reads and of all that was chosen
                // so stay, and there is one window however often this happens.
                reach = reach.max(first.saturating_sub(lowest));
                window.ceiling = window.ceiling.min(first);
                let known = (window.chosen.count(), window.done(), reach);
                let is_further = progress.is_further(known, widens, first);
                let mut needs: BTreeSet<Place> = window.chosen.iter().collect();
                if widens {
                    // Of these only what is certain has been looked at.
                    window.again = std::mem::take(&mut window.rest);
                }
                let names = window.fresh.range(..(first, 0)).map(|(place, _)| *place);
                let (ahead, names): (Vec<_>, Vec<_>) =
                    names.partition(|place| window.ahead.contains(*place));
                needs.extend(names);
                if matches!(window.choice, Choice::Lost | Choice::All) {
                    window.more.extend(ahead);
                }
                let given_up = {
                    let graphs = self.graphs_in(graph);
                    window.trim(&self.context(&graphs), u64::MAX)
                };
                given_up.into_iter().for_each(|kept| self.remember(kept));
                self.plan(graph, window, needs, false)?;
                // All that it needs is to be established now. If something is not, or if it
                // has been here before, this would go on for ever.
                let is_planned = |place: &&Place| window.rest.contains(**place);
                let unplanned = behind.iter().find(|place| !is_planned(place));
                if let Some((tick, node)) = unplanned.or(behind.first().filter(|_| !is_further)) {
                    let (node, tick) = (*node, *tick);
                    return Err(Refusal::Stuck { node, tick });
                }
            }
        }
        Ok(())
    }
    /// Take what a slice has established into the session, as far as there is room.
    fn take_in(
        &mut self,
        graph: &Lookups<'_>,
        window: &mut Window<O::Value>,
        (first, end): (u64, u64),
        trace: &mut Trace,
    ) -> Result<(), Refusal<O::Error>> {
        let (held_from, last) = (self.held_from(), self.ticks().saturating_sub(1));
        let fresh = &window.fresh;
        let mut places: BTreeSet<Place> =
            fresh.range((first, 0)..(end, 0)).map(|(p, _)| *p).collect();
        places.extend(window.payer.late());
        let is_free = |place| self.state.lost.is_free(place);
        let is_kept = |place: &Place| {
            self.state.stale.contains(*place) && (is_free(*place) || window.payer.was_paid(*place))
        };
        places.retain(is_kept);
        // Whoever is no longer in doubt at the last tick is news at the next one if it
        // reads an earlier tick, and the next tick asks for the same again.
        let at_last: Vec<Id> = places.range((last, 0)..).map(|(_, id)| *id).collect();
        self.state.learn(graph.graph(), at_last.iter().copied())?;
        for id in at_last.into_iter().filter(|_| last > 0) {
            self.rows.learn(&self.ops, graph, id);
        }
        for place in places {
            let is_free = self.state.lost.is_free(place);
            let placed = window.placed(place).filter(|_| place.0 >= held_from);
            if let Some(done) = fresh.get(&place).filter(|_| placed.is_some() || !is_free) {
                trace.record(place, done);
            }
            match placed {
                Some(placed) => {
                    window.rest.remove(place);
                    self.establish_at(place, placed);
                }
                None if is_free => {}
                None => {
                    // Should somebody need it again, that only restores it.
                    window.rest.remove(place);
                    let done = fresh.get(&place);
                    let has_value = done.is_some_and(|d| d.kept.value().is_some());
                    if let Some((passed, done)) = window.passed.as_mut().zip(done) {
                        passed.insert(place, done.clone());
                    }
                    if let Some(done) = done.filter(|_| window.asked.contains(&place)) {
                        window.handed.insert(place, done.clone());
                    }
                    if let Some(old) = self.state.pass_by(place, has_value) {
                        self.remember(old);
                    }
                }
            }
        }
        Ok(())
    }
}
