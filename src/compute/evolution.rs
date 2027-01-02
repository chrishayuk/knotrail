//! A computation whose operations edit the graph they run on.
use super::{
    budget::Work, editors::Editors, evolution_again::Again, log::Note, session::Which,
    trace::Trace, unwind::concluded, Checked, Checkpoint, Codec, Evaluation, Operations, Options,
    Receipt, Refusal, Saved, Session, Status, Unadmitted,
};
use crate::{
    ordered2::{commit, Commit, Edit, Graph, Occurrence, Store},
    Error, Id, Pin,
};
use std::{collections::BTreeSet, fmt};

/// Graphs that are followed before those are let go that the store has no room for.
pub(super) const AT_ONCE: usize = 16;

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
/// what they were. If the past itself changes, the later graphs that this affects
/// are derived again.
///
/// The learned graphs follow from the first commit and the evidence. The same
/// inputs always give the same commits.
pub struct Evolution<O: Evolve> {
    session: Session<O>,
    editors: Editors,
    /// Every commit that it ever started from. If the store lacks one of these, that is not
    /// for the caller to have asked for something that is not there.
    bases: Box<Bases>,
    /// Commits that were learned and that no save has taken yet.
    #[cfg(feature = "sqlite")]
    learned: Vec<Commit>,
    /// Those of them that a base builds on and the repository lacked.
    #[cfg(feature = "sqlite")]
    mended: Vec<Pin>,
    /// What was learned again so far, while the graphs here are in doubt.
    pub(super) again: Option<Box<Again<O>>>,
}
/// Few of these ever change, so they lie beside the evolution, which is large enough.
struct Bases(BTreeSet<Pin>);
impl<O: Evolve> fmt::Debug for Evolution<O> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("Evolution").field(&self.session).finish()
    }
}
type Outcome<T, O> = Result<T, Refusal<<O as Operations>::Error>>;
impl<O: Evolve> Evolution<O> {
    /// Start from a graph before its first tick. Nothing runs yet. See
    /// [`Session::new`].
    pub fn new(ops: O, graph: &Graph<'_>, options: Options) -> Outcome<Self, O> {
        Ok(Self::follow(Session::new(ops, graph, options)?, graph)?)
    }
    fn follow(mut session: Session<O>, graph: &Graph<'_>) -> Result<Self, Error> {
        session.drive();
        Ok(Self {
            editors: Editors::of(session.operations(), graph)?,
            session,
            bases: Box::new(Bases(BTreeSet::from([graph.commit()]))),
            #[cfg(feature = "sqlite")]
            learned: vec![],
            #[cfg(feature = "sqlite")]
            mended: vec![],
            again: None,
        })
    }
    /// Commits that its log says it started from.
    pub(super) fn started_from(&mut self, bases: impl IntoIterator<Item = Pin>) {
        self.bases.0.extend(bases);
    }
    /// Whether it started from a commit before, or a tick of it runs on that.
    pub(super) fn knows(&self, commit: &Pin) -> bool {
        let runs = || self.session.state().revisions.runs(0);
        self.bases.0.contains(commit) || runs().iter().any(|(_, pin)| pin == commit)
    }
    pub(super) fn editors_mut(&mut self) -> &mut Editors {
        &mut self.editors
    }
    /// Exchange the commits that no save has taken yet.
    pub(super) fn exchange_learned(&mut self, _other: &mut Vec<Commit>) {
        #[cfg(feature = "sqlite")]
        std::mem::swap(&mut self.learned, _other);
    }
    pub(super) fn keep_learned(&mut self, _commit: Commit) {
        #[cfg(feature = "sqlite")]
        self.learned.push(_commit);
    }
    pub(super) fn follow_editors(&mut self, store: &Store<'_>, to: Pin) -> Outcome<(), O> {
        let (ops, meter) = (self.session.operations(), self.session.meter());
        self.editors.follow(ops, meter, store, to)
    }
    /// Commits that this evolution builds on and that its repository lacked, learned again
    /// by whoever followed its log. The next save writes them.
    #[cfg(feature = "sqlite")]
    pub(super) fn mended(&self) -> &[Pin] {
        &self.mended
    }
    #[cfg(feature = "sqlite")]
    pub(super) fn mended_with(&mut self, commits: Vec<Commit>) {
        self.mended.extend(commits.iter().map(Commit::pin));
        self.learned.extend(commits);
    }
    /// Commits that a save has to write if it names them.
    #[cfg(feature = "sqlite")]
    pub(super) fn learned(&self) -> &[Commit] {
        &self.learned
    }
    /// Learn the graphs from a tick on again, on demand. The commits up to it are
    /// known, and those of the session already.
    #[cfg(feature = "sqlite")]
    pub(super) fn resume(
        session: Session<O>,
        store: &mut Store<'_>,
        commits: &[(u64, Pin)],
        from: u64,
    ) -> Outcome<(Self, Evolved), O> {
        let mut evolution = Self::with_commits(session, store, commits)?;
        let evolved = evolution.resume_from(store, from)?;
        Ok((evolution, evolved))
    }
    pub(super) fn resume_from(&mut self, store: &mut Store<'_>, from: u64) -> Outcome<Evolved, O> {
        // Nothing is known of any later tick, so each graph holds until the next one.
        self.derive(store, from, (true, true), Session::redirect_rest)
    }
    /// The first tick with evidence for an occurrence that its graph does not have. After
    /// [`Refusal::Stranded`] that is where learning ended.
    pub(super) fn stranded_at(&self, store: &Store<'_>, node: Id) -> Result<Option<u64>, Error> {
        for tick in 0..self.session.ticks() {
            if !self.session.state().evidence.at(tick)?.contains(&node) {
                continue;
            }
            let graph = Graph::named(store, self.session.pin(tick)?)?;
            if graph.occurrence(node)?.is_none() {
                return Ok(Some(tick));
            }
        }
        Ok(None)
    }
    /// Go on from saved evidence with the commit of every tick known, on which the
    /// session runs already. Nothing runs, and editors are looked for in what each
    /// commit changed.
    pub(super) fn with_commits(
        session: Session<O>,
        store: &mut Store<'_>,
        commits: &[(u64, Pin)],
    ) -> Outcome<Self, O> {
        let (first, rest) = commits.split_first().ok_or(Error::Missing)?;
        let mut evolution = Self::follow(session, &Graph::named(store, first.1)?)?;
        for some in rest.chunks(AT_ONCE) {
            for (_, pin) in some {
                evolution.follow_editors(store, *pin)?;
            }
            store.trim();
        }
        Ok(evolution)
    }
    /// See [`Session::checkpoint`].
    pub fn checkpoint<C>(&mut self, store: &Store<'_>, codec: &C) -> Outcome<Checkpoint, O>
    where
        C: Codec<Value = O::Value>,
    {
        self.session.restart();
        let tip = self.tip(store)?;
        self.session.checkpoint(&tip, codec)
    }
    /// See [`Session::whole_checkpoint`].
    pub fn whole_checkpoint<C>(&mut self, store: &Store<'_>, codec: &C) -> Outcome<Checkpoint, O>
    where
        C: Codec<Value = O::Value>,
    {
        self.session.restart();
        let tip = self.tip(store)?;
        self.session.whole_checkpoint(&tip, codec)
    }
    /// See [`Session::admit`]. After a difference was found, the graphs of earlier
    /// ticks can have been learned from wrong results. So every change is refused as
    /// [`Refusal::Doubtful`](super::Refusal::Doubtful) from then on, until
    /// [`Evolution::learn_again`] is complete and saved.
    pub fn admit(&mut self, receipt: &Receipt) -> Result<bool, Unadmitted> {
        self.session.admit(receipt)
    }
    /// Results, causes and the commit at each tick.
    pub fn session(&self) -> &Session<O> {
        &self.session
    }
    pub(super) fn session_mut(&mut self) -> &mut Session<O> {
        &mut self.session
    }
    /// See [`Session::hand_over`].
    pub fn hand_over(&mut self, saved: Saved) -> Result<(), Error> {
        self.session.hand_over(saved)?;
        #[cfg(feature = "sqlite")]
        if self.session.unsaved() == 0 {
            self.learned.clear();
            self.mended.clear();
        }
        Ok(())
    }
    /// How this evolution works.
    pub fn options(&self) -> &Options {
        self.session.options()
    }
    /// See [`Session::change_options`]. Editors run with the call that needs them
    /// whatever [`Options::evaluation`] says. Deriving later graphs again is
    /// part of the call that made it necessary, and of its budget. For what a
    /// call spent, see [`Session::spent`].
    pub fn change_options(&mut self, change: impl FnOnce(&mut Options)) {
        self.session.change_options(change);
    }
    /// Run the next tick and prepare the graph for the one after it.
    pub fn observe(
        &mut self,
        store: &mut Store<'_>,
        values: impl IntoIterator<Item = (Id, O::Value)>,
    ) -> Outcome<Evolved, O> {
        self.session.is_changeable()?;
        store.trim();
        self.session.restart();
        let tick = self.session.ticks();
        self.session.begin();
        let run = |evolution: &mut Self| {
            let tip = Graph::named(store, evolution.session.revision())?;
            evolution.session.observe(&tip, values)?;
            evolution.advance(store, tick, Some(tick), false)
        };
        concluded(self, run, |evolution, is_done| {
            evolution.session.end_tick(tick, is_done)
        })
    }
    /// Replace the result of an operation at one tick, or restore it with
    /// None, and derive again the later graphs that this affects. The operation
    /// has to be in the graph of that tick, whether or not it is in the last one.
    pub fn intervene(
        &mut self,
        store: &mut Store<'_>,
        tick: u64,
        node: Id,
        value: Option<O::Value>,
    ) -> Outcome<Evolved, O> {
        self.rewrite(store, tick, false, |session, store| {
            let tip = Graph::named(store, session.revision())?;
            session.intervene(&tip, tick, node, value).map(|_| ())
        })
    }
    /// See [`Session::withdraw`]. Later graphs that this affects are derived again.
    pub fn withdraw(&mut self, store: &mut Store<'_>, tick: u64, node: Id) -> Outcome<Evolved, O> {
        self.rewrite(store, tick, false, |session, store| {
            let tip = Graph::named(store, session.revision())?;
            session.withdraw(&tip, tick, node).map(|_| ())
        })
    }
    /// See [`Session::reinstate`]. Later graphs that this affects are derived again.
    pub fn reinstate(&mut self, store: &mut Store<'_>, tick: u64, node: Id) -> Outcome<Evolved, O> {
        self.rewrite(store, tick, false, |session, store| {
            let tip = Graph::named(store, session.revision())?;
            session.reinstate(&tip, tick, node).map(|_| ())
        })
    }
    /// Start from another commit in the same store and learn again from the
    /// same evidence, also if it is the commit that it started from. Refused as
    /// [`Refusal::Doubtful`] while the graphs are in doubt: a rebase reuses results.
    pub fn rebase(&mut self, store: &mut Store<'_>, base: Pin) -> Outcome<Evolved, O> {
        let is_known = self.knows(&base);
        let evolved = self.rewrite(store, 0, true, |session, store| {
            session.redirect(0, &Graph::given(store, base, is_known)?)?;
            session.tell(Note::Rebase {
                base: Box::new(base),
            });
            Ok(())
        })?;
        self.started_from([base]);
        self.session.learned_anew();
        #[cfg(feature = "sqlite")]
        self.session.look_at_base(store);
        Ok(evolved)
    }
    /// Change something at a tick and follow the consequences. Either all of
    /// it succeeds or the evolution is as it was.
    fn rewrite(
        &mut self,
        store: &mut Store<'_>,
        tick: u64,
        is_unknown: bool,
        change: impl FnOnce(&mut Session<O>, &Store<'_>) -> Outcome<(), O>,
    ) -> Outcome<Evolved, O> {
        self.session.is_changeable()?;
        store.trim();
        self.session.restart();
        self.session.begin();
        let run = |evolution: &mut Self| {
            change(&mut evolution.session, store)?;
            evolution.advance(store, tick, None, is_unknown)
        };
        concluded(self, run, |evolution, is_done| {
            evolution.session.end(is_done)
        })
    }
    /// Establish results at one tick, running only what they need.
    pub fn demand(
        &mut self,
        store: &Store<'_>,
        tick: u64,
        nodes: impl IntoIterator<Item = Id>,
    ) -> Outcome<Trace, O> {
        self.session.restart();
        let tip = self.tip(store)?;
        self.session.demand(&tip, tick, nodes)
    }
    /// See [`Session::settle`].
    pub fn settle(&mut self, store: &Store<'_>) -> Outcome<Trace, O> {
        self.session.restart();
        let tip = self.tip(store)?;
        self.session.settle(&tip)
    }
    /// See [`Session::check`]. Proposed edits are not compared.
    pub fn check(
        &mut self,
        store: &Store<'_>,
        ticks: impl IntoIterator<Item = u64>,
    ) -> Outcome<Checked, O> {
        self.session.restart();
        let tip = self.tip(store)?;
        self.session.check(&tip, ticks)
    }
    /// See [`Session::release`].
    pub fn release(&mut self, store: &Store<'_>, before: u64) -> Result<(), Error> {
        let tip = self.tip(store)?;
        self.session.release(&tip, before)
    }
    fn tip<'s>(&self, store: &'s Store<'s>) -> Result<Graph<'s>, Error> {
        Graph::named(store, self.session.revision())
    }
    fn advance(
        &mut self,
        store: &mut Store<'_>,
        from: u64,
        added: Option<u64>,
        is_unknown: bool,
    ) -> Outcome<Evolved, O> {
        // Otherwise the graph of that tick and what was learned from it stand.
        let is_new = added.is_some() || is_unknown;
        let mut evolved =
            self.derive(store, from, (is_new, is_unknown), |session, tick, graph| {
                session.redirect(tick, graph).map(|_| ())
            })?;
        if self.options().evaluation == Evaluation::Eager {
            let tip = self.tip(store)?;
            evolved
                .trace
                .extend(self.session.settle_affected(&tip, added)?);
        }
        Ok(evolved)
    }
    /// Derive the graphs that follow from a change at one tick.
    ///
    /// A recorded graph still follows from the one before it, unless that one
    /// or a result of an editor has changed. Other ticks are not visited. A result
    /// that was only given up or lost says the same as before, so neither is a tick
    /// where nothing else is missing.
    ///
    /// The first tick is new if nothing was learned from it yet, and later ones are if
    /// their graph has changed. If all is unknown, no recorded graph counts. Once a
    /// result is known to have been wrong, every tick is visited.
    fn derive(
        &mut self,
        store: &mut Store<'_>,
        from: u64,
        (mut is_new, is_unknown): (bool, bool),
        redirect: fn(&mut Session<O>, u64, &Graph<'_>) -> Outcome<(), O>,
    ) -> Outcome<Evolved, O> {
        // Only somebody who follows a log again changes graphs that are in doubt.
        let which = match (self.session.is_doubtful(), is_unknown) {
            (true, _) => Which::All,
            (false, true) => Which::InDoubt,
            (false, false) => Which::Affected,
        };
        let is_unknown = which != Which::Affected;
        let mut evolved = Evolved::default();
        let mut next_tick = Some(from);
        while let Some(tick) = next_tick.filter(|tick| *tick < self.session.ticks()) {
            // Each tick can have a graph of its own.
            store.forget_read();
            let (here, recorded) = (self.session.pin(tick)?, self.session.pin(tick + 1)?);
            self.session.meter().proceed()?;
            let graph = Graph::named(store, here)?;
            let (ops, meter) = (self.session.operations(), self.session.meter());
            self.editors.follow(ops, meter, store, here)?;
            let editors = self.editors.now();
            if !is_new && !self.session.is_to_learn(tick, editors, which) {
                // What is in doubt here proposes nothing any more.
                let ever = self.editors.ever();
                next_tick = self.session.next_to_learn(tick + 1, ever, which);
                continue;
            }
            if is_new || is_unknown {
                // Evidence can name an occurrence that this graph lacks.
                for id in self.session.state().evidence.at(tick)? {
                    Refusal::unless(graph.occurrence(id), Refusal::Stranded(id))?;
                }
            }
            // Otherwise one that never stopped would not look at this tick.
            let is_own = is_new || self.session.is_in_doubt(tick, editors);
            let edits = self.propose(&graph, tick, is_own, &mut evolved.trace)?;
            let mut next = here;
            if !edits.is_empty() {
                self.count(&Graph::named(store, here)?, &edits)?;
                let commit = commit(store, &[here], &edits)?;
                next = commit.pin();
                if !commit.was_there() {
                    commit.clone().admit(store)?;
                }
                if next != recorded {
                    // Nothing of a probe remains, so nobody saves its commits.
                    #[cfg(feature = "sqlite")]
                    if !self.session.state().is_probe() {
                        self.learned.push(commit.clone());
                    }
                    evolved.commits.push(commit);
                }
            }
            next_tick = Some(tick + 1);
            if next == recorded {
                next_tick = self.next_to_learn(store, tick + 1, which)?;
                is_new = false;
            } else {
                is_new = true;
                let after = Graph::open(store, next)?;
                redirect(&mut self.session, tick + 1, &after)?;
            }
        }
        Ok(evolved)
    }
    /// The next tick with an editor in doubt. What was an editor only in a graph that
    /// no tick has any more does not count: a session that was opened again does not
    /// know of it, and both have to do the same work.
    fn next_to_learn(
        &self,
        store: &Store<'_>,
        mut from: u64,
        which: Which,
    ) -> Result<Option<u64>, Error> {
        let (session, ever) = (&self.session, self.editors.ever());
        while let Some(tick) = session.next_to_learn(from, ever, which) {
            if tick >= session.ticks() {
                break;
            }
            let graph = Graph::named(store, session.pin(tick)?)?;
            for id in ever {
                let is_in_doubt = session.is_to_learn(tick, &BTreeSet::from([*id]), which);
                if is_in_doubt
                    && graph.contains(*id)?
                    && session.operations().is_editor(&graph.get(*id)?)
                {
                    return Ok(Some(tick));
                }
            }
            from = tick + 1;
        }
        Ok(None)
    }
    /// Count what building a commit looks at: every row it touches, once.
    pub(super) fn count(&self, graph: &Graph<'_>, edits: &[Edit]) -> Outcome<(), O> {
        let mut owners = BTreeSet::new();
        for edit in edits {
            owners.extend(match edit {
                Edit::PutNode(..) => None,
                Edit::RemoveNode(owner) | Edit::InsertEdge(owner, ..) | Edit::SetRow(owner, _) => {
                    Some(*owner)
                }
                Edit::ReplaceEdge(edge) => graph.owner(edge.id)?,
                Edit::RemoveEdge(id) => graph.owner(*id)?,
            });
        }
        for owner in owners {
            // An occurrence that is new has none yet.
            self.session.meter().read(graph.uses(owner)?.len())?;
        }
        Ok(())
    }
    /// Compute the editors at a tick and collect what they propose.
    pub(super) fn propose(
        &mut self,
        graph: &Graph<'_>,
        tick: u64,
        is_own: bool,
        trace: &mut Trace,
    ) -> Outcome<Vec<Edit>, O> {
        let nodes = self.editors.now().iter().copied();
        trace.extend(self.session.establish(graph, tick, nodes)?);
        let mut edits = vec![];
        for id in self.editors.now() {
            match self.session.status(tick, *id) {
                Some(Status::Value(value)) => {
                    edits.extend(self.session.operations().edits(&graph.get(*id)?, value));
                }
                // It has nothing to propose yet.
                Some(Status::Pending(_)) => {}
                // **Nobody knows what it proposes,** and to go on would leave that out of the
                // graph without a word.
                Some(Status::Lost) | None => return Err(Refusal::Stuck { node: *id, tick }),
            }
        }
        // All of them are applied, or the call is refused.
        let work = Work {
            edits: edits.len() as u64,
            ..Work::default()
        };
        let meter = self.session.meter();
        match is_own {
            true => meter.charge(work, work)?,
            false => {
                meter.charge(Work::default(), work)?;
                meter.restore(work)?;
            }
        }
        Ok(edits)
    }
}
