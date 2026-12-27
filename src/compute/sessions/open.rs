//! Opening what was saved.
use super::{Sessions, Unopened};
use crate::{
    compute::{
        log::{
            tables::{self, Opened, SessionRow},
            Fact, Notes, Subject,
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
    /// Every result whose row is whole holds at once, and nothing runs. If one is
    /// gone or damaged, the checkpoints that count are asked next. The rest is
    /// [lost](crate::compute::Status::Lost). [`Session::settle`] or whatever needs it
    /// brings that back, and finds results by their cause in the repository before it
    /// runs anything.
    ///
    /// The store needs every commit that the session follows, as after
    /// [`Repository::load`]. The operations and the codec have to be those that it
    /// was saved with.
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
        let is_right = found.commits.as_deref() == commits.split_last().map(|(_, ticks)| ticks);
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
        let Some(found) = self.find(repository, name, &ops, &options, Subject::Evolution)? else {
            return Ok(None);
        };
        let tip = found.row.commit;
        let is_there = |pin: &Pin| Graph::open(store, *pin).is_ok();
        let commits = found.commits.clone().map(|mut commits| {
            commits.push(tip);
            commits
        });
        let commits = commits.filter(|commits| commits.iter().all(is_there));
        let is_right = commits.is_some();
        let mut evolution = match commits {
            Some(commits) => {
                let commits = runs(&commits);
                let session = self.begin(ops, store, options, &found, &commits)?;
                Evolution::with_commits(session, store, &commits).map_err(Unopened::Refused)?
            }
            None => {
                let start = found.log.start(store).map_err(Unmade::from)?;
                let (commits, from) = match start.entry() {
                    Some(entry) => (start.commits.clone(), found.log.ticks_before(entry)),
                    None => (vec![(0, based(&found))], 0),
                };
                let mut session = self.begin(ops, store, options, &found, &commits)?;
                found.log.hold(&start, &mut session, &self.codec)?;
                let resumed = Evolution::resume(session, store, &commits, from);
                let (evolution, _) = resumed.map_err(Unopened::Refused)?;
                let made = evolution.session().revision();
                if made != tip {
                    return Err(Unopened::Unmade(Unmade::OtherCommit {
                        entry: found.log.last().number(),
                        tick: found.row.ticks,
                        logged: tip,
                        made,
                    }));
                }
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
        let given = ExecutionContract::of(ops, &self.codec);
        // Results of other rules for causes would never be found again.
        let is_ours = |row: &SessionRow| row.contract == given && row.causes == CAUSE_VERSION;
        let lineage = repository.lineage();
        let stop = || options.budget.stop.as_ref().is_some_and(|stop| stop());
        let found =
            repository.read(|tx| tables::open(tx, &lineage, name, &self.codec, is_ours, &stop))?;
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
        let evidence = found.log.evidence(end, &self.codec, stop)?;
        let graph = Graph::open(store, commits[0].1).map_err(|e| Unopened::Refused(e.into()))?;
        let options = Options {
            index: options.index.or(found.row.index),
            ..options
        };
        let is_lent = self.reader.is_some();
        let recall = is_lent.then(|| self.clone() as Arc<dyn Recall<C::Value>>);
        let session = Session::resume(ops, &graph, options, evidence, recall);
        let mut session = session.map_err(Unopened::Refused)?;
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
        let (damaged, is_whole) = session.restore(found.written, found.spans);
        self.rejected.fetch_add(damaged, Ordering::Relaxed);
        let log = &found.log;
        if !is_whole || is_derived {
            let start = log.start(store).map_err(Unmade::from)?;
            log.hold(&start, session, &self.codec)?;
            session.lose();
        }
        let standings = log.known().map_err(Unmade::from)?;
        let ends = (&log.entries()[0], log.last());
        let notes = Notes::opened(ends, found.row.ticks, is_right, standings);
        session.opened(notes, found.refuted);
        Ok(())
    }
}
/// The first tick of each run and the commit it is on, from the commit of every tick.
fn runs(commits: &[Pin]) -> Vec<(u64, Pin)> {
    let mut runs: Vec<(u64, Pin)> = (0..).zip(commits.iter().copied()).collect();
    runs.dedup_by_key(|(_, pin)| *pin);
    runs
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
