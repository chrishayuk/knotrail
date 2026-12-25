//! A computation whose operations edit the graph they run on.
use super::{trace::Trace, Evaluation, Limits, Operations, Refusal, Session};
use crate::{
    ordered2::{commit, Commit, Edit, Graph, Occurrence, Store},
    snapshot::{Error, Id, Pin},
};
use std::collections::BTreeSet;

/// Operations that can propose edits to the graph.
pub trait Evolve: Operations {
    /// Whether [`Evolve::edits`] can return anything for this occurrence.
    /// Knotrail computes such operations at every tick, even on demand.
    fn is_editor(&self, node: &Occurrence<'_>) -> bool;
    /// What a result changes, from the next tick on. Like every other method
    /// this must be deterministic, and [`Operations::identity`] must cover
    /// everything it reads.
    ///
    /// All edits of one tick form one commit, in ascending order of the
    /// occurrences that proposed them. The consumer chooses the IDs of new
    /// occurrences and uses. An edit that does not apply refuses the call.
    fn edits(&self, node: &Occurrence<'_>, value: &Self::Value) -> Vec<Edit>;
}
/// What a call computed, and the graph it learned.
#[derive(Debug, Default)]
pub struct Evolved {
    /// Why each operation ran or did not.
    pub trace: Trace,
    /// Commits prepared by this call, oldest first and already in the store.
    /// Publish them to keep the learned graph itself.
    ///
    /// After a change to the past they no longer continue the branch that an
    /// earlier call built, so they need a branch of their own.
    pub commits: Vec<Commit>,
}
/// A session in which each tick runs on the graph that earlier ticks left.
///
/// Results at a tick can propose edits, and the next tick runs on the graph
/// with those edits applied. Edits never reach back, so earlier results stay
/// what they were. If the past itself changes, later graphs are derived again.
///
/// The learned graphs follow from the first commit and the evidence. The same
/// inputs always give the same commits.
pub struct Evolution<O: Evolve> {
    /// Always on demand, because results must wait for the graph they run on.
    session: Session<O>,
    evaluation: Evaluation,
    /// Editors in the graph that the next tick will run on.
    editors: BTreeSet<Id>,
}
type Outcome<T, O> = Result<T, Refusal<<O as Operations>::Error>>;
impl<O: Evolve> Evolution<O> {
    /// Start from a graph before its first tick. Nothing runs yet.
    pub fn new(ops: O, graph: &Graph<'_>, limits: Limits) -> Result<Self, Error> {
        Self::follow(Session::new(ops, graph, limits)?, graph)
    }
    fn follow(mut session: Session<O>, graph: &Graph<'_>) -> Result<Self, Error> {
        session.set_evaluation(Evaluation::OnDemand);
        Ok(Self {
            editors: editors(session.operations(), graph)?,
            session,
            evaluation: Evaluation::default(),
        })
    }
    /// Derive every learned graph again from saved evidence, on demand.
    #[cfg(feature = "sqlite")]
    pub(super) fn resume(
        session: Session<O>,
        store: &mut Store<'_>,
    ) -> Outcome<(Self, Evolved), O> {
        let base = Graph::open(store, session.pin(0)?)?;
        let mut evolution = Self::follow(session, &base)?;
        evolution.evaluation = Evaluation::OnDemand;
        let evolved = evolution.derive(store, 0, Later::Unknown)?;
        Ok((evolution, evolved))
    }
    /// Results, causes and the commit at each tick.
    pub fn session(&self) -> &Session<O> {
        &self.session
    }
    /// See [`Session::set_limits`].
    pub fn set_limits(&mut self, limits: Limits) {
        self.session.set_limits(limits);
    }
    /// Choose when results other than those of editors are computed.
    pub fn set_evaluation(&mut self, evaluation: Evaluation) {
        self.evaluation = evaluation;
    }
    /// Run the next tick and prepare the graph for the one after it.
    pub fn observe(
        &mut self,
        store: &mut Store<'_>,
        values: impl IntoIterator<Item = (Id, O::Value)>,
    ) -> Outcome<Evolved, O> {
        let tick = self.session.ticks();
        let (delays, editors) = (self.session.state().delays.clone(), self.editors.clone());
        self.session.observe(&self.tip(store)?, values)?;
        let outcome = self.advance(store, tick, Later::Unknown);
        if outcome.is_err() {
            self.session.retract(tick, delays);
            self.editors = editors;
        }
        outcome
    }
    /// Replace the result of an operation at one tick, or restore it with
    /// None, and derive again every graph that followed from it.
    pub fn intervene(
        &mut self,
        store: &mut Store<'_>,
        tick: u64,
        node: Id,
        value: Option<O::Value>,
    ) -> Outcome<Evolved, O> {
        self.rewrite(store, tick, Later::Recorded, |session, store| {
            let tip = Graph::open(store, session.revision())?;
            session.intervene(&tip, tick, node, value).map(|_| ())
        })
    }
    /// Start from another commit in the same store and learn again from the
    /// same evidence.
    pub fn rebase(&mut self, store: &mut Store<'_>, base: Pin) -> Outcome<Evolved, O> {
        self.rewrite(store, 0, Later::Unknown, |session, store| {
            session.redirect(0, &Graph::open(store, base)?)?;
            Ok(())
        })
    }
    /// Change something at a tick and follow the consequences. Either all of
    /// it succeeds or the evolution is as it was.
    fn rewrite(
        &mut self,
        store: &mut Store<'_>,
        tick: u64,
        later: Later,
        change: impl FnOnce(&mut Session<O>, &Store<'_>) -> Outcome<(), O>,
    ) -> Outcome<Evolved, O> {
        let (state, editors) = (self.session.state().clone(), self.editors.clone());
        let changed = change(&mut self.session, store);
        let outcome = changed.and_then(|()| {
            let from = Graph::open(store, self.session.pin(tick)?)?;
            self.editors = self::editors(self.session.operations(), &from)?;
            self.advance(store, tick, later)
        });
        if outcome.is_err() {
            self.session.restore(state);
            self.editors = editors;
        }
        outcome
    }
    /// Establish results at one tick, running only what they need.
    pub fn demand(
        &mut self,
        store: &Store<'_>,
        tick: u64,
        nodes: impl IntoIterator<Item = Id>,
    ) -> Outcome<Trace, O> {
        let tip = self.tip(store)?;
        self.session.demand(&tip, tick, nodes)
    }
    /// Establish every result at every tick.
    pub fn settle(&mut self, store: &Store<'_>) -> Outcome<Trace, O> {
        let tip = self.tip(store)?;
        self.session.settle(&tip)
    }
    /// See [`Session::release`].
    pub fn release(&mut self, store: &Store<'_>, before: u64) -> Result<(), Error> {
        let tip = self.tip(store)?;
        self.session.release(&tip, before)
    }
    fn tip<'s>(&self, store: &'s Store<'s>) -> Result<Graph<'s>, Error> {
        Graph::open(store, self.session.revision())
    }
    fn advance(&mut self, store: &mut Store<'_>, from: u64, later: Later) -> Outcome<Evolved, O> {
        let mut evolved = self.derive(store, from, later)?;
        if self.evaluation == Evaluation::Eager {
            evolved.trace.extend(self.settle(store)?);
        }
        Ok(evolved)
    }
    /// Derive the graph after each tick from the given one on. The editors
    /// must be those of its graph.
    fn derive(
        &mut self,
        store: &mut Store<'_>,
        from: u64,
        mut later: Later,
    ) -> Outcome<Evolved, O> {
        let mut evolved = Evolved::default();
        for tick in from..self.session.ticks() {
            let (here, recorded) = (self.session.pin(tick)?, self.session.pin(tick + 1)?);
            if self.session.is_stale(tick, &self.editors) {
                later = Later::Unknown;
            }
            let edits = self.propose(&Graph::open(store, here)?, tick, &mut evolved.trace)?;
            let next = match later {
                Later::Recorded => recorded,
                Later::Unknown if edits.is_empty() => here,
                Later::Unknown => {
                    let commit = commit(store, &[here], &edits)?;
                    let pin = commit.pin();
                    if Graph::open(store, pin).is_err() {
                        commit.clone().admit(store)?;
                    }
                    evolved.commits.push(commit);
                    pin
                }
            };
            let after = Graph::open(store, next)?;
            if next != recorded {
                self.session.redirect(tick + 1, &after)?;
            }
            self.follow_editors(&Graph::open(store, here)?, &after)?;
        }
        Ok(evolved)
    }
    /// Compute the editors at a tick and collect what they propose.
    fn propose(
        &mut self,
        graph: &Graph<'_>,
        tick: u64,
        trace: &mut Trace,
    ) -> Outcome<Vec<Edit>, O> {
        // Evidence can name an occurrence that no longer exists by then.
        for id in self.session.state().evidence.at(tick) {
            graph.get(id)?;
        }
        let nodes = self.editors.iter().copied();
        trace.extend(self.session.establish(graph, tick, nodes)?);
        let mut edits = vec![];
        for id in &self.editors {
            let value = self.session.value(tick, *id).ok_or(Error::Missing)?;
            edits.extend(self.session.operations().edits(&graph.get(*id)?, value));
        }
        Ok(edits)
    }
    fn follow_editors(&mut self, before: &Graph<'_>, after: &Graph<'_>) -> Result<(), Error> {
        let difference = super::reach::between(before, after)?;
        self.editors = &self.editors - &difference.removed;
        for id in difference.changed {
            match self.session.operations().is_editor(&after.get(id)?) {
                true => self.editors.insert(id),
                false => self.editors.remove(&id),
            };
        }
        Ok(())
    }
}
/// Whether the graphs recorded for later ticks still follow from this one.
#[derive(Clone, Copy)]
enum Later {
    Recorded,
    Unknown,
}
fn editors<O: Evolve>(ops: &O, graph: &Graph<'_>) -> Result<BTreeSet<Id>, Error> {
    let nodes = graph.nodes()?;
    let editors = nodes.iter().filter(|node| ops.is_editor(node));
    Ok(editors.map(|node| node.id).collect())
}
