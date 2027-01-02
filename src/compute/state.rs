//! What a session knows at one moment, and how to go back to it.
#[cfg(feature = "sqlite")]
use super::dirty::Written;
use super::Refusal;
use super::{
    budget::Work,
    dirty::Dirty,
    evidence::{Correction, Evidence},
    index::{Base, Side},
    log::{Note, Notes},
    lost::{Lost, Ran},
    meter::Meter,
    order::Order,
    reach::Difference,
    revisions::Revisions,
    stale::Stale,
    step::Fresh,
    timeline::{Kept, Placed, Timeline},
    topics::{Before, Declared, Topics, FOREVER},
    Place, Topic,
};
use crate::{ordered2::Graph, Error, Id, Pin};
use std::{
    collections::{BTreeMap, BTreeSet},
    ops::Range,
    sync::OnceLock,
};

/// Changes go through the methods, so that a trial can be taken back.
pub(super) struct State<V> {
    /// Answers for whatever the delays and topics here do not know yet. None if
    /// they know all occurrences.
    pub base: Option<Base>,
    pub revisions: Revisions,
    pub evidence: Evidence<V>,
    pub results: Timeline<V>,
    pub stale: Stale,
    /// Those of them that are in doubt only because this session was made again or had
    /// no room for them: nothing that it was told since has put them in doubt.
    /// Computing them restores what the one that never stopped still has, so no call
    /// pays for it.
    pub lost: Lost,
    /// Which results came from a checkpoint at opening, by its entry. If they are in doubt
    /// they are due, for example because they were released, and the value is there.
    #[cfg(feature = "sqlite")]
    pub due: Vec<(u64, Vec<Place>)>,
    /// While this is opened: where the file has rows, if it has one for all that held.
    #[cfg(feature = "sqlite")]
    pub rows: Option<Stale>,
    /// Whether something was released, or was in doubt when this was opened, which can come
    /// from that.
    has_released: bool,
    pub ran: Ran,
    /// What held instead of what is there now. Only while results from before a change are
    /// restored, see [`super::session::Session::change`].
    pub replaced: Fresh<V>,
    /// What the last call asked for although it does not stay. These places are lost.
    asked: BTreeMap<Place, Placed<V>>,
    /// Whatever came to be in doubt since somebody set this is at this tick or later.
    /// It may be too early, but never too late. A probe does not count.
    pub doubted_from: u64,
    /// Kept only for the next save.
    pub dirty: Dirty,
    /// A digest of the refutations in the repository when the results here were known
    /// to be sound. None if none of them came from there.
    #[cfg_attr(not(feature = "sqlite"), allow(dead_code))]
    pub sound: Option<Pin>,
    /// Whether results may be found by their cause outside the session. Not between
    /// a receipt that found a difference and the save that drops what is there.
    pub is_lent: bool,
    /// Whether any result here can come from the shared ones, and which those were. See
    /// [`super::memo::Lent::taken`].
    pub taken: OnceLock<i64>,
    pub delays: Delays,
    /// Kept only while changes may be followed less than all the way. See
    /// [`super::Session::skip_provenance`].
    pub order: Option<Order>,
    pub topics: Topics,
    pub notes: Notes<V>,
    /// What the call under way was told. It becomes a note if that succeeds.
    told: Option<Note<V>>,
    trial: Option<Trial<V>>,
    probe: Option<Steps<V>>,
}
/// The calls made since a probe began, which all are taken back in the end.
///
/// They stay apart because a call can add a tick. What came before it has to be
/// undone without that tick, since the last tick speaks for all later ones.
struct Steps<V> {
    /// Number of ticks when it began.
    ticks: u64,
    done: Vec<Step<V>>,
}
struct Step<V> {
    /// The tick that the call added.
    added: Option<u64>,
    trial: Trial<V>,
}
/// Whether a tick is the last of so many, or beyond it.
fn is_last(tick: u64, ticks: u64) -> bool {
    tick.saturating_add(1) >= ticks
}
/// Uses that read an earlier tick.
///
/// # What can be in doubt under a result that holds
///
/// A result **holds** at a place if it is what a session that never stopped has
/// there. One that holds at the last tick goes on into ticks to come until
/// something puts it in doubt. It reads others at its own tick and, with a delay,
/// at earlier ones. Those can be in doubt in these cases:
///
/// 1. **At any tick before the last:** after a release, and after opening a session
///    of which results were lost. The past does not change by itself, so the result
///    above still holds.
/// 2. **At the last tick, if nothing reads an earlier tick on the way from what is
///    in doubt to its own sources:** after losing results. It says at the next tick
///    what it says now, unless evidence or the graph changes, and that is followed.
/// 3. **At the last tick, if something does:** only if what is in doubt is lost. It
///    changes by itself with the next tick, and the result above it with it.
///
/// Who relies on this:
///
/// - **A new tick** starts from every occurrence that can change by itself. If one is
///   in doubt, everything above it is too, so only [`Delays::settled`] are news. One
///   that is lost is among them. That puts all in doubt which rests on one, and so
///   ends case 3. An evolution does the same for its ticks.
/// - **A correction, another commit from a tick on, a probe and going back** follow
///   the uses of the graph through whatever is in doubt already, to the end. They
///   rely on nothing here. An evolution leaves out what the same call put in doubt,
///   with everything above it. A probe that adds a tick leaves case 3 as it was.
/// - **Stopping early** where values stay the same needs that nothing is in doubt.
/// - **Establishing** a result establishes what it reads first. Only what was released
///   and is read by nothing but what is lost stays in doubt, which is the first case.
///   So this never makes a new case, and once nothing is in doubt there is none.
/// - **A save** writes down whether anything that holds has no row, and dropping a row
///   later for room does too. Opening compares the rows with their count. If all are
///   there, what has none was in doubt. If not, everything that has none is lost.
/// - **An audit** compares rows, digests and counts. It does not know the uses, so it
///   says nothing about this.
#[derive(Default)]
pub(super) struct Delays {
    /// Occurrences with such a use at the next tick, which can always reach
    /// them.
    pub readers: BTreeSet<Id>,
    /// Those of them whose result at the last tick is not in doubt. Only these
    /// are news at the next tick: the others are in doubt there as they were.
    pub settled: BTreeSet<Id>,
    /// At least the longest delay of any use at any tick.
    pub longest: u64,
}
impl Delays {
    /// Returns whether it was there before.
    fn set(&mut self, id: Id, is_reader: bool) -> bool {
        match is_reader {
            true => !self.readers.insert(id),
            false => self.readers.remove(&id),
        }
    }
}
/// Everything needed to undo changes, so its size follows what changed and
/// not what the session holds.
///
/// Each part of the state has its own list, because undoing one never looks at
/// another. A first tick notes several changes per operation, so entries are
/// small.
struct Trial<V> {
    /// The longest delay when it began, and each reader that came or went.
    longest: u64,
    delayed: Vec<(Id, bool)>,
    /// What held at a place. Most often that was nothing.
    results: Vec<(Place, Option<Box<Placed<V>>>)>,
    /// Places, and whether they were stale.
    marks: Vec<(Place, bool)>,
    /// Places that were lost before the first change here made them something else, and
    /// those that were not.
    was_lost: Stale,
    was_not_lost: Stale,
    /// Those of the lost ones that were owed.
    was_owed: Stale,
    /// How many occurrences were put in doubt at once, where nothing was before.
    whole: Option<u64>,
    revisions: Vec<Redirected>,
    evidence: Vec<(Place, Correction<V>)>,
    topics: Vec<Before>,
    order: Vec<Reordered>,
}
/// How the order was before.
enum Reordered {
    Height(Id, Option<u64>),
    Heard(Id, bool),
    All(Order),
}
/// Which commits ticks ran on before.
enum Redirected {
    One(u64, Pin),
    All(Revisions),
}
impl<V> Trial<V> {
    fn new(longest: u64) -> Self {
        Self {
            longest,
            delayed: vec![],
            results: vec![],
            marks: vec![],
            was_lost: Stale::default(),
            was_not_lost: Stale::default(),
            was_owed: Stale::default(),
            whole: None,
            revisions: vec![],
            evidence: vec![],
            topics: vec![],
            order: vec![],
        }
    }
    /// Whether a place is lost or owed changes now. None if it was not lost.
    fn note_lost(&mut self, place: Place, was_owed: Option<bool>) {
        if self.was_lost.contains(place) || self.was_not_lost.contains(place) {
            return;
        }
        // As ranges, since a change far back reaches long runs of ticks. None of them
        // speaks for ticks to come.
        let places = match was_owed {
            Some(_) => &mut self.was_lost,
            None => &mut self.was_not_lost,
        };
        places.mark([place], u64::MAX);
        if was_owed == Some(true) {
            self.was_owed.mark([place], u64::MAX);
        }
    }
    fn changes(&self) -> usize {
        self.results.len()
            + self.delayed.len()
            + self.marks.len()
            + self.whole.unwrap_or(0) as usize
            + self.revisions.len()
            + self.evidence.len()
            + self.topics.len()
            + self.order.len()
    }
}
impl<V> State<V> {
    pub fn new(revision: Pin, limit: Work) -> Self {
        Self {
            base: None,
            revisions: Revisions::fixed(revision, 0),
            evidence: Evidence::default(),
            results: Timeline::default(),
            stale: Stale::default(),
            lost: Lost::default(),
            #[cfg(feature = "sqlite")]
            due: vec![],
            #[cfg(feature = "sqlite")]
            rows: None,
            has_released: false,
            ran: Ran::default(),
            replaced: Fresh::new(),
            asked: BTreeMap::new(),
            doubted_from: 0,
            dirty: Dirty::default(),
            sound: None,
            is_lent: true,
            taken: OnceLock::new(),
            delays: Delays::default(),
            order: None,
            topics: Topics::default(),
            notes: Notes::new(revision, limit),
            told: None,
            trial: None,
            probe: None,
        }
    }
    pub fn is_trial(&self) -> bool {
        self.trial.is_some()
    }
    /// Remember how to undo every change until the trial ends.
    pub fn begin(&mut self) {
        self.told = None;
        self.trial = Some(Trial::new(self.delays.longest));
    }
    /// Say what the call under way was told, for the log.
    pub fn tell(&mut self, note: Note<V>) {
        debug_assert!(self.trial.is_some());
        self.told = Some(note);
    }
    /// End the trial and keep its changes, at least until a probe ends. Only
    /// what is kept for good is noted, with the logical work it was allowed.
    pub fn accept(&mut self, added: Option<u64>, limit: Work) {
        let (trial, told) = (self.trial.take(), self.told.take());
        self.ran.accept();
        let Some(trial) = trial else { return };
        if let Some(probe) = &mut self.probe {
            probe.done.push(Step { added, trial });
            return;
        }
        for change in &trial.revisions {
            match change {
                Redirected::One(tick, old) if self.revisions.at(*tick) == Some(*old) => {}
                Redirected::One(tick, _) => self.notes.moved(*tick),
                Redirected::All(_) => self.notes.moved_all(),
            }
        }
        if let Some(note) = told {
            self.notes.add(note, self.revisions.tip(), limit);
        }
    }
    /// End the trial and take its changes back, the last one first. Returns
    /// how many there were.
    pub fn undo(&mut self) -> usize {
        self.told = None;
        self.ran.undo();
        let trial = self.trial.take();
        trial.map_or(0, |trial| self.take_back(trial, |_| ()))
    }
    /// Keep a way back from every call until the probe ends.
    pub fn begin_probe(&mut self) {
        self.ran.probe(true);
        self.probe = Some(Steps {
            ticks: self.evidence.ticks(),
            done: vec![],
        });
    }
    pub fn is_probe(&self) -> bool {
        self.probe.is_some()
    }
    /// Take back every call since the probe began. Hands over the results that
    /// hold nowhere any more, and returns how many changes there were.
    pub fn end_probe(&mut self, mut dropped: impl FnMut(Kept<V>)) -> usize {
        let steps = self.probe.take().map_or(vec![], |probe| probe.done);
        let mut changes = 0;
        for Step { added, trial } in steps.into_iter().rev() {
            changes += self.take_back(trial, &mut dropped);
            if let Some(tick) = added {
                self.drop_tick(tick);
            }
        }
        self.ran.probe(false);
        changes
    }
    /// The result that is known to hold at a place.
    pub fn current(&self, place: Place) -> Option<&Kept<V>> {
        let is_current = place.0 < self.evidence.ticks() && !self.stale.contains(place);
        let held = self.results.at(place).filter(|_| is_current);
        held.or_else(|| self.asked(place).map(|placed| &placed.kept))
    }
    /// What the last call asked for, if there is no room for it.
    pub fn asked(&self, place: Place) -> Option<&Placed<V>> {
        // A change that reached it since has put it in doubt.
        self.asked.get(&place).filter(|_| self.is_lost(place))
    }
    /// Keep some results for whoever asked, until [`State::forget_asked`].
    pub fn hand_out(&mut self, asked: impl IntoIterator<Item = (Place, Placed<V>)>) {
        self.asked.extend(asked);
    }
    pub fn take_asked(&mut self) -> BTreeMap<Place, Placed<V>> {
        std::mem::take(&mut self.asked)
    }
    pub fn forget_asked(&mut self) {
        self.asked.clear();
    }
    /// Every place that the probe touched, with what was known to hold there
    /// before.
    pub fn before_probe(&self) -> BTreeMap<Place, Option<&Kept<V>>> {
        let Some(probe) = &self.probe else {
            return BTreeMap::new();
        };
        let (mut results, mut marks) = (BTreeMap::new(), BTreeMap::new());
        // The first note about a place says how it was.
        for Step { trial, .. } in &probe.done {
            for (place, old) in &trial.results {
                let old = old.as_ref().map(|old| &old.kept);
                results.entry(*place).or_insert(old);
            }
            for (place, was_stale) in &trial.marks {
                marks.entry(*place).or_insert(*was_stale);
            }
        }
        let places: BTreeSet<Place> = results.keys().chain(marks.keys()).copied().collect();
        let before = |place: Place| {
            let was_stale = marks.get(&place).copied();
            let was_stale = was_stale.unwrap_or_else(|| self.stale.contains(place));
            let old = results.get(&place).copied();
            let old = old.unwrap_or_else(|| self.results.at(place));
            old.filter(|_| place.0 < probe.ticks && !was_stale)
        };
        places.into_iter().map(|p| (p, before(p))).collect()
    }
    /// Whether a place was lost when the probe began.
    pub fn was_lost(&self, place: Place) -> bool {
        let steps = self.probe.iter().flat_map(|probe| &probe.done);
        let mut trials = steps.map(|step| &step.trial);
        // The first note about a place says how it was.
        trials
            .find_map(|trial| {
                let was_lost = trial.was_lost.contains(place);
                (was_lost || trial.was_not_lost.contains(place)).then_some(was_lost)
            })
            .unwrap_or_else(|| self.is_lost(place))
    }
    fn take_back(&mut self, trial: Trial<V>, mut dropped: impl FnMut(Kept<V>)) -> usize {
        let changes = trial.changes();
        self.delays.longest = trial.longest;
        for (id, was_reader) in trial.delayed.into_iter().rev() {
            self.delays.set(id, was_reader);
            self.sort_reader(id);
        }
        for (place, old) in trial.results.into_iter().rev() {
            // Nothing here is noted as changed. What was changed is noted already.
            let gone = self.put(place, old.map(|old| *old));
            gone.into_iter().for_each(&mut dropped);
        }
        for (place, was_stale) in trial.marks.into_iter().rev() {
            match was_stale {
                true => _ = self.mark_quietly(vec![place]),
                false => self.unmark_quietly(place),
            }
        }
        // Marking them again took them for news.
        let ticks = self.evidence.ticks();
        for place in trial.was_not_lost.places(ticks, &[]) {
            self.lost.remove(place, ticks);
        }
        for place in trial.was_lost.places(ticks, &[]) {
            self.lost
                .put_back(place, trial.was_owed.contains(place), ticks);
        }
        for (id, ..) in trial.was_lost.ranges() {
            self.sort_reader(id);
        }
        if trial.whole.is_some() {
            self.stale = Stale::default();
            self.delays.settled = self.delays.readers.clone();
        }
        for change in trial.revisions.into_iter().rev() {
            match change {
                Redirected::One(tick, pin) => self.revisions.set(tick, pin),
                Redirected::All(old) => self.revisions = old,
            }
        }
        for (place, old) in trial.evidence.into_iter().rev() {
            self.correct(place, old);
        }
        for before in trial.topics.into_iter().rev() {
            self.topics.restore(before);
        }
        for before in trial.order.into_iter().rev() {
            match before {
                Reordered::Height(id, height) => self.set_height(id, height),
                Reordered::Heard(id, is_heard) => self.set_heard(id, is_heard),
                Reordered::All(order) => {
                    self.order = Some(order);
                    self.dirty.everything();
                }
            }
        }
        changes
    }
    /// Take what these declare from the index, before anything here is asked or
    /// told about them. This only brings to memory what was so all along, so no
    /// trial takes it back.
    pub fn learn(
        &mut self,
        graph: &Graph<'_>,
        ids: impl IntoIterator<Item = Id>,
    ) -> Result<(), Error> {
        let Some(base) = &self.base else {
            return Ok(());
        };
        for (id, declared) in base.learn(graph, ids)? {
            self.know(id, &declared);
        }
        Ok(())
    }
    /// Learn who reads an earlier tick, before the next one starts from those
    /// whose result is not in doubt. While whoever was never asked about is in
    /// doubt, nobody is missing. Otherwise this costs all readers, once.
    pub fn learn_readers(&mut self, graph: &Graph<'_>) -> Result<(), Error> {
        // One that is lost has to be news, as it is to a session that never stopped.
        let is_sound = self.stale.listed_in().is_some() && self.lost.is_empty();
        let base = self.base.as_ref();
        match base.is_some_and(|base| base.has_strangers || !is_sound) {
            true => self.learn_every_reader(graph),
            false => Ok(()),
        }
    }
    /// The same whatever is in doubt.
    pub fn learn_every_reader(&mut self, graph: &Graph<'_>) -> Result<(), Error> {
        let base = self.base.as_ref().filter(|base| !base.has_readers);
        let Some(base) = base else {
            return Ok(());
        };
        let readers = base.readers(graph)?;
        self.learn(graph, readers)?;
        if let Some(base) = &mut self.base {
            base.has_readers = true;
        }
        Ok(())
    }
    /// Note what an occurrence declares in every commit so far.
    pub fn know(&mut self, id: Id, declared: &Declared) {
        self.lengthen(declared.delay);
        self.delays.set(id, declared.delay > 0);
        self.sort_reader(id);
        self.topics.set(id, &(0..FOREVER), declared);
        if let Some(base) = &mut self.base {
            base.know(id);
        }
    }
    /// Everyone who depends on what is under any of these.
    pub fn watchers<E>(
        &self,
        (graph, meter): (&Graph<'_>, &Meter),
        topics: &BTreeSet<Topic>,
        tick: u64,
    ) -> Result<BTreeSet<Id>, Refusal<E>> {
        let mut watchers = self.topics.watchers(topics, tick).or_ask(meter)?;
        if let Some(base) = &self.base {
            watchers.extend(base.related(graph, topics, Side::Watched)?);
        }
        Ok(watchers)
    }
    /// Whether an occurrence reads an earlier tick at the next one.
    pub fn set_delayed(&mut self, id: Id, is_reader: bool) {
        let was_reader = self.delays.set(id, is_reader);
        self.sort_reader(id);
        if let Some(trial) = self.trial.as_mut().filter(|_| was_reader != is_reader) {
            trial.delayed.push((id, was_reader));
        }
    }
    /// Note again whether an occurrence reads an earlier tick and is not in
    /// doubt at the last one, after either may have changed.
    pub fn sort_reader(&mut self, id: Id) {
        // To one that never stopped it is news, if it was only lost here.
        let is_settled = !self.stale.is_at_last(id) || self.lost.is_at_last(id);
        match self.delays.readers.contains(&id) && is_settled {
            true => _ = self.delays.settled.insert(id),
            false => _ = self.delays.settled.remove(&id),
        }
    }
    /// Uses can read this far back.
    pub fn lengthen(&mut self, delay: u64) {
        #[cfg(test)]
        if super::session::known::MISSES_DELAYS.get() && self.stale.is_since_later() {
            return;
        }
        self.delays.longest = self.delays.longest.max(delay);
    }
    /// Note the longest delay in the row of an occurrence.
    pub fn note_delay(&mut self, id: Id, delay: u64) {
        self.lengthen(delay);
        self.set_delayed(id, delay > 0);
    }
    /// See [`Timeline::set`].
    pub fn set_result(&mut self, place: Place, new: Option<Placed<V>>) -> Option<Kept<V>> {
        self.touch(place);
        self.put(place, new)
    }
    fn put(&mut self, place: Place, new: Option<Placed<V>>) -> Option<Kept<V>> {
        if let Some(trial) = &mut self.trial {
            let old = self.results.placed(place).map(Box::new);
            trial.results.push((place, old));
        }
        self.results.set(place, self.evidence.ticks(), new)
    }
    /// Whatever a saved row says of a place no longer counts.
    fn touch(&mut self, (tick, node): Place) {
        let ticks = self.evidence.ticks();
        self.dirty.note(node, tick, tick.saturating_add(1), ticks);
    }
    /// Mark places as stale and return those that were not marked before.
    pub fn mark(&mut self, places: impl IntoIterator<Item = Place>) -> Vec<Place> {
        let places: Vec<Place> = places.into_iter().collect();
        for place in &places {
            // Also those that are marked already, in case a row speaks for one.
            self.touch(*place);
        }
        self.mark_quietly(places)
    }
    fn mark_quietly(&mut self, places: Vec<Place>) -> Vec<Place> {
        let ticks = self.evidence.ticks();
        let first = places.iter().map(|(tick, _)| *tick).min();
        self.shake(first.unwrap_or(u64::MAX));
        let fresh = self.stale.mark(places.iter().copied(), ticks);
        // What a change reaches is in doubt for that reason from now on.
        places.into_iter().for_each(|place| self.find(place));
        if self.results.follows_starts() {
            // At the last tick, what held before it can stand where nothing was asked for.
            let held = fresh.iter().filter(|(tick, _)| !is_last(*tick, ticks));
            for place in held {
                if self.results.at(*place).and_then(Kept::value).is_some() {
                    self.ran.note(place.1, place.0, place.0 + 1);
                }
            }
        }
        // Only a mark at the last tick can change what is in doubt there.
        for (_, id) in fresh.iter().filter(|(tick, _)| is_last(*tick, ticks)) {
            self.sort_reader(*id);
        }
        if let Some(trial) = &mut self.trial {
            trial
                .marks
                .extend(fresh.iter().map(|place| (*place, false)));
        }
        fresh
    }
    fn shake(&mut self, tick: u64) {
        if self.probe.is_none() {
            self.doubted_from = self.doubted_from.min(tick);
        }
    }
    /// An occurrence that no graph had so far, before anything is said about it. See
    /// [`Stale::announce`].
    pub fn announce(&mut self, node: Id) {
        self.stale.announce(node);
        self.lost.announce(node);
    }
    /// See [`Stale::list_in`].
    pub fn list_in(&mut self, commit: Pin) {
        self.stale.list_in(commit);
        self.lost.list_in(commit);
    }
    /// Whether something is in doubt that was not only let go of. That is what is in doubt in
    /// a session without a limit.
    pub fn is_in_doubt(&self) -> bool {
        let ticks = self.evidence.ticks();
        let is_more = || self.stale.count(ticks) != self.lost.count(ticks);
        !self.stale.is_empty() && (!self.lost.owed().is_empty() || is_more())
    }
    pub fn is_lost(&self, place: Place) -> bool {
        self.lost.contains(place)
    }
    /// Put in doubt again whatever has a result and is due, by what this says of a range of
    /// ticks. The result stays.
    #[cfg(feature = "sqlite")]
    pub fn owe_again(&mut self, due: impl Fn(Id, (u64, u64)) -> Vec<(u64, u64)>) {
        let ticks = self.evidence.ticks();
        let nodes: Vec<Id> = self.results.nodes().collect();
        for node in nodes {
            for (start, end, _) in self.results.spans(node, 0, ticks) {
                let known = self.stale.gaps(node, start, end).into_iter();
                let due: Vec<_> = known.flat_map(|known| due(node, known)).collect();
                for (start, end) in due {
                    self.doubt(node, start, end);
                }
            }
        }
    }
    /// Take results of checkpoints that are due as they are, if the checkpoint still counts
    /// and the call under way changed nothing before it. Returns whether there were any, and
    /// how many have to be paid.
    #[cfg(feature = "sqlite")]
    pub fn take_due(&mut self) -> (bool, u64) {
        let (mut any, mut owed) = (false, 0);
        for (entry, places) in self.due.clone() {
            let ticks = self.notes.standings().ticks_of(entry);
            if ticks.is_none_or(|ticks| self.has_changed(ticks)) {
                continue;
            }
            for place in places {
                if self.stale.contains(place) && self.results.at(place).is_some() {
                    let is_free = self.is_lost(place) && !self.lost.owed().contains(place);
                    owed += u64::from(!is_free);
                    self.unmark(place);
                    any = true;
                }
            }
        }
        (any, owed)
    }
    /// Whether the call or the probe under way changed anything before this tick.
    #[cfg(feature = "sqlite")]
    fn has_changed(&self, ticks: u64) -> bool {
        let probe = self.probe.iter().flat_map(|probe| &probe.done);
        let mut trials = self.trial.iter().chain(probe.map(|step| &step.trial));
        trials.any(|trial| {
            let is_moved = |change: &Redirected| match change {
                Redirected::One(tick, _) => *tick < ticks,
                Redirected::All(_) => true,
            };
            let mut evidence = trial.evidence.iter();
            trial.whole.is_some()
                || evidence.any(|((tick, _), _)| *tick < ticks)
                || trial.revisions.iter().any(is_moved)
        })
    }
    /// Everything that is in doubt now is in doubt because it was lost.
    pub fn lose(&mut self) {
        self.lose_these(self.stale.clone(), Stale::default());
    }
    /// The same for some of it. What is owed is part of that.
    pub fn lose_these(&mut self, places: Stale, owed: Stale) {
        debug_assert!(self.trial.is_none());
        self.shake(0);
        self.lost = Lost::of(places, owed);
        self.has_released |= self.is_in_doubt();
        let readers: Vec<Id> = self.delays.readers.iter().copied().collect();
        readers.into_iter().for_each(|id| self.sort_reader(id));
    }
    /// A saved row says that something held at these ticks, which are in doubt here and
    /// not the last ones. It is not in memory. That is no [gap](State::has_gap).
    #[cfg(feature = "sqlite")]
    pub fn leave_out(&mut self, node: Id, start: u64, end: u64) {
        debug_assert!(self.trial.is_none() && end < self.evidence.ticks());
        let ticks = self.evidence.ticks();
        self.lost.drop_range(node, start, end, ticks);
    }
    /// Results that hold have to be established once more, as if there had been no room for
    /// them. That is free.
    pub fn look_again(&mut self, places: &BTreeSet<Place>) {
        let ticks = self.evidence.ticks();
        for place in self.mark(places.iter().copied()) {
            self.lost.drop_range(place.1, place.0, place.0 + 1, ticks);
            if is_last(place.0, ticks) {
                self.sort_reader(place.1);
            }
            if let Some(trial) = &mut self.trial {
                trial.note_lost(place, None);
            }
        }
    }
    /// Whether something that is not in doubt can rest on what was released, or was so when
    /// this was opened.
    pub fn may_lack_released(&self) -> bool {
        self.has_released && self.is_in_doubt()
    }
    /// A place is not lost any more.
    fn find(&mut self, place: Place) {
        let ticks = self.evidence.ticks();
        let Some(was_owed) = self.lost.remove(place, ticks) else {
            return;
        };
        if is_last(place.0, ticks) {
            self.sort_reader(place.1);
        }
        if let Some(trial) = &mut self.trial {
            trial.note_lost(place, Some(was_owed));
        }
    }
    /// The call has paid for a result for which there is no room. It is lost from now on and
    /// free, as if the call had held it and dropped it afterwards. Returns what no tick holds
    /// any more.
    pub fn pass_by(&mut self, place: Place, has_value: bool) -> Option<Kept<V>> {
        let ticks = self.evidence.ticks();
        debug_assert!(self.stale.contains(place) && !is_last(place.0, ticks));
        // A run that went on until now can still have held here.
        let held = self.results.origin(place).is_some();
        let old = held.then(|| self.set_result(place, None)).flatten();
        self.touch(place);
        let was_owed = self.lost.remove(place, ticks);
        self.lost.drop_range(place.1, place.0, place.0 + 1, ticks);
        if has_value {
            self.ran.pass(place);
        }
        if let Some(trial) = &mut self.trial {
            trial.note_lost(place, was_owed);
        }
        old
    }
    /// A result is there again. **If it was only lost and its row speaks for it, nothing has
    /// changed.** If it counted as changed and went again before a save, the save would
    /// drop the row. Returns the result that held here before, if there was one.
    pub fn establish(&mut self, place: Place, placed: Placed<V>) -> Option<Kept<V>> {
        if !self.lost.has_row(place) {
            self.touch(place);
        }
        self.unmark_quietly(place);
        self.put(place, Some(placed))
    }
    pub fn unmark(&mut self, place: Place) {
        self.touch(place);
        self.unmark_quietly(place);
    }
    fn unmark_quietly(&mut self, place: Place) {
        let ticks = self.evidence.ticks();
        let was_stale = self.stale.remove(place, ticks);
        self.find(place);
        if was_stale && is_last(place.0, ticks) {
            self.meet(place.1);
        }
        if let Some(trial) = self.trial.as_mut().filter(|_| was_stale) {
            trial.marks.push((place, true));
        }
    }
    /// Note what an occurrence declares in the commit of some ticks.
    pub fn set_topics(&mut self, id: Id, ticks: &Range<u64>, declared: &Declared) {
        let before = self.topics.set(id, ticks, declared);
        if let Some((trial, before)) = self.trial.as_mut().zip(before) {
            trial.topics.push(before);
        }
    }
    /// Change the height of an occurrence, if there is an order.
    pub fn set_height(&mut self, id: Id, height: Option<u64>) {
        let Some(order) = &mut self.order else { return };
        let old = order.set(id, height);
        if let Some(trial) = &mut self.trial {
            trial.order.push(Reordered::Height(id, old));
        }
    }
    /// Change whether an occurrence is heard, if there is an order.
    pub fn set_heard(&mut self, id: Id, is_heard: bool) {
        // Its provenance was not kept before.
        self.shake(0);
        let Some(order) = &mut self.order else { return };
        let was_heard = order.set_heard(id, is_heard);
        if was_heard != is_heard {
            // Only of what is heard is the provenance kept, and saved.
            self.dirty.note(id, 0, u64::MAX, self.evidence.ticks());
        }
        if let Some(trial) = &mut self.trial {
            trial.order.push(Reordered::Heard(id, was_heard));
        }
    }
    /// Give up the order.
    pub fn drop_order(&mut self) {
        self.shake(0);
        let old = self.order.take();
        if old.is_some() {
            self.dirty.everything();
        }
        if let Some((trial, old)) = self.trial.as_mut().zip(old) {
            trial.order.push(Reordered::All(old));
        }
    }
    pub fn set_revision(&mut self, tick: u64, pin: Pin) {
        let old = self.revisions.at(tick);
        if let Some((trial, old)) = self.trial.as_mut().zip(old) {
            trial.revisions.push(Redirected::One(tick, old));
        }
        self.revisions.set(tick, pin);
        self.ran.move_tick(tick);
        self.accept_moved();
    }
    /// Run this tick and all after it on another commit. There can be no trial
    /// and no result from there on, so everything stays in doubt.
    pub fn redirect_rest(&mut self, tick: u64, pin: Pin, difference: &Difference) {
        debug_assert!(self.trial.is_none());
        let ticks = self.evidence.ticks();
        self.shake(tick);
        // What is in doubt at the last tick goes on being so until there is another.
        for id in difference.removed.iter().filter(|_| tick < ticks) {
            self.stale.cut(*id, tick);
            self.dirty.note(*id, tick, u64::MAX, ticks);
            self.sort_reader(*id);
        }
        for id in &difference.changed {
            self.doubt(*id, tick, ticks);
        }
        self.revisions.set_from(tick, pin);
        self.ran.move_from(tick);
        self.accept_moved();
    }
    /// Outside of a trial nothing takes that back.
    fn accept_moved(&mut self) {
        if self.trial.is_none() {
            self.ran.accept();
        }
    }
    /// Run every tick so far, and the next one, on the same commit.
    pub fn fix_revision(&mut self, pin: Pin) {
        let new = Revisions::fixed(pin, self.evidence.ticks());
        let old = std::mem::replace(&mut self.revisions, new);
        if let Some(trial) = &mut self.trial {
            trial.revisions.push(Redirected::All(old));
        }
        self.ran.move_from(0);
        self.accept_moved();
    }
    /// Returns the correction that undoes this one.
    pub fn correct(&mut self, place: Place, correction: Correction<V>) -> Correction<V> {
        if matches!(correction, Correction::Replace(_)) {
            self.ran.supply(place);
        }
        let old = self.evidence.correct(place, correction);
        if let Some(trial) = &mut self.trial {
            trial.evidence.push((place, old.clone()));
        }
        old
    }
    /// Put an occurrence in doubt over a range of ticks, outside any trial.
    pub fn doubt(&mut self, node: Id, start: u64, end: u64) {
        let ticks = self.evidence.ticks();
        self.shake(start);
        self.stale.insert(node, start, end, ticks);
        self.dirty.note(node, start, end, ticks);
        self.sort_reader(node);
    }
    /// Something has a result at the last tick that is not in doubt. If nobody was
    /// asked about it, the next tick first has to find out who reads this one.
    fn meet(&mut self, node: Id) {
        self.sort_reader(node);
        let base = self.base.as_mut();
        if let Some(base) = base.filter(|base| !base.is_known(node)) {
            base.has_strangers = true;
        }
    }
    /// A save vouches for the results of an occurrence at these ticks, outside any
    /// trial.
    ///
    /// What it read can still be in doubt. See [`Delays`].
    #[cfg(feature = "sqlite")]
    pub fn settle_between(&mut self, node: Id, start: u64, end: u64) {
        debug_assert!(self.trial.is_none());
        self.stale.clear(node, start, end);
        if end >= self.evidence.ticks() {
            self.meet(node);
        }
    }
    /// Put every occurrence of a commit in doubt at every tick, before anything
    /// is known of any. This costs nothing for each of them.
    pub fn doubt_everything(&mut self, commit: Pin, count: u64) {
        debug_assert!(self.stale.is_empty());
        self.shake(0);
        self.stale = Stale::everywhere(commit, count);
        // No result at the last tick is known.
        self.delays.settled.clear();
        if let Some(trial) = &mut self.trial {
            trial.whole = Some(count);
        }
    }
    /// Forget the marks of an occurrence that is gone from every tick.
    pub fn forget_marks(&mut self, node: Id) {
        self.shake(0);
        self.stale.forget(node);
        self.lost.forget(node);
        self.dirty.note(node, 0, u64::MAX, self.evidence.ticks());
        self.sort_reader(node);
    }
    /// Give up results that only earlier ticks use, given what is lost everywhere.
    /// One that is lost is given up too: to a session that never stopped it is work to
    /// have it again, and no longer something that only has to be restored.
    pub fn release(&mut self, before: u64, whole: Vec<Id>) {
        self.asked.clear();
        self.has_released = true;
        self.shake(0);
        let ticks = self.evidence.ticks();
        self.give_up_rows(before);
        if before < ticks {
            self.lost.clear_before(before, &whole);
        } else if !self.lost.is_empty() {
            self.lost = Lost::default();
            let readers = Vec::from_iter(self.delays.readers.iter().copied());
            readers.into_iter().for_each(|id| self.sort_reader(id));
        }
        for (node, start, end) in self.results.release(before.min(ticks), ticks) {
            self.doubt(node, start, end);
        }
    }
    /// What is lost before a tick is given up, so a row must not bring it back. For what
    /// is held [`State::doubt`] says so.
    fn give_up_rows(&mut self, before: u64) {
        if self.lost.listed_in().is_some() {
            return self.dirty.everything();
        }
        let ticks = self.evidence.ticks();
        for (node, start, end) in self.lost.ranges().filter(|(_, start, _)| *start < before) {
            self.dirty.note(node, start, end.min(before), ticks);
        }
    }
    /// Drop results that hold only at ticks before the given one, which is not after the
    /// last. They are lost: whoever needs one restores it. What was in doubt for
    /// another reason stays so. A saved row still says what it said.
    pub fn drop_before(&mut self, before: u64) {
        debug_assert!(self.trial.is_none() && self.probe.is_none());
        let ticks = self.evidence.ticks();
        debug_assert!(before < ticks);
        self.lost.tidy();
        for ((node, start, end), has_value) in self.results.drop_ended(before) {
            for (from, to) in self.stale.gaps(node, start, end) {
                if has_value {
                    self.ran.note(node, from, to);
                }
                self.stale.insert(node, from, to, ticks);
                self.lost.drop_range(node, from, to, ticks);
            }
        }
    }
    /// Whether something lost has no row once this is saved, if the last save was the one
    /// of this number. **A gap is a place that is lost and that no row in the file
    /// speaks for.** It was dropped after it changed and before a save took it, or it had
    /// no row when this was opened. What was dropped later has its row, and comes back
    /// with that, however little is held here. What is held and has no room for a row is
    /// a gap too, and the save itself counts that.
    ///
    /// While there is no gap, whatever has no row was in doubt for whoever saved.
    /// Whoever leaves out rows that are there must not say so with [`State::lose`].
    #[cfg(feature = "sqlite")]
    pub fn has_gap(&self, turn: i64) -> bool {
        self.gapes(self.dirty.since(turn))
    }
    #[cfg(feature = "sqlite")]
    fn gapes(&self, changed: Option<Vec<(Id, u64, u64)>>) -> bool {
        // If it is not known what changed, every row is written anew.
        let is_unsaved = || {
            changed.is_none_or(|changed| {
                let mut changed = changed.into_iter();
                changed.any(|(node, start, end)| self.lost.meets(node, start, end))
            })
        };
        !self.lost.is_empty() && (self.lost.is_rowless() || is_unsaved())
    }
    /// A save is certain, and has taken what had changed by then.
    #[cfg(feature = "sqlite")]
    pub fn saved(&mut self, written: Written) {
        // What had changed says nothing if somebody else dropped the rows meanwhile.
        let changed = self.dirty.ranges().filter(|_| !written.is_anew);
        self.lost.saved(changed, self.evidence.ticks());
        debug_assert_eq!(self.lost.is_rowless(), written.has_gap);
        self.dirty.saved(written);
    }
    /// Give up every result, because one of them was found to be wrong. It can hold
    /// on through later ticks, and others can rest on it.
    pub fn give_up(&mut self) {
        debug_assert!(self.trial.is_none());
        self.release(u64::MAX, vec![]);
        self.dirty.everything();
    }
    /// Forget what was supplied at the newest tick, after everything that
    /// followed from it was undone.
    pub fn drop_tick(&mut self, tick: u64) {
        self.evidence.truncate(tick);
        self.revisions.truncate(tick);
    }
}

#[cfg(test)]
mod tests {
    use super::{
        super::{
            evidence::Tick,
            timeline::{Held, Origin},
        },
        *,
    };
    use std::sync::Arc;

    const TICKS: u64 = 5;
    const NODES: u64 = 4;
    fn placed(cause: u8, provenance: u8) -> Placed<u8> {
        let held = Held::Value {
            identity: crate::compute::timeline::Identity::known([cause; 32]),
            value: Arc::new(cause),
        };
        Placed {
            kept: Kept {
                cause: [cause; 32],
                held,
                seen: None,
            },
            provenance: [provenance; 32],
        }
    }
    type Seen = Vec<(Option<(u8, Origin)>, bool, Option<u8>, bool)>;
    fn seen(state: &State<u8>) -> (Seen, Vec<Option<Pin>>, BTreeSet<Id>, u64) {
        let places = (0..TICKS).flat_map(|t| (0..NODES).map(move |id| (t, id)));
        let at = |place| {
            let value = state.results.at(place).and_then(Kept::value).copied();
            let result = value.zip(state.results.origin(place));
            let replaced = state.evidence.replacement(place).map(|v| **v);
            let is_withdrawn = state.evidence.withdrawn.contains(&place);
            (result, state.stale.contains(place), replaced, is_withdrawn)
        };
        let revisions = (0..=TICKS).map(|t| state.revisions.at(t)).collect();
        let (readers, longest) = (state.delays.readers.clone(), state.delays.longest);
        (places.map(at).collect(), revisions, readers, longest)
    }
    #[test]
    fn undoing_any_changes_gives_back_the_state_before_them() {
        let mut state = State::new([0; 32], Work::UNLIMITED);
        (0..TICKS).for_each(|_| state.evidence.push(Tick::from_iter([])));
        state.revisions = Revisions::fixed([0; 32], TICKS);
        let mut x = 1u64;
        for _ in 0..400 {
            let before = seen(&state);
            state.begin();
            for _ in 0..30 {
                x = x
                    .wrapping_mul(6364136223846793005)
                    .wrapping_add(1442695040888963407);
                let place = ((x >> 40) % TICKS, (x >> 45) % NODES);
                let value = (x >> 50) as u8 % 5;
                match (x >> 58) % 8 {
                    0 => {
                        _ = state.set_result(
                            place,
                            (value > 0).then(|| placed(value, (x >> 61) as u8 % 3)),
                        )
                    }
                    1 => _ = state.mark([place]),
                    2 => state.unmark(place),
                    3 => state.set_revision(place.0, [value; 32]),
                    4 => {
                        state.set_delayed(place.1, value > 2);
                        state.lengthen(place.0);
                    }
                    5 => _ = state.correct(place, Correction::Withdraw(value > 2)),
                    6 => state.fix_revision([value; 32]),
                    _ => {
                        let value = (value > 0).then(|| Arc::new(value));
                        state.correct(place, Correction::Replace(value));
                    }
                }
            }
            match (x >> 33) & 1 {
                0 => state.accept(None, Work::UNLIMITED),
                _ => {
                    state.undo();
                    assert_eq!(seen(&state), before);
                }
            }
            let readers = state.delays.readers.iter().copied();
            let settled = readers.filter(|id| !state.stale.contains((TICKS - 1, *id)));
            assert!(settled.eq(state.delays.settled.iter().copied()));
        }
    }
}
