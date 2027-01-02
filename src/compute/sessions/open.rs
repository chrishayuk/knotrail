//! Opening what was saved.
use super::{Sessions, Unopened};
use crate::{
    compute::{
        evidence::Evidence,
        evolution::AT_ONCE,
        log::{
            tables::{self, Found, Opened, Opening},
            Notes, Start, Subject, Unsupplied,
        },
        memo::Recall,
        operation, Codec, Evolution, Evolve, ExecutionContract, Operations, Options, Session,
        Unmade,
    },
    ordered2::{Graph, Repository, Store, Verify},
    Error, Pin,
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
        let found = self.find(repository, name, &ops, &options, Subject::Session)?;
        let Some((mut found, evidence)) = found else {
            return Ok(None);
        };
        // The log alone says on which commit each tick of a session ran.
        let (commits, ticks) = (&found.outline.followed, found.row.ticks);
        let past = commits.iter().filter(|(tick, _)| *tick < ticks);
        let is_right =
            found.outline.observed == ticks && found.commits.as_ref().is_ok_and(|ran| past.eq(ran));
        let mut session = self.begin(ops, store, options, &found, evidence, commits)?;
        session.run_on(store, commits).map_err(Unopened::Refused)?;
        let is_there = |pin| Graph::is_there(store, pin);
        let is_lost = self.fill(repository, &mut session, is_there, &mut found, false)?;
        self.finish(&mut session, store, found, is_right, is_lost)?;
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
        let found = self.find(repository, name, &ops, &options, Subject::Evolution)?;
        let Some((mut found, evidence)) = found else {
            return Ok(None);
        };
        // A store may lack what nothing here needs, such as the base of an earlier rebase.
        // Only the file says whether a commit is lost.
        if found
            .outline
            .lacking(store)
            .map_err(Unopened::Unmade)?
            .is_some()
        {
            let all = repository.load(Verify::OnRead);
            let all = all.map_err(tables::Failed::from)?;
            if let Some(pin) = found.outline.lacking(&all).map_err(Unopened::Unmade)? {
                return Err(Unopened::Lacking(pin));
            }
        }
        let is_same = found.row.methods == operation::named(&ops);
        let commits = match mem::replace(&mut found.commits, Ok(vec![])) {
            Ok(mut commits) => {
                if commits.last().map(|(_, pin)| *pin) != Some(found.row.commit) {
                    commits.push((found.row.ticks, found.row.commit));
                }
                Some(commits)
            }
            // Only these rows say what the ticks learned under the other methods.
            Err(lost) if !is_same => return Err(lost.into()),
            Err(_) => None,
        };
        let mut usable = commits.as_ref().filter(|_| is_same);
        let mut is_there = finding(store);
        for (_, pin) in usable.into_iter().flatten() {
            if !is_there(*pin).map_err(|e| Unopened::Refused(e.into()))? {
                usable = None;
                break;
            }
        }
        drop(is_there);
        let is_right = usable.is_some();
        let mut evolution = match usable {
            Some(commits) => {
                let mut session = self.begin(ops, store, options, &found, evidence, commits)?;
                run_on(&mut session, store, commits)?;
                Evolution::with_commits(session, store, commits).map_err(Unopened::Refused)?
            }
            None => {
                let log = &found.outline;
                let start = log.start(finding(store), operation::named(&ops));
                let start = start.map_err(Unopened::Unmade)?;
                let (from, runs) = match start.entry() {
                    Some(entry) => (log.ticks_before(entry), start.commits.clone()),
                    None => (0, vec![(0, log.based())]),
                };
                let mut session = self.begin(ops, store, options, &found, evidence, &runs)?;
                run_on(&mut session, store, &runs)?;
                self.hold(repository, &mut session, &found, &start, from)?;
                let resumed = Evolution::resume(session, store, &runs, from);
                let (evolution, _) = resumed.map_err(Unopened::Refused)?;
                agree(evolution.session(), &found, commits.as_deref())?;
                evolution
            }
        };
        let starts = found.outline.starts();
        evolution.started_from(starts.map_err(Unmade::from)?);
        let is_there = finding(store);
        let session = evolution.session_mut();
        let is_lost = self.fill(repository, session, is_there, &mut found, !is_right)?;
        self.finish(session, store, found, is_right, is_lost)?;
        Ok(Some(evolution))
    }
    fn find<O>(
        &self,
        repository: &Repository,
        name: &str,
        ops: &O,
        options: &Options,
        subject: Subject,
    ) -> Outcome<Option<Found<C::Value>>, O>
    where
        O: Operations<Value = C::Value>,
    {
        self.belongs(repository).map_err(tables::Failed::from)?;
        let given = ExecutionContract::of(ops, &*self.codec);
        let lineage = repository.lineage();
        let stop = || options.budget.stop.as_ref().is_some_and(|stop| stop());
        let evidence = |session| Evidence::from_log(self.source(session), options.held_evidence);
        let how = Opening {
            codec: &*self.codec,
            contract: &given,
            methods: operation::named(ops),
            held_ticks: options.held_ticks,
            evidence: &evidence,
            stop: &stop,
        };
        let found = repository.read(|tx| tables::open(tx, &lineage, name, &how));
        // Only if SQLite calls the file malformed is all of it read.
        let found = found.map_err(|failed| self.explain(repository, failed))?;
        let Some(found) = found else {
            return Ok(None);
        };
        found.0.outline.agree(subject, &given)?;
        Ok(Some(found))
    }
    /// A session with all evidence that knows no result, and runs on the first of these
    /// commits. The caller lets it run on the others.
    fn begin<O>(
        self: &Arc<Self>,
        ops: O,
        store: &Store<'_>,
        options: Options,
        found: &Opened<C::Value>,
        evidence: Result<Evidence<C::Value>, Unsupplied>,
        commits: &[(u64, Pin)],
    ) -> Outcome<Session<O>, O>
    where
        O: Operations<Value = C::Value>,
    {
        let evidence = evidence.map_err(Unmade::from)?;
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
        Ok(session)
    }
    /// Take the results of these checkpoints over, where nothing is known, for a session
    /// that has this many ticks by then. One checkpoint is read at a time, and none that
    /// ends before the ticks that are held.
    fn hold<O>(
        &self,
        repository: &Repository,
        session: &mut Session<O>,
        found: &Opened<C::Value>,
        start: &Start,
        ticks: u64,
    ) -> Outcome<(), O>
    where
        O: Operations<Value = C::Value>,
    {
        let held = session.options().held_ticks;
        let held = held.max(found.row.delay.saturating_add(1));
        let from = ticks.saturating_sub(held);
        for (entry, digest, end) in found.outline.held(start) {
            session.goes_on_from(end);
            if end <= from {
                continue;
            }
            let read = repository.read(|tx| tables::again(tx, &found.known, entry, digest));
            let checkpoint = read.map_err(|failed| self.explain(repository, failed))?;
            let Some(checkpoint) = checkpoint else {
                continue;
            };
            let taken = session.hold(&*self.codec, checkpoint.content());
            let taken = taken.ok_or(Unopened::Unmade(Unmade::Value { entry }))?;
            session.took(entry, taken);
        }
        Ok(())
    }
    /// Take over every result whose row is whole, if all rows are those that the last
    /// save left behind. If one is missing, look into the checkpoints that count, and
    /// all else is lost, which this returns. `is_derived` says whether graphs had to be
    /// learned again. [`Self::finish`] has to follow.
    fn fill<O>(
        &self,
        repository: &Repository,
        session: &mut Session<O>,
        is_there: impl FnMut(Pin) -> Result<bool, Error>,
        found: &mut Opened<C::Value>,
        is_derived: bool,
    ) -> Outcome<bool, O>
    where
        O: Operations<Value = C::Value>,
    {
        let is_doubtful = found.is_doubtful();
        let rows = mem::take(&mut found.rows);
        if let Some(epoch) = found.epoch.filter(|_| rows.written.is_some()) {
            session.take_from(epoch);
        }
        let (damaged, is_whole) = session.restore(rows, is_derived);
        self.rejected.fetch_add(damaged, Ordering::Relaxed);
        let is_lost = !is_whole || is_derived;
        // A checkpoint of graphs that are in doubt holds results of such graphs.
        if is_lost && !is_doubtful {
            let methods = operation::named(session.operations());
            let start = found.outline.start(is_there, methods);
            let start = start.map_err(Unopened::Unmade)?;
            self.hold(repository, session, found, &start, found.row.ticks)?;
        }
        Ok(is_lost)
    }
    /// Say what is lost, if anything is, and who pays for it, and go on behind the last
    /// entry. `is_right` says whether the rows of ticks are whole.
    fn finish<O>(
        &self,
        session: &mut Session<O>,
        store: &Store<'_>,
        found: Opened<C::Value>,
        is_right: bool,
        is_lost: bool,
    ) -> Outcome<(), O>
    where
        O: Operations<Value = C::Value>,
    {
        if is_lost {
            session.lose_but(store, found.owing);
        }
        let log = &found.outline;
        let standings = log.known(operation::named(session.operations()));
        let standings = standings.map_err(Unmade::from)?;
        let ends = log.ends();
        let notes = Notes::opened(ends, found.row.ticks, is_right, standings);
        session.opened(notes, found.refuted, found.recovered);
        session.look_at_base(store);
        Ok(())
    }
}
/// Whether a commit is there, asked for many in turn. This lets go of graphs that there is
/// no room for on the way.
fn finding<'a, 'b: 'a>(
    store: &'a mut Store<'b>,
) -> impl FnMut(Pin) -> Result<bool, Error> + use<'a, 'b> {
    let mut asked = 0;
    move |pin| {
        asked += 1;
        if asked % AT_ONCE == 0 {
            store.trim();
        }
        Graph::is_there(store, pin)
    }
}
/// Run the ticks on these commits, of which the session runs on the first already, and
/// let go of graphs that there is no room for on the way.
fn run_on<O: Operations>(
    session: &mut Session<O>,
    store: &mut Store<'_>,
    commits: &[(u64, Pin)],
) -> Outcome<(), O> {
    for from in (0..commits.len()).step_by(AT_ONCE) {
        // Each group begins with the last one of the group before it.
        let end = commits.len().min(from + AT_ONCE + 1);
        let some = session.run_on(store, &commits[from..end]);
        some.map_err(Unopened::Refused)?;
        store.trim();
    }
    Ok(())
}
/// Refuse an evolution whose graphs were derived again and are not those that were
/// saved, at the first tick that differs. If it is not known what each tick ran on,
/// the log still names the commit for the next one.
fn agree<O: Operations>(
    session: &Session<O>,
    found: &Opened<O::Value>,
    saved: Option<&[(u64, Pin)]>,
) -> Outcome<(), O> {
    let ticks = found.row.ticks;
    let next = [(ticks, found.row.commit)];
    let (first, saved) = saved.map_or((ticks, &next[..]), |saved| (0, saved));
    for tick in first..=ticks {
        // The first run begins with the first of these ticks.
        let run = saved.partition_point(|(from, _)| *from <= tick) - 1;
        let logged = saved[run].1;
        let made = session.revision_at(tick);
        let made = made.unwrap_or_else(|| session.revision());
        if made != logged {
            return Err(Unopened::Unmade(Unmade::OtherCommit {
                entry: found.outline.ends().1.number(),
                tick,
                logged,
                made,
            }));
        }
    }
    Ok(())
}
