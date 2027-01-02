//! Learning every graph again, after a result was found to be wrong.
//!
//! The graphs that an evolution learned can come from such a result, and nothing in them
//! says so. So all of them are derived anew from the evidence, and until the last one is,
//! the evolution stays as it was: readable, and not to be changed. See
//! `docs/doubted-learning.md`, point L.
use super::{
    budget::{Measure, Resource, Work},
    editors::Editors,
    evidence::Correction,
    evolution::Evolution,
    log::{Before, Note},
    session::Session,
    state::State,
    unwind::concluded,
    Absent, Evolve, Operations, Place, Refusal, Trace,
};
use crate::{
    ordered2::{commit, Commit, Graph, Store},
    Error, Id, Pin,
};
use std::{fmt, mem, sync::Arc};

type Outcome<T, O> = Result<T, Refusal<<O as Operations>::Error>>;

/// Whether the graphs that an evolution learned can be relied on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Trust {
    /// Nobody found a result to be wrong that they could come from. **That is no proof
    /// that they are right.**
    Unquestioned,
    /// One was found, here or in another session of the repository. The evolution can be
    /// read and saved. Every change is refused as [`Refusal::Doubtful`].
    Doubtful,
    /// The same, and so many of the graphs were learned again. None of them counts yet.
    Relearning {
        /// Ticks that were followed again.
        done: u64,
        /// All ticks.
        ticks: u64,
    },
}
/// A change to the evidence that learning again begins with.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Amend<V> {
    /// Replace the result, as [`Evolution::intervene`] does, or restore it with None.
    Replace(Option<V>),
    /// See [`Evolution::withdraw`].
    Withdraw,
    /// See [`Evolution::reinstate`].
    Reinstate,
}
/// What was supplied, or corrected.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
#[non_exhaustive]
pub enum Supply {
    /// An observation.
    Observation,
    /// A replacement of the result.
    Replacement,
}
/// Why evidence has no place in what was learned again.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum NoPlace {
    /// The graph of that tick, as it was learned again, does not have the occurrence.
    NoOccurrence,
}
impl fmt::Display for NoPlace {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::NoOccurrence => "the graph learned again does not have it there",
        })
    }
}
/// Evidence that has no place in what was learned again.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct Misplaced {
    /// The tick that it was given for.
    pub tick: u64,
    /// The occurrence.
    pub node: Id,
    /// What was given. An observation is listed also if it was withdrawn.
    pub supply: Supply,
    /// Why it has no place.
    pub reason: NoPlace,
}
impl fmt::Display for Misplaced {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let supply = match self.supply {
            Supply::Observation => "observation",
            Supply::Replacement => "replacement",
        };
        let Self { tick, node, .. } = self;
        write!(f, "the {supply} of {node} at tick {tick}: {}", self.reason)
    }
}
/// How far [`Evolution::learn_again`] got.
#[derive(Debug, Default)]
#[non_exhaustive]
#[must_use = "it may have to go on"]
pub struct Relearned {
    /// Ticks that were followed again, by all calls so far.
    pub done: u64,
    /// All ticks. If as many are done and nothing is misplaced, the next
    /// [save](super::Sessions::save_evolution) completes it.
    pub ticks: u64,
    /// Everything found so far that has no place in the graph learned again. **While there
    /// is any, this cannot complete.** Begin again with corrections, or
    /// [begin a corrected evolution](super::Sessions::begin_corrected) without it.
    pub misplaced: Vec<Misplaced>,
    /// What this call computed.
    pub trace: Trace,
}
impl Relearned {
    /// Whether a save completes it.
    pub fn is_complete(&self) -> bool {
        self.done == self.ticks && self.misplaced.is_empty()
    }
}
/// The evolution as it is learned again, beside the one that it will replace.
pub(super) struct Again<O: Operations> {
    /// Everything but evidence and notes, which belong to both.
    state: State<O::Value>,
    editors: Editors,
    base: Pin,
    /// How often the evolution had been questioned when this began.
    questioned: u64,
    done: u64,
    misplaced: Vec<Misplaced>,
    learned: Vec<Commit>,
    corrections: Vec<(Place, Correction<O::Value>)>,
    /// What takes the corrections back, while they are applied.
    undo: Vec<(Place, Correction<O::Value>)>,
    /// The notes before the ones that complete it, while a save is under way.
    notes: Option<Before>,
}
impl<O: Evolve> Evolution<O> {
    /// Whether the graphs here can be relied on. A call can find out about a refutation and
    /// still succeed, so ask this after a call and not only before.
    pub fn trust(&self) -> Trust {
        match &self.again {
            Some(again) => Trust::Relearning {
                done: if self.is_outdated(again) {
                    0
                } else {
                    again.done
                },
                ticks: self.session().ticks(),
            },
            None if self.session().will_be_doubtful() => Trust::Doubtful,
            None => Trust::Unquestioned,
        }
    }
    /// Prepare to learn every graph again from the evidence, on the commit that this began
    /// with or on another one. [`Evolution::learn_again`] does the work. What was learned
    /// again before counts for nothing, and the evolution stays as it is.
    ///
    /// The corrections apply before anything is learned. One can be for an occurrence
    /// that only the wrong graphs had. One for an occurrence that these do not have is
    /// refused as [`Absent::Occurrence`]. Correct it after the save that completes this. A withdrawal needs a recorded observation, or it is
    /// refused as [`Absent::Observation`](super::Absent::Observation).
    ///
    /// Refused as [`Error::Unsupported`] unless the evolution is
    /// [doubtful](Trust::Doubtful), and in a probe.
    pub fn begin_again(
        &mut self,
        store: &Store<'_>,
        base: Option<Pin>,
        corrections: impl IntoIterator<Item = (u64, Id, Amend<O::Value>)>,
    ) -> Outcome<(), O> {
        let session = self.session_mut();
        session.notice();
        if !session.is_doubtful() || session.state().is_probe() {
            return Err(Error::Unsupported.into());
        }
        session.restart();
        let mut all = vec![];
        for (tick, node, amend) in corrections {
            let place = (tick, node);
            session.can_correct(place, !matches!(amend, Amend::Replace(_)))?;
            let graph = Graph::named(store, session.pin(tick)?)?;
            if graph.occurrence(node)?.is_none() {
                return Err(Absent::Occurrence { node, tick }.into());
            }
            let correction = match amend {
                Amend::Replace(value) => Correction::Replace(value.map(Arc::new)),
                Amend::Withdraw => Correction::Withdraw(true),
                Amend::Reinstate => Correction::Withdraw(false),
            };
            all.push((place, correction));
        }
        let base = base.unwrap_or_else(|| session.based_on());
        self.begin_from(store, base, all)
    }
    fn begin_from(
        &mut self,
        store: &Store<'_>,
        base: Pin,
        corrections: Vec<(Place, Correction<O::Value>)>,
    ) -> Outcome<(), O> {
        let is_known = self.knows(&base);
        let session = self.session_mut();
        let graph = Graph::given(store, base, is_known)?;
        let editors = Editors::of(session.operations(), &graph)?;
        let state = match session.anew(&graph) {
            Ok(state) => state,
            // Every use is looked at once, so what that takes is known.
            Err(Refusal::Budget(Measure::Physical, Resource::Reads)) => {
                let (_, reads) = graph.counts()?;
                return Err(Refusal::NoProgress {
                    tick: None,
                    measure: Measure::Physical,
                    resource: Resource::Reads,
                    needs: Work {
                        reads,
                        ..Work::default()
                    },
                    allowed: session.options().budget.physical,
                });
            }
            Err(refusal) => return Err(refusal),
        };
        self.started_from([base]);
        self.again = Some(Box::new(Again {
            state,
            editors,
            base,
            questioned: self.session().questioned(),
            done: 0,
            misplaced: vec![],
            learned: vec![],
            corrections,
            undo: vec![],
            notes: None,
        }));
        Ok(())
    }
    /// Learn graphs again, from where the last call ended, as far as the
    /// [budget](super::Options::budget) of one call reaches. **None of it counts before a
    /// save completes it,** and it is forgotten if the program ends before that. That the
    /// evolution is doubtful is not.
    ///
    /// If not even one tick fits, this is refused as [`Refusal::NoProgress`], with what it
    /// needs at least. With that allowed it comes further, and can turn out to need more.
    /// It is never tried again by itself.
    ///
    /// The first call begins as [`Evolution::begin_again`] does without corrections. If
    /// another result was found to be wrong meanwhile, all begins once more, with the same
    /// corrections, and [`Relearned::done`] starts from nothing.
    /// Every operation that it needs runs again, and no saved result is looked up.
    ///
    /// **With [`held_ticks`](super::Options::held_ticks) set, a budget for logical work that
    /// ends a call within a tick can let more through than without that limit.** What the call
    /// had paid for in that tick stays then, and the next one does not pay for it again. This
    /// departs from the rule that no limit changes the logical work of a call. The charge of all
    /// calls together can differ too. The graphs are the same.
    pub fn learn_again(&mut self, store: &mut Store<'_>) -> Outcome<Relearned, O> {
        store.trim();
        self.session_mut().notice();
        match self.again.as_ref().filter(|again| self.is_outdated(again)) {
            // With what the caller asked for. Nothing that was learned is kept.
            Some(again) => {
                let (base, corrections) = (again.base, again.corrections.clone());
                self.session_mut().restart();
                self.begin_from(store, base, corrections)?;
            }
            None if self.again.is_none() => self.begin_again(store, None, [])?,
            None => {}
        }
        self.session_mut().restart();
        let mut trace = Trace::default();
        self.exchange();
        let run = |evolution: &mut Self| evolution.learn_ticks(store, &mut trace);
        concluded(self, run, |evolution, _| evolution.exchange())?;
        let ticks = self.session().ticks();
        let again = self.again.as_ref().ok_or(Error::Unsupported)?;
        Ok(Relearned {
            done: again.done,
            ticks,
            misplaced: again.misplaced.clone(),
            trace,
        })
    }
    /// Another refutation came since learning again began. It says nothing about when the
    /// results were made that this saw, so it begins once more.
    fn is_outdated(&self, again: &Again<O>) -> bool {
        again.questioned != self.session().questioned()
    }
    /// Whether everything was learned again, and the next save completes it.
    pub(super) fn is_ready(&self) -> bool {
        let ticks = self.session().ticks();
        let again = self.again.as_ref().filter(|again| !self.is_outdated(again));
        again.is_some_and(|again| again.done == ticks && again.misplaced.is_empty())
    }
    /// Whether everything was learned again, also if it does not count any more.
    #[cfg(feature = "sqlite")]
    pub(super) fn is_learned(&self) -> bool {
        let ticks = self.session().ticks();
        let again = self.again.as_ref();
        again.is_some_and(|again| again.done == ticks && again.misplaced.is_empty())
    }
    /// The caller was told that what was learned again does not count.
    #[cfg(feature = "sqlite")]
    pub(super) fn give_up_learned(&mut self) {
        if let Some(again) = &mut self.again {
            again.done = 0;
        }
    }
    fn learn_ticks(&mut self, store: &mut Store<'_>, trace: &mut Trace) -> Outcome<(), O> {
        let mut is_first = true;
        loop {
            let done = self.again.as_ref().map_or(u64::MAX, |again| again.done);
            if done >= self.session().ticks() {
                return Ok(());
            }
            match self.learn_tick(store, done, trace) {
                Ok(()) => {}
                // The next call goes on here.
                Err(Refusal::Limit | Refusal::Budget(..) | Refusal::Stopped) if !is_first => {
                    return Ok(());
                }
                Err(refusal) => return Err(self.no_progress(done, refusal)),
            }
            is_first = false;
        }
    }
    /// Not even this tick fitted. Say what it needs.
    fn no_progress(&self, tick: u64, refusal: Refusal<O::Error>) -> Refusal<O::Error> {
        let options = self.session().options();
        let (measure, resource) = match refusal {
            Refusal::Budget(measure, resource) => (measure, resource),
            Refusal::Limit => (Measure::Pass, Resource::Operations),
            refusal => return refusal,
        };
        let allowed = match measure {
            Measure::Logical => options.budget.logical,
            Measure::Physical => options.budget.physical,
            Measure::Restoring => options.restoring,
            Measure::Pass => Work {
                operations: options.operations as u64,
                ..Work::UNLIMITED
            },
        };
        Refusal::NoProgress {
            tick: Some(tick),
            measure,
            resource,
            needs: self.session().meter().lacked(),
            allowed,
        }
    }
    /// Follow one tick, on the graph that the one before it left. A refusal moves no tick and
    /// proposes nothing. With a limit on held ticks, results that the call established and paid
    /// for by then stay, since there is no trial around this that takes them back.
    fn learn_tick(
        &mut self,
        store: &mut Store<'_>,
        tick: u64,
        trace: &mut Trace,
    ) -> Outcome<(), O> {
        self.session().meter().proceed()?;
        let here = self.session().pin(tick)?;
        let graph = Graph::named(store, here)?;
        self.follow_editors(store, here)?;
        // What has no place is heard by nobody, so the graphs after it are those that
        // follow without it. So all of it is found.
        let mut misplaced = vec![];
        for (node, supply) in self.session().supplied(tick)? {
            if graph.occurrence(node)?.is_none() {
                misplaced.push(Misplaced {
                    tick,
                    node,
                    supply,
                    reason: NoPlace::NoOccurrence,
                });
            }
        }
        let edits = self.propose(&graph, tick, true, trace)?;
        if !edits.is_empty() {
            self.count(&graph, &edits)?;
            let commit = commit(store, &[here], &edits)?;
            let next = commit.pin();
            if !commit.was_there() {
                commit.clone().admit(store)?;
            }
            let after = Graph::named(store, next)?;
            self.session_mut().redirect_rest(tick + 1, &after)?;
            self.keep_learned(commit);
        }
        self.session_mut().drop_old();
        store.trim();
        if let Some(again) = &mut self.again {
            again.done = tick + 1;
            again.misplaced.extend(misplaced);
        }
        Ok(())
    }
    /// Exchange what is known here with what is learned again, and the other way round.
    fn exchange(&mut self) {
        let Some(mut again) = self.again.take() else {
            return;
        };
        self.session_mut().exchange(&mut again.state);
        mem::swap(self.editors_mut(), &mut again.editors);
        self.exchange_learned(&mut again.learned);
        let evidence = &mut self.session_mut().state_mut().evidence;
        match mem::take(&mut again.undo) {
            undo if undo.is_empty() => {
                for (place, correction) in &again.corrections {
                    again
                        .undo
                        .push((*place, evidence.correct(*place, correction.clone())));
                }
            }
            undo => {
                for (place, correction) in undo.into_iter().rev() {
                    evidence.correct(place, correction);
                }
            }
        }
        self.again = Some(again);
    }
    /// Before a save: if everything was learned again, let it stand here, with the entries
    /// that say so. Returns whether it does. Then [`Evolution::end_completing`] has to
    /// follow.
    pub(super) fn start_completing(&mut self) -> bool {
        if !self.is_ready() {
            return false;
        }
        let before = self.session().state().notes.before();
        let old = self.session().revision();
        self.exchange();
        let Some(again) = &mut self.again else {
            return false;
        };
        again.notes = Some(before);
        let (corrections, base) = (again.corrections.clone(), again.base);
        let session = self.session_mut();
        for (place, correction) in corrections {
            session.note(Note::Correct(place, correction), old);
        }
        let new = session.revision();
        let base = Box::new(base);
        session.note(Note::Rebase { base }, new);
        session.state_mut().notes.moved_all();
        session.completes(Some(old));
        true
    }
    /// The save under way has completed it, or changed nothing.
    pub(super) fn end_completing(&mut self, is_done: bool) {
        self.session_mut().completes(None);
        if is_done {
            self.again = None;
            self.session_mut().trust_again();
            return;
        }
        let notes = self.again.as_mut().and_then(|again| again.notes.take());
        if let Some(notes) = notes {
            self.session_mut().state_mut().notes.go_back(notes);
        }
        self.exchange();
    }
    /// Let what was learned again count, for an evolution that is in no repository. One
    /// that was saved in one is completed by its next save. Refused as
    /// [`Error::Unsupported`] if it was, or if not everything was learned again.
    pub fn complete(&mut self) -> Result<(), Error> {
        if self.session().state().sound.is_some() || !self.start_completing() {
            return Err(Error::Unsupported);
        }
        self.end_completing(true);
        Ok(())
    }
}
impl<O: Operations> Session<O> {
    /// Everything that an evolution was given for a tick.
    fn supplied(&self, tick: u64) -> Result<Vec<(Id, Supply)>, Error> {
        let evidence = &self.state().evidence;
        let observed = evidence.tick(tick)?;
        let observed = observed.ids().iter().map(|id| (*id, Supply::Observation));
        let replaced = evidence.replaced(tick).map(|id| (id, Supply::Replacement));
        Ok(observed.chain(replaced).collect())
    }
}
