//! Opening what was saved.
use super::{Sessions, Unopened};
use crate::{
    compute::{
        log::{
            tables::{self, Lost, Opened, SessionRow},
            Fact, Notes,
        },
        memo::Recall,
        operation, Codec, Evolution, Evolve, ExecutionContract, Operations, Options, Session,
        Unmade, CAUSE_VERSION,
    },
    ordered2::{Graph, Repository, Store},
    Pin,
};
use std::{
    mem,
    sync::{atomic::Ordering, Arc},
};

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
    /// was saved with. Under other [methods](Operations::methods) every result is in
    /// doubt, and only the operations concerned run again, and what follows from them.
    ///
    /// This reads the whole log and every row of the session.
    ///
    /// It is the first call that [`Options::budget`] bounds, as with
    /// [`Session::new`]. [`Budget::stop`](crate::compute::Budget::stop) is also asked
    /// before anything is read and before each row. If it is refused, nothing has
    /// changed.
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
        let Some(found) = self.find(repository, name, &ops, &options, false)? else {
            return Ok(None);
        };
        // The log alone says on which commit each tick of a session ran.
        let commits = found.log.followed();
        let ran = found.commits.as_deref().ok();
        let is_right = ran == commits.split_last().map(|(_, ticks)| ticks);
        let mut session = self.begin(ops, store, options, &found, commits[0], is_right)?;
        session.run_on(store, &commits).map_err(Unopened::Refused)?;
        self.fill(&mut session, found);
        Ok(Some(session))
    }
    /// Go on with a saved evolution, or None if there is none of that name. See
    /// [`Sessions::open`].
    ///
    /// The commits that it learned are in the repository, so nothing is learned
    /// again. If one of them or the row of a tick is lost, every graph is derived
    /// again. That runs the editors whose results are lost too, and puts the
    /// commits into the store.
    ///
    /// **Under other [methods](Operations::methods) every graph is derived again too,**
    /// because an editor may learn something else from another result. If any tick then
    /// runs on another commit than the one that was saved, this is refused as
    /// [`Unmade::OtherCommit`] with the tick and both commits, and the saved evolution
    /// stays as it is. Open it with the methods that it was saved with, or begin a new
    /// one. If a row of a tick is lost, there is nothing to compare with, and this is
    /// refused as [`Failed::Tick`](tables::Failed::Tick) or
    /// [`Failed::Ticks`](tables::Failed::Ticks). Then open it with the methods that it
    /// was saved with and save it once, which writes these rows again.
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
        let Some(mut found) = self.find(repository, name, &ops, &options, true)? else {
            return Ok(None);
        };
        let is_same = found.row.methods == operation::named(&ops);
        let commits = match mem::replace(&mut found.commits, Ok(vec![])) {
            Ok(mut commits) => {
                commits.push(found.row.commit);
                Some(commits)
            }
            // Only these rows say what the ticks learned under the other methods.
            Err(lost) if !is_same => return Err(lost.into()),
            Err(_) => None,
        };
        let is_there = |pin: &Pin| Graph::open(store, *pin).is_ok();
        let usable = commits.as_ref().filter(|_| is_same);
        let mut evolution = match usable.filter(|commits| commits.iter().all(is_there)) {
            Some(commits) => {
                let session = self.begin(ops, store, options, &found, commits[0], true)?;
                Evolution::open(session, store, commits).map_err(Unopened::Refused)?
            }
            None => {
                let base = based(&found);
                let session = self.begin(ops, store, options, &found, base, false)?;
                let (evolution, _) =
                    Evolution::resume(session, store).map_err(Unopened::Refused)?;
                agree(evolution.session(), &found, commits.as_deref())?;
                evolution
            }
        };
        self.fill(evolution.session_mut(), found);
        Ok(Some(evolution))
    }
    fn find<O>(
        &self,
        repository: &Repository,
        name: &str,
        ops: &O,
        options: &Options,
        is_evolution: bool,
    ) -> Outcome<Option<Opened<C::Value>>, O>
    where
        O: Operations<Value = C::Value>,
    {
        self.belongs(repository).map_err(tables::Failed::from)?;
        let given = ExecutionContract::of(ops, &self.codec);
        // A result of another method can still be found by its cause, which names the
        // method. Where it held says nothing any more, and neither does a row above
        // it. Results of other rules for causes would never be found again.
        let methods = operation::named(ops);
        let is_ours = |row: &SessionRow| {
            row.contract == given && row.methods == methods && row.causes == CAUSE_VERSION
        };
        let lineage = repository.lineage();
        let stop = || options.budget.stop.as_ref().is_some_and(|stop| stop());
        let found =
            repository.read(|tx| tables::open(tx, &lineage, name, &self.codec, is_ours, &stop));
        // Only if SQLite calls the file malformed is all of it read.
        let found = found.map_err(|failed| self.explain(repository, failed))?;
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
        let options = Options {
            index: options.index.or(found.row.index),
            ..options
        };
        let is_lent = self.reader.is_some();
        let recall = is_lent.then(|| self.clone() as Arc<dyn Recall<C::Value>>);
        let session = Session::resume(ops, &graph, options, evidence, recall);
        let mut session = session.map_err(Unopened::Refused)?;
        let (first, last) = (&found.log.entries()[0], found.log.last());
        session.state_mut().notes = Notes::opened(first, last, found.row.ticks, is_right);
        Ok(session)
    }
    /// Take over every result whose row is whole, if all rows are those that the last
    /// save left behind.
    fn fill<O>(&self, session: &mut Session<O>, found: Opened<C::Value>)
    where
        O: Operations<Value = C::Value>,
    {
        let spans = found.spans.iter().flat_map(|(_, spans)| spans);
        let damaged = spans.filter(|span| matches!(span.held, Err(Lost::Damaged)));
        self.rejected
            .fetch_add(damaged.count() as u64, Ordering::Relaxed);
        session.restore(found.written, found.spans);
    }
}
/// Refuse an evolution whose graphs were derived again and are not those that were
/// saved, at the first tick that differs. If it is not known what each tick ran on,
/// the log still names the commit for the next one.
fn agree<O: Operations>(
    session: &Session<O>,
    found: &Opened<O::Value>,
    saved: Option<&[Pin]>,
) -> Outcome<(), O> {
    let ticks = found.row.ticks;
    let next = [found.row.commit];
    let (first, saved) = saved.map_or((ticks, &next[..]), |saved| (0, saved));
    for (tick, logged) in (first..=ticks).zip(saved) {
        let made = session.revision_at(tick);
        let made = made.unwrap_or_else(|| session.revision());
        if made != *logged {
            return Err(Unopened::Unmade(Unmade::OtherCommit {
                entry: found.log.last().number(),
                tick,
                logged: *logged,
                made,
            }));
        }
    }
    Ok(())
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
