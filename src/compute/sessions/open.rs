//! Opening what was saved.
use super::{Sessions, Unopened};
use crate::{
    compute::{
        log::{
            tables::{self, Opened, SessionRow},
            Fact, Notes, Subject,
        },
        memo::Recall,
        operation, Codec, Evolution, Evolve, ExecutionContract, Operations, Options, Session,
        Unmade, CAUSE_VERSION,
    },
    ordered2::{Graph, Repository, Store, Verify},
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
    /// Every result whose row is whole holds at once, and nothing runs. If one is
    /// gone or damaged, the checkpoints that count are asked next. The rest is
    /// [lost](crate::compute::Status::Lost). [`Session::settle`] or whatever needs it
    /// brings that back, and finds results by their cause in the repository before it
    /// runs anything.
    ///
    /// The store needs every commit that the session follows, as after
    /// [`Repository::load`]. The operations and the codec have to be those that it
    /// was saved with. Under other [methods](Operations::methods) every result is in
    /// doubt, and only the operations concerned run again, and what follows from them.
    ///
    /// This reads the whole log, every row and every checkpoint of the session.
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
        let Some(found) = self.find(repository, name, &ops, &options, Subject::Session)? else {
            return Ok(None);
        };
        // The log alone says on which commit each tick of a session ran.
        let commits = found.log.followed();
        let ran = found.commits.as_deref().ok();
        let is_right = ran == commits.split_last().map(|(_, ticks)| ticks);
        let mut session = self.begin(ops, store, options, &found, &runs(&commits))?;
        self.fill(&mut session, store, found, is_right, false)?;
        Ok(Some(session))
    }
    /// Go on with a saved evolution, or None if there is none of that name. See
    /// [`Sessions::open`].
    ///
    /// The commits that it learned are in the repository, so nothing is learned
    /// again. If one of them or the row of a tick is lost, the graphs since the last
    /// checkpoint that counts are, or all of them if there is none. That runs the
    /// editors whose results are lost too, and puts the commits into the store.
    ///
    /// Refused as [`Unopened::Lacking`] if v0.9.0 left out a commit that a
    /// [rebase](Evolution::rebase) builds on. Nothing is learned again for that without
    /// being asked, since it can take the whole history.
    ///
    /// **Under other [methods](Operations::methods) the graphs are derived again too,**
    /// from the last checkpoint that was made under these or from the beginning, because an editor may learn something else from another result. If any tick then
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
        let Some(mut found) = self.find(repository, name, &ops, &options, Subject::Evolution)?
        else {
            return Ok(None);
        };
        // A store may lack what nothing here needs, such as the base of an earlier rebase.
        // Only the file says whether a commit is lost.
        if found
            .log
            .lacking(store)
            .map_err(Unopened::Unmade)?
            .is_some()
        {
            let all = repository.load(Verify::OnRead);
            let all = all.map_err(tables::Failed::from)?;
            if let Some(pin) = found.log.lacking(&all).map_err(Unopened::Unmade)? {
                return Err(Unopened::Lacking(pin));
            }
        }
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
        let mut usable = commits.as_ref().filter(|_| is_same);
        for pin in usable.into_iter().flatten() {
            if !Graph::is_there(store, *pin).map_err(|e| Unopened::Refused(e.into()))? {
                usable = None;
                break;
            }
        }
        let is_right = usable.is_some();
        let mut evolution = match usable {
            Some(commits) => {
                let commits = runs(commits);
                let session = self.begin(ops, store, options, &found, &commits)?;
                Evolution::with_commits(session, store, &commits).map_err(Unopened::Refused)?
            }
            None => {
                let start = found.log.start(store, operation::named(&ops));
                let start = start.map_err(Unopened::Unmade)?;
                let (from, runs) = match start.entry() {
                    Some(entry) => (found.log.ticks_before(entry), start.commits.clone()),
                    None => (0, vec![(0, based(&found))]),
                };
                let mut session = self.begin(ops, store, options, &found, &runs)?;
                found.log.hold(&start, &mut session, &*self.codec)?;
                let resumed = Evolution::resume(session, store, &runs, from);
                let (evolution, _) = resumed.map_err(Unopened::Refused)?;
                agree(evolution.session(), &found, commits.as_deref())?;
                evolution
            }
        };
        self.fill(evolution.session_mut(), store, found, is_right, !is_right)?;
        Ok(Some(evolution))
    }
    fn find<O>(
        &self,
        repository: &Repository,
        name: &str,
        ops: &O,
        options: &Options,
        subject: Subject,
    ) -> Outcome<Option<Opened<C::Value>>, O>
    where
        O: Operations<Value = C::Value>,
    {
        self.belongs(repository).map_err(tables::Failed::from)?;
        let given = ExecutionContract::of(ops, &*self.codec);
        // A result of another method can still be found by its cause, which names the
        // method. Where it held says nothing any more, and neither does a row above
        // it. Results of other rules for causes would never be found again.
        let methods = operation::named(ops);
        let is_ours = |row: &SessionRow| {
            row.contract == given && row.methods == methods && row.causes == CAUSE_VERSION
        };
        let lineage = repository.lineage();
        let stop = || options.budget.stop.as_ref().is_some_and(|stop| stop());
        let found = repository.read(|tx| {
            tables::open(
                tx,
                &lineage,
                name,
                &*self.codec,
                is_ours,
                options.held_ticks,
                &stop,
            )
        });
        // Only if SQLite calls the file malformed is all of it read.
        let found = found.map_err(|failed| self.explain(repository, failed))?;
        let Some(found) = found else {
            return Ok(None);
        };
        found.log.agree(subject, &given)?;
        Ok(Some(found))
    }
    /// A session with all evidence that knows no result, on these commits.
    fn begin<O>(
        self: &Arc<Self>,
        ops: O,
        store: &Store<'_>,
        options: Options,
        found: &Opened<C::Value>,
        commits: &[(u64, Pin)],
    ) -> Outcome<Session<O>, O>
    where
        O: Operations<Value = C::Value>,
    {
        let stop = options.budget.stop.clone();
        let end = found.log.entries().len();
        let stop = || stop.as_ref().is_some_and(|stop| stop());
        let evidence = found.log.evidence(end, &*self.codec, stop)?;
        let graph = Graph::named(store, commits[0].1).map_err(|e| Unopened::Refused(e.into()))?;
        let options = Options {
            index: options.index.or(found.row.index),
            ..options
        };
        let is_lent = self.reader.is_some();
        let recall = is_lent.then(|| self.clone() as Arc<dyn Recall<C::Value>>);
        let session = Session::resume(ops, &graph, options, evidence, recall);
        let mut session = session.map_err(Unopened::Refused)?;
        // Graphs that are learned again now may use shared results.
        session.knows(found.refuted);
        session.run_on(store, commits).map_err(Unopened::Refused)?;
        Ok(session)
    }
    /// Take over every result whose row is whole, if all rows are those that the last
    /// save left behind. If one is missing, look into the checkpoints that count, and
    /// all else is lost. `is_right` says whether the rows of ticks are whole too, and
    /// `is_derived` whether graphs had to be learned again.
    fn fill<O>(
        &self,
        session: &mut Session<O>,
        store: &Store<'_>,
        found: Opened<C::Value>,
        is_right: bool,
        is_derived: bool,
    ) -> Outcome<(), O>
    where
        O: Operations<Value = C::Value>,
    {
        let is_doubtful = found.is_doubtful();
        let (damaged, is_whole) = session.restore(found.rows);
        self.rejected.fetch_add(damaged, Ordering::Relaxed);
        let log = &found.log;
        if !is_whole || is_derived {
            // A checkpoint of graphs that are in doubt holds results of such graphs.
            if !is_doubtful {
                let start = log.start(store, operation::named(session.operations()));
                let start = start.map_err(Unopened::Unmade)?;
                log.hold(&start, session, &*self.codec)?;
            }
            session.lose();
        }
        let standings = log.known(operation::named(session.operations()));
        let standings = standings.map_err(Unmade::from)?;
        let ends = (&log.entries()[0], log.last());
        let notes = Notes::opened(ends, found.row.ticks, is_right, standings);
        session.opened(notes, found.refuted, found.recovered);
        let ticks = found.log.filed();
        session.file(self.filing(found.id, ticks));
        Ok(())
    }
}
/// The first tick of each run and the commit it is on, from the commit of every tick.
fn runs(commits: &[Pin]) -> Vec<(u64, Pin)> {
    let mut runs: Vec<(u64, Pin)> = (0..).zip(commits.iter().copied()).collect();
    runs.dedup_by_key(|(_, pin)| *pin);
    runs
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
