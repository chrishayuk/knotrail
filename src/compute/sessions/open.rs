//! Opening what was saved.
use super::{Sessions, Unopened};
use crate::{
    compute::{
        log::{
            tables::{self, Lost, Opened, SessionRow},
            Fact, Notes,
        },
        memo::Recall,
        Codec, Evolution, Evolve, ExecutionContract, Operations, Options, Session, Unmade,
        CAUSE_VERSION,
    },
    ordered2::{Graph, Repository, Store},
    Pin,
};
use std::sync::{atomic::Ordering, Arc};

type Outcome<T, O> = Result<T, Unopened<<O as Operations>::Error>>;

impl<C: Codec + 'static> Sessions<C> {
    /// Go on with a saved session, or None if there is none of that name.
    ///
    /// Every result whose row is whole holds at once, and nothing runs. The rest is
    /// in doubt. [`Session::settle`] or whatever needs it brings that up to date,
    /// and finds results by their cause in the repository before it runs
    /// anything.
    ///
    /// The store needs every commit that the session follows, as after
    /// [`Repository::load`]. The operations and the codec have to be those that it
    /// was saved with.
    ///
    /// This reads the whole log and every row of the session.
    ///
    /// It is the first call that [`Options::budget`] bounds, as with
    /// [`Session::new`]. [`Budget::stop`](crate::compute::Budget::stop) is also asked
    /// before each entry of the log. If it is refused, nothing has changed.
    pub fn open<O>(
        self: &Arc<Self>,
        repository: &Repository,
        name: &str,
        ops: O,
        store: &Store<'_>,
        options: Options,
    ) -> Outcome<Option<Session<O>>, O>
    where
        O: Operations<Value = C::Value>,
    {
        let Some(found) = self.find(repository, name, &ops, false)? else {
            return Ok(None);
        };
        // The log alone says on which commit each tick of a session ran.
        let commits = followed(&found);
        let is_right = found.commits.as_deref() == commits.split_last().map(|(_, ticks)| ticks);
        let mut session = self.begin(ops, store, options, &found, commits[0], is_right)?;
        session.run_on(store, &commits).map_err(Unopened::Refused)?;
        self.fill(&mut session, store, found)?;
        Ok(Some(session))
    }
    /// Go on with a saved evolution, or None if there is none of that name. See
    /// [`Sessions::open`].
    ///
    /// The commits that it learned are in the repository, so nothing is learned
    /// again. If one of them or the row of a tick is lost, every graph is derived
    /// again. That runs the editors whose results are lost too, and puts the
    /// commits into the store.
    pub fn open_evolution<O>(
        self: &Arc<Self>,
        repository: &Repository,
        name: &str,
        ops: O,
        store: &mut Store<'_>,
        options: Options,
    ) -> Outcome<Option<Evolution<O>>, O>
    where
        O: Evolve<Value = C::Value>,
    {
        let Some(found) = self.find(repository, name, &ops, true)? else {
            return Ok(None);
        };
        let tip = found.row.commit;
        let is_there = |pin: &Pin| Graph::open(store, *pin).is_ok();
        let commits = found.commits.clone().map(|mut commits| {
            commits.push(tip);
            commits
        });
        let mut evolution = match commits.filter(|commits| commits.iter().all(is_there)) {
            Some(commits) => {
                let session = self.begin(ops, store, options, &found, commits[0], true)?;
                Evolution::open(session, store, &commits).map_err(Unopened::Refused)?
            }
            None => {
                let base = based(&found);
                let session = self.begin(ops, store, options, &found, base, false)?;
                let (evolution, _) =
                    Evolution::resume(session, store).map_err(Unopened::Refused)?;
                let made = evolution.session().revision();
                if made != tip {
                    return Err(Unopened::Unmade(Unmade::OtherCommit {
                        entry: found.log.last().number(),
                        logged: tip,
                        made,
                    }));
                }
                evolution
            }
        };
        self.fill(evolution.session_mut(), store, found)?;
        Ok(Some(evolution))
    }
    fn find<O>(
        &self,
        repository: &Repository,
        name: &str,
        ops: &O,
        is_evolution: bool,
    ) -> Outcome<Option<Opened<C::Value>>, O>
    where
        O: Operations<Value = C::Value>,
    {
        self.belongs(repository).map_err(tables::Failed::from)?;
        let given = ExecutionContract::of(ops, &self.codec);
        // Results of other rules for causes would never be found again.
        let is_ours = |row: &SessionRow| row.contract == given && row.causes == CAUSE_VERSION;
        let lineage = repository.lineage();
        let found = repository.read(|tx| tables::open(tx, &lineage, name, &self.codec, is_ours))?;
        let Some(found) = found else {
            return Ok(None);
        };
        if found.row.is_evolution != is_evolution {
            return Err(tables::Failed::Kind.into());
        }
        found.log.agree(&given)?;
        Ok(Some(found))
    }
    /// A session with all evidence that knows no result, with every tick on one
    /// commit.
    fn begin<O>(
        self: &Arc<Self>,
        ops: O,
        store: &Store<'_>,
        options: Options,
        found: &Opened<C::Value>,
        commit: Pin,
        is_right: bool,
    ) -> Outcome<Session<O>, O>
    where
        O: Operations<Value = C::Value>,
    {
        let stop = options.budget.stop.clone();
        let evidence = found
            .log
            .evidence(&self.codec, || stop.as_ref().is_some_and(|stop| stop()))?;
        let graph = Graph::open(store, commit).map_err(|e| Unopened::Refused(e.into()))?;
        let is_lent = self.reader.is_some();
        let recall = is_lent.then(|| self.clone() as Arc<dyn Recall<C::Value>>);
        let session = Session::resume(ops, &graph, options, evidence, recall);
        let mut session = session.map_err(Unopened::Refused)?;
        let (first, last) = (&found.log.entries()[0], found.log.last());
        session.state_mut().notes = Notes::opened(first, last, found.row.ticks, is_right);
        Ok(session)
    }
    /// Take over every result whose row is whole.
    fn fill<O>(
        &self,
        session: &mut Session<O>,
        store: &Store<'_>,
        found: Opened<C::Value>,
    ) -> Outcome<(), O>
    where
        O: Operations<Value = C::Value>,
    {
        let spans = found.spans.iter().flat_map(|(_, spans)| spans);
        let damaged = spans.filter(|span| matches!(span.held, Err(Lost::Damaged)));
        self.rejected
            .fetch_add(damaged.count() as u64, Ordering::Relaxed);
        let refused = |e: crate::Error| Unopened::Refused(e.into());
        let graph = Graph::open(store, session.revision()).map_err(refused)?;
        session
            .restore(&graph, found.turn, found.spans)
            .map_err(refused)
    }
}
/// The commit of every tick of a session, last the one for the next tick.
fn followed<V>(found: &Opened<V>) -> Vec<Pin> {
    let mut commits = vec![found.log.entries()[0].commit()];
    for entry in &found.log.entries()[1..] {
        match entry.fact() {
            Ok(Fact::Observe { .. }) => commits.push(entry.commit()),
            Ok(Fact::Revise { from, .. }) => {
                let rest = commits.iter_mut().skip(from as usize);
                rest.for_each(|commit| *commit = entry.commit());
            }
            _ => {}
        }
    }
    commits
}
/// The commit that an evolution starts from.
fn based<V>(found: &Opened<V>) -> Pin {
    let entries = found.log.entries().iter().rev();
    let mut bases = entries.filter_map(|entry| match entry.fact() {
        Ok(Fact::Rebase { base }) => Some(base),
        Ok(Fact::Begin(_)) => Some(entry.commit()),
        _ => None,
    });
    bases.next().expect("a log has a beginning")
}
