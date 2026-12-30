#![cfg(all(feature = "compute", feature = "sqlite"))]
//! Somebody does not trust the saved results, and an evolution can have learned from one. `mend`
//! has the calls that docs/compute.md gives, in that order. The other tests leave a step out, and
//! show that wrong graphs or wrong results can stay then. So no step can go from the text.
#[allow(dead_code)]
mod learning;
#[allow(dead_code)]
mod logged;
#[path = "saved/scratch.rs"]
mod scratch;

use knotrail::{compute::*, ordered2::*, pin, Error::Missing, Pin};
use learning::{base, LIMITS};
use logged::{seen, Bits, Pupil, Seen, PROMPT, WAITS};
use rusqlite::{params, Connection};
use scratch::Scratch;
use std::{
    error::Error,
    path::PathBuf,
    sync::{atomic::Ordering::Relaxed, Arc},
};

const NAME: &str = "main";
/// One that never met a wrong result.
const HEALTHY: &str = "healthy";
const ROOMY: u64 = 1 << 24;
const FREE: Budget = Budget::UNLIMITED;
/// The program does not end before all calls are done.
const ALL: u32 = u32::MAX;
/// Ticks before the result is changed, and after it.
const BEFORE: u64 = 5;
const AFTER: u64 = 2;

/// What of the calls is left out.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Without {
    Nothing,
    /// The results are not dropped.
    Forgetting,
    /// No new checkpoint is made.
    Checkpoint,
    /// What stands in the file is not verified before it is saved again.
    Order,
}
struct Desk {
    scratch: Scratch,
    repo: Repository,
    store: Store<'static>,
    sessions: Arc<Sessions<Bits>>,
}
fn observed(tick: u64) -> [(u64, f64); 2] {
    let prompt = (tick * 2_654_435_761 % 1_000_003) as f64 / 997.0;
    [(PROMPT, prompt), (WAITS, 1.0)]
}
fn begun(store: &mut Store<'_>, ticks: u64) -> Evolution<Pupil> {
    let first = commit(&Store::new(), &[], &base(0.0)).unwrap();
    let first = first.admit(store).unwrap();
    let graph = Graph::open(store, first).unwrap();
    let mut evolution = Evolution::new(Pupil::default(), &graph, LIMITS).unwrap();
    for tick in 0..ticks {
        evolution.observe(store, observed(tick)).unwrap();
    }
    evolution
}
fn commits(evolution: &Evolution<Pupil>) -> Vec<Option<Pin>> {
    let session = evolution.session();
    let ticks = (0..session.ticks()).map(|tick| session.revision_at(tick));
    ticks.chain([Some(session.revision())]).collect()
}
/// The graphs and results of one that never met a wrong result.
fn right(ticks: u64) -> (Vec<Option<Pin>>, Seen) {
    let mut store = Store::new();
    let mut evolution = begun(&mut store, ticks);
    evolution.settle(&store).unwrap();
    (commits(&evolution), seen(evolution.session()))
}
impl Desk {
    fn open_file(scratch: Scratch) -> Self {
        let file = scratch.0.join("graph");
        let mut repo = Repository::open(&file, Durability::System).unwrap();
        let sessions = Arc::new(Sessions::of(&mut repo, Bits, ROOMY).unwrap());
        let store = repo.load(Verify::OnRead).unwrap();
        Self {
            scratch,
            repo,
            store,
            sessions,
        }
    }
    /// The same file, as another process finds it.
    fn again(self) -> Self {
        let Self { scratch, repo, .. } = self;
        drop(repo);
        Self::open_file(scratch)
    }
    fn evolution(&mut self) -> Evolution<Pupil> {
        let (sessions, store) = (&self.sessions, &mut self.store);
        let opened = sessions.open_evolution(&self.repo, NAME, Pupil::default(), store, LIMITS);
        opened.unwrap().unwrap()
    }
    fn save(&mut self, evolution: &mut Evolution<Pupil>) {
        let sessions = &self.sessions;
        sessions
            .save_evolution(&mut self.repo, NAME, evolution)
            .unwrap();
    }
    fn mark(&mut self, evolution: &mut Evolution<Pupil>) {
        let checkpoint = evolution.checkpoint(&self.store, &Bits).unwrap();
        let sessions = &self.sessions;
        sessions
            .save_evolution_checkpoint(&mut self.repo, NAME, evolution, &checkpoint)
            .unwrap();
    }
    /// A checkpoint, then a result in the file is another one, and the evolution goes on from
    /// it. Whole in itself, as what an operation leaves that once gave another answer.
    fn misled(which: usize) -> Self {
        let scratch = Scratch::new();
        let file: PathBuf = scratch.0.join("graph");
        let mut repo = Repository::create(&file, Durability::System).unwrap();
        let first = commit(&Store::new(), &[], &base(0.0)).unwrap();
        repo.publish("base", &first, &[]).unwrap();
        drop(repo);
        let mut desk = Self::open_file(scratch);
        let mut evolution = begun(&mut desk.store, BEFORE);
        desk.save(&mut evolution);
        desk.mark(&mut evolution);
        drop(evolution);
        let mut desk = desk.again();
        let db = Connection::open(file).unwrap();
        let find = "SELECT number,cause,value FROM knotrail_result WHERE kind=0 ORDER BY number";
        let mut stmt = db.prepare(find).unwrap();
        let columns = |r: &rusqlite::Row<'_>| Ok((r.get(0)?, r.get(1)?, r.get(2)?));
        let rows = stmt.query_map([], columns).unwrap();
        let rows: Vec<(i64, Pin, Vec<u8>)> = rows.map(Result::unwrap).collect();
        let (number, cause, old) = &rows[which % rows.len()];
        let value = (Bits.decode(old).unwrap() + 1.0).to_bits().to_le_bytes();
        let (identity, kind) = (pin(&value), 0i64.to_le_bytes());
        let version = Bits.version();
        let parts: [&[u8]; 6] = [
            b"knotrail.result.4",
            &version,
            cause,
            &kind,
            &identity,
            &value,
        ];
        let digest = pin(&parts.concat());
        let set = "UPDATE knotrail_result SET value=?2,identity=?3,digest=?4 WHERE number=?1";
        let row = params![number, value, identity, digest];
        assert_eq!(db.execute(set, row).unwrap(), 1);
        let mut evolution = desk.evolution();
        for tick in BEFORE..BEFORE + AFTER {
            evolution.observe(&mut desk.store, observed(tick)).unwrap();
        }
        desk.save(&mut evolution);
        drop(evolution);
        desk.again()
    }
    /// The calls of docs/compute.md for one evolution, up to the call with this number, as if
    /// the program ended there. Returns whether the graphs were learned again.
    fn mend(&mut self, name: &str, without: Without, last: u32) -> Result<bool, Box<dyn Error>> {
        let sessions = self.sessions.clone();
        let (repository, store) = (&mut self.repo, &mut self.store);
        let mut calls = 0;
        let mut ends = || {
            calls += 1;
            calls == last
        };
        // 1. Drop what is saved, while nothing is open.
        if without != Without::Forgetting {
            sessions.forget_results(repository)?;
        }
        if ends() {
            return Ok(false);
        }
        // 2. With the right operations.
        let opened = sessions.open_evolution(repository, name, Pupil::default(), store, LIMITS)?;
        let mut evolution = opened.ok_or(Missing)?;
        // 3. Before anything is saved, verify what stands there, up to the first finding.
        if evolution.trust() == Trust::Unquestioned && without != Without::Order {
            let log = sessions.log(repository, name)?.ok_or(Missing)?;
            for standing in log.standings()?.iter().filter(|one| !one.is_void) {
                let (entry, ops) = (standing.entry, Pupil::default());
                let receipt = log.verify_evolution(entry, ops, &Bits, store, LIMITS, FREE);
                let receipt = receipt.unwrap();
                evolution.admit(&receipt)?;
                if receipt.finding.is_some() {
                    break;
                }
            }
            sessions.save_evolution(repository, name, &mut evolution)?;
            if ends() {
                return Ok(false);
            }
        }
        if evolution.trust() == Trust::Unquestioned {
            // 4. Compute it again.
            evolution.settle(store).unwrap();
            sessions.save_evolution(repository, name, &mut evolution)?;
            if ends() {
                return Ok(false);
            }
            // 5. A checkpoint of now, also if there are older ones. Verify that one.
            if without != Without::Checkpoint {
                let now = evolution.checkpoint(store, &Bits).unwrap();
                sessions.save_evolution_checkpoint(repository, name, &mut evolution, &now)?;
                if ends() {
                    return Ok(false);
                }
                let log = sessions.log(repository, name)?.ok_or(Missing)?;
                let entry = log.standings()?.last().ok_or(Missing)?.entry;
                let ops = Pupil::default();
                let receipt = log.verify_evolution(entry, ops, &Bits, store, LIMITS, FREE);
                evolution.admit(&receipt.unwrap())?;
                sessions.save_evolution(repository, name, &mut evolution)?;
                if ends() {
                    return Ok(false);
                }
            }
        }
        // 6. Learn again if there was a finding.
        let is_doubtful = evolution.trust() == Trust::Doubtful;
        if is_doubtful {
            while !evolution.learn_again(store).unwrap().is_complete() {}
            sessions.save_evolution(repository, name, &mut evolution)?;
        }
        Ok(is_doubtful)
    }
}
/// A session that does not learn, with a checkpoint that its broken operation made and also
/// confirmed. **A healthy evolution with fewer ticks is in the same repository,** has its steps
/// first, and goes on learning when all is done. Returns whether all values of the session are
/// right after the calls of docs/compute.md, and whether the healthy one is what it always was.
fn session_mended(ticks: u64, verifies: bool) -> (bool, bool) {
    let scratch = Scratch::new();
    let file: PathBuf = scratch.0.join("graph");
    let mut repo = Repository::create(&file, Durability::System).unwrap();
    let first = commit(&Store::new(), &[], &base(0.0)).unwrap();
    repo.publish("base", &first, &[]).unwrap();
    drop(repo);
    let broken = || {
        let ops = Pupil::default();
        ops.drift.store(1, Relaxed);
        ops
    };
    let told = |session: &mut Session<Pupil>, graph: &Graph<'_>| {
        for tick in 0..ticks {
            session.observe(graph, observed(tick)).unwrap();
        }
        session.settle(graph).unwrap();
    };
    let mut desk = Desk::open_file(scratch);
    let sessions = desk.sessions.clone();
    let mut healthy = begun(&mut desk.store, 1);
    sessions
        .save_evolution(&mut desk.repo, HEALTHY, &mut healthy)
        .unwrap();
    drop(healthy);
    let graph = Graph::open(&desk.store, first.pin()).unwrap();
    let mut session = Session::new(broken(), &graph, LIMITS).unwrap();
    told(&mut session, &graph);
    sessions.save(&mut desk.repo, NAME, &mut session).unwrap();
    let checkpoint = session.checkpoint(&graph, &Bits).unwrap();
    let saved = sessions.save_checkpoint(&mut desk.repo, NAME, &mut session, &checkpoint);
    saved.unwrap();
    let log = sessions.log(&desk.repo, NAME).unwrap().unwrap();
    let entry = log.entries().last().unwrap().number();
    let receipt = log.verify_session(entry, broken(), &Bits, &desk.store, LIMITS, FREE);
    session.admit(&receipt.unwrap()).unwrap();
    sessions.save(&mut desk.repo, NAME, &mut session).unwrap();
    drop((session, sessions));

    // The calls, with the right operations.
    let mut desk = desk.again();
    desk.mend(HEALTHY, Without::Nothing, ALL).unwrap();
    let mut desk = desk.again();
    let sessions = desk.sessions.clone();
    sessions.forget_results(&mut desk.repo).unwrap();
    let ops = Pupil::default();
    let opened = sessions.open(&desk.repo, NAME, ops, &desk.store, LIMITS);
    let mut session = opened.unwrap().unwrap();
    if verifies {
        let log = sessions.log(&desk.repo, NAME).unwrap().unwrap();
        let standings = log.standings().unwrap();
        for standing in standings.iter().filter(|one| !one.is_void) {
            let (entry, ops) = (standing.entry, Pupil::default());
            let receipt = log.verify_session(entry, ops, &Bits, &desk.store, LIMITS, FREE);
            let receipt = receipt.unwrap();
            session.admit(&receipt).unwrap();
            if receipt.finding.is_some() {
                break;
            }
        }
    }
    let graph = Graph::open(&desk.store, first.pin()).unwrap();
    session.settle(&graph).unwrap();
    sessions.save(&mut desk.repo, NAME, &mut session).unwrap();
    drop((session, sessions));

    let desk = desk.again();
    let ops = Pupil::default();
    let opened = desk
        .sessions
        .open(&desk.repo, NAME, ops, &desk.store, LIMITS);
    let mut session = opened.unwrap().unwrap();
    let graph = Graph::open(&desk.store, first.pin()).unwrap();
    session.settle(&graph).unwrap();
    let mut right = Session::new(Pupil::default(), &graph, LIMITS).unwrap();
    told(&mut right, &graph);
    let is_mended = seen(&session) == seen(&right);
    drop((session, right));

    // Step 7, and then it learns past what the session has.
    let mut desk = desk.again();
    let (sessions, store) = (desk.sessions.clone(), &mut desk.store);
    let ops = Pupil::default();
    let opened = sessions.open_evolution(&desk.repo, HEALTHY, ops, store, LIMITS);
    let mut healthy = opened.unwrap().unwrap();
    assert_eq!(healthy.trust() == Trust::Doubtful, verifies);
    if verifies {
        while !healthy.learn_again(store).unwrap().is_complete() {}
        sessions
            .save_evolution(&mut desk.repo, HEALTHY, &mut healthy)
            .unwrap();
    }
    for tick in 1..ticks + AFTER {
        healthy.observe(store, observed(tick)).unwrap();
    }
    healthy.settle(store).unwrap();
    let is_healthy = (commits(&healthy), seen(healthy.session())) == self::right(ticks + AFTER);
    (is_mended, is_healthy)
}
/// How it is after a restart: whether the graphs were wrong before, whether they are wrong now,
/// whether anything is, and whether they were learned again.
struct Told {
    were_wrong: bool,
    graphs_wrong: bool,
    is_wrong: bool,
    again: bool,
}
fn told(which: usize, without: Without) -> Told {
    let (graphs, all) = right(BEFORE + AFTER);
    let mut desk = Desk::misled(which);
    let were_wrong = commits(&desk.evolution()) != graphs;
    let mut desk = desk.again();
    let again = desk.mend(NAME, without, ALL).unwrap();
    let mut desk = desk.again();
    let mut evolution = desk.evolution();
    assert_eq!(evolution.trust(), Trust::Unquestioned);
    evolution.settle(&desk.store).unwrap();
    logged::bring_back(&mut evolution, &desk.store);
    Told {
        were_wrong,
        graphs_wrong: commits(&evolution) != graphs,
        is_wrong: seen(evolution.session()) != all,
        again,
    }
}
/// Which results are changed, one after another.
const RESULTS: usize = 40;

#[test]
fn all_calls_in_turn_mend_every_graph_and_result() {
    let (mut wrong, mut learned) = (0, 0);
    for which in 0..RESULTS {
        let told = told(which, Without::Nothing);
        assert!(!told.graphs_wrong && !told.is_wrong, "result {which}");
        assert!(told.again || !told.were_wrong, "result {which}");
        wrong += usize::from(told.were_wrong);
        learned += usize::from(told.again);
    }
    println!("{wrong} of {RESULTS} had wrong graphs, {learned} learned again");
    assert!(wrong > 0 && learned < RESULTS);
}
/// All checkpoints are from before the wrong result was taken. Every one is confirmed, nothing
/// is in doubt, and the wrong graphs stay.
#[test]
fn without_a_new_checkpoint_wrong_graphs_stay() {
    let mut wrong = 0;
    for which in 0..RESULTS {
        let told = told(which, Without::Checkpoint);
        assert!(!told.again, "result {which}");
        assert_eq!(told.graphs_wrong, told.were_wrong, "result {which}");
        wrong += usize::from(told.graphs_wrong);
    }
    println!("{wrong} of {RESULTS} kept wrong graphs");
    assert!(wrong > 0);
}
/// The wrong result is still in the file. Where verifying finds nothing, it is served on.
#[test]
fn without_forgetting_wrong_results_stay() {
    let mut wrong = 0;
    for which in 0..RESULTS {
        let told = told(which, Without::Forgetting);
        wrong += usize::from(told.is_wrong && !told.again);
    }
    println!("{wrong} of {RESULTS} kept a wrong result without a finding");
    assert!(wrong > 0);
}
/// The checkpoint has the wrong values, and opening takes them from there.
#[test]
fn a_session_that_does_not_learn_needs_its_checkpoints_verified_too() {
    for ticks in 2..6 {
        assert_eq!(session_mended(ticks, true), (true, true), "{ticks}");
        // Without the step the session stays wrong, and the healthy one learns from it.
        assert_eq!(session_mended(ticks, false), (false, false), "{ticks}");
    }
}
/// The first evolution has a checkpoint that its broken operation made and confirmed. Its steps
/// end after this call, as if the program did. Then a healthy one that has no step yet goes on.
/// Returns whether that learns right graphs, or says that it cannot be trusted. After that all
/// steps are taken from the beginning, and both have to be right.
fn stopped(ticks: u64, without: Without, last: u32) -> bool {
    let scratch = Scratch::new();
    let file: PathBuf = scratch.0.join("graph");
    let mut repo = Repository::create(&file, Durability::System).unwrap();
    let first = commit(&Store::new(), &[], &base(0.0)).unwrap();
    repo.publish("base", &first, &[]).unwrap();
    drop(repo);
    let mut desk = Desk::open_file(scratch);
    let mut healthy = begun(&mut desk.store, 1);
    let sessions = desk.sessions.clone();
    let saved = sessions.save_evolution(&mut desk.repo, HEALTHY, &mut healthy);
    saved.unwrap();
    drop(healthy);
    let broken = || {
        let ops = Pupil::default();
        ops.drift.store(1, Relaxed);
        ops
    };
    let graph = Graph::open(&desk.store, first.pin()).unwrap();
    let mut wrong = Evolution::new(broken(), &graph, LIMITS).unwrap();
    for tick in 0..ticks {
        wrong.observe(&mut desk.store, observed(tick)).unwrap();
    }
    wrong.settle(&desk.store).unwrap();
    desk.save(&mut wrong);
    desk.mark(&mut wrong);
    let log = sessions.log(&desk.repo, NAME).unwrap().unwrap();
    let entry = log.entries().last().unwrap().number();
    let store = &mut desk.store;
    let receipt = log.verify_evolution(entry, broken(), &Bits, store, LIMITS, FREE);
    wrong.admit(&receipt.unwrap()).unwrap();
    desk.save(&mut wrong);
    drop((wrong, sessions));

    let mut desk = desk.again();
    desk.mend(NAME, without, last).unwrap();
    let mut desk = desk.again();
    let (sessions, store) = (desk.sessions.clone(), &mut desk.store);
    let ops = Pupil::default();
    let opened = sessions.open_evolution(&desk.repo, HEALTHY, ops, store, LIMITS);
    let mut healthy = opened.unwrap().unwrap();
    let mut is_fine = healthy.trust() == Trust::Doubtful;
    if !is_fine {
        for tick in 1..ticks {
            healthy.observe(store, observed(tick)).unwrap();
        }
        is_fine = commits(&healthy) == right(ticks).0;
        let saved = sessions.save_evolution(&mut desk.repo, HEALTHY, &mut healthy);
        saved.unwrap();
    }
    drop((healthy, sessions));

    // From the beginning, and then step 7.
    for name in [NAME, HEALTHY, NAME, HEALTHY] {
        desk = desk.again();
        desk.mend(name, Without::Nothing, ALL).unwrap();
    }
    for name in [NAME, HEALTHY] {
        desk = desk.again();
        let store = &mut desk.store;
        let ops = Pupil::default();
        let opened = desk
            .sessions
            .open_evolution(&desk.repo, name, ops, store, LIMITS);
        let mut one = opened.unwrap().unwrap();
        assert_eq!(one.trust(), Trust::Unquestioned, "{name} {last}");
        one.settle(store).unwrap();
        logged::bring_back(&mut one, store);
        let now = (commits(&one), seen(one.session()));
        assert_eq!(now, right(one.session().ticks()), "{name} {last}");
    }
    is_fine
}
/// **Whoever stops after any call leaves nothing from which others learn wrong graphs,** and
/// can begin again. If the first save came before what stands there is verified, it would share
/// the wrong values of a checkpoint that the broken operation confirmed.
#[test]
fn nobody_learns_from_what_a_stop_leaves() {
    for ticks in 2..6 {
        for last in 1..8 {
            assert!(stopped(ticks, Without::Nothing, last), "{ticks}, {last}");
        }
        let is_wrong = (1..8).any(|last| !stopped(ticks, Without::Order, last));
        assert!(is_wrong, "{ticks}");
    }
}
