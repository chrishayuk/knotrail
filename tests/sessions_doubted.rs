#![cfg(all(feature = "compute", feature = "sqlite"))]
//! What an evolution learned is in doubt once a result was found to be wrong. It stays
//! in doubt over every restart until all graphs were learned again.
#[allow(dead_code)]
mod learning;
#[allow(dead_code)]
mod logged;
#[path = "saved/scratch.rs"]
mod scratch;
#[path = "stored/seal.rs"]
mod seal;

use knotrail::{
    compute::{tables::Failed, *},
    ordered2::*,
    Error, Pin,
};
use learning::{base, LIMITS};
use logged::{Bits, Pupil, PROMPT, WAITS};
use rusqlite::Connection;
use scratch::Scratch;
use std::{
    panic::{catch_unwind, AssertUnwindSafe},
    sync::{atomic::Ordering::Relaxed, Arc, Mutex, MutexGuard},
};

const NAME: &str = "main";
const OTHER: &str = "other";
const ROOMY: u64 = 1 << 24;
const FREE: Budget = Budget::UNLIMITED;
const VALUES: [f64; 4] = [1.0, 0.5, 0.375, 0.25];
/// Results that differ from the right ones although their causes are the same.
const WRONG: u64 = 1;

/// Calls are counted for the whole process.
fn alone() -> MutexGuard<'static, ()> {
    static ONE: Mutex<()> = Mutex::new(());
    ONE.lock().unwrap_or_else(|e| e.into_inner())
}
struct Desk {
    scratch: Scratch,
    repo: Repository,
    store: Store<'static>,
    sessions: Arc<Sessions<Bits>>,
    first: Pin,
}
impl Desk {
    fn new() -> Self {
        let scratch = Scratch::new();
        let file = scratch.0.join("graph");
        let mut repo = Repository::create(&file, Durability::System).unwrap();
        let first = commit(&Store::new(), &[], &base(0.0)).unwrap();
        repo.publish("base", &first, &[]).unwrap();
        let store = repo.load(Verify::OnRead).unwrap();
        let sessions = Arc::new(Sessions::of(&mut repo, Bits, ROOMY).unwrap());
        let first = first.pin();
        Self {
            scratch,
            repo,
            store,
            sessions,
            first,
        }
    }
    fn db(&self) -> Connection {
        Connection::open(self.scratch.0.join("graph")).unwrap()
    }
    fn run(&self, sql: &str) {
        self.db().execute_batch(sql).unwrap();
    }
    fn evolution(&mut self, drift: u64) -> Evolution<Pupil> {
        let graph = Graph::open(&self.store, self.first).unwrap();
        let mut evolution = Evolution::new(drifting(drift), &graph, LIMITS).unwrap();
        for value in VALUES {
            let values = [(PROMPT, value), (WAITS, 1.0)];
            evolution.observe(&mut self.store, values).unwrap();
        }
        evolution.settle(&self.store).unwrap();
        evolution
    }
}
trait LastEntry {
    fn last_entry(&self) -> u64;
}
impl LastEntry for Log {
    fn last_entry(&self) -> u64 {
        self.entries().last().unwrap().number()
    }
}
fn drifting(drift: u64) -> Pupil {
    let ops = Pupil::default();
    ops.drift.store(drift, Relaxed);
    ops
}

fn commits(evolution: &Evolution<Pupil>) -> Vec<Option<Pin>> {
    let session = evolution.session();
    let ticks = (0..session.ticks()).map(|tick| session.revision_at(tick));
    ticks.chain([Some(session.revision())]).collect()
}
impl Desk {
    fn save_as(&mut self, name: &str, evolution: &mut Evolution<Pupil>) -> Result<(), Failed> {
        let sessions = self.sessions.clone();
        sessions.save_evolution(&mut self.repo, name, evolution)
    }
    /// What somebody does who is told to by [`Failed::Suspect`].
    fn forget(&mut self) {
        let sessions = self.sessions.clone();
        sessions.forget_results(&mut self.repo).unwrap();
    }
    fn open_as(&mut self, name: &str, options: Options) -> Evolution<Pupil> {
        self.store = self.repo.load(Verify::OnRead).unwrap();
        let (sessions, store) = (self.sessions.clone(), &mut self.store);
        let opened = sessions.open_evolution(&self.repo, name, drifting(0), store, options);
        opened.unwrap().unwrap()
    }
    /// Another evolution is saved and found to be wrong.
    fn refute(&mut self, name: &str) {
        let mut one = self.evolution(0);
        one.release(&self.store, 3).unwrap();
        one.session().operations().drift.store(WRONG, Relaxed);
        one.settle(&self.store).unwrap();
        self.save_as(name, &mut one).unwrap();
        let checkpoint = one.checkpoint(&self.store, &Bits).unwrap();
        let sessions = self.sessions.clone();
        sessions
            .save_evolution_checkpoint(&mut self.repo, name, &mut one, &checkpoint)
            .unwrap();
        let log = sessions.log(&self.repo, name).unwrap().unwrap();
        let mut store = self.repo.load(Verify::OnRead).unwrap();
        let entry = log.last_entry();
        let receipt = log
            .verify_evolution(entry, drifting(0), &Bits, &mut store, LIMITS, FREE)
            .unwrap();
        assert!(receipt.finding.is_some());
        assert_eq!(one.admit(&receipt), Ok(true));
        self.save_as(name, &mut one).unwrap();
    }
    /// One that learned from wrong results, saved, and then somebody finds out.
    fn misled(&mut self) -> Evolution<Pupil> {
        self.misled_by(WRONG)
    }
    fn misled_by(&mut self, drift: u64) -> Evolution<Pupil> {
        let mut misled = self.evolution(drift);
        self.save_as(NAME, &mut misled).unwrap();
        self.refute(OTHER);
        misled
    }
}
/// The occurrences that a tick has.
fn ids(evolution: &Evolution<Pupil>, store: &Store<'_>, tick: u64) -> Vec<u64> {
    let pin = evolution.session().revision_at(tick).unwrap();
    let graph = Graph::open(store, pin).unwrap();
    let has = |node: &u64| graph.occurrence(*node).unwrap().is_some();
    (1..2000).filter(has).collect()
}
/// Go on until nothing is left, which can be the case already.
fn learn_rest(desk: &mut Desk, evolution: &mut Evolution<Pupil>) {
    while !evolution
        .learn_again(&mut desk.store)
        .unwrap()
        .is_complete()
    {}
}
/// Learn again to the end, and count the calls.
fn learn(desk: &mut Desk, evolution: &mut Evolution<Pupil>) -> u64 {
    let mut done = 0;
    for calls in 1.. {
        let relearned = evolution.learn_again(&mut desk.store).unwrap();
        assert!(relearned.done > done, "a call without progress");
        done = relearned.done;
        if relearned.is_complete() {
            return calls;
        }
    }
    unreachable!()
}
/// Every restart finds the doubt again, whatever is done but learning everything again.
#[test]
fn doubt_outlives_every_restart() {
    let _alone = alone();
    let mut desk = Desk::new();
    drop(desk.misled());
    for _ in 0..3 {
        let mut opened = desk.open_as(NAME, LIMITS);
        assert_eq!(opened.trust(), Trust::Doubtful);
        let before = commits(&opened);
        let store = &mut desk.store;
        assert_eq!(opened.observe(store, []).unwrap_err(), Refusal::Doubtful);
        let refused = opened.intervene(store, 0, PROMPT, Some(0.75));
        assert_eq!(refused.unwrap_err(), Refusal::Doubtful);
        let refused = opened.withdraw(store, 0, PROMPT);
        assert_eq!(refused.unwrap_err(), Refusal::Doubtful);
        let refused = opened.rebase(store, desk.first);
        assert_eq!(refused.unwrap_err(), Refusal::Doubtful);
        assert!(commits(&opened) == before);
        desk.save_as(NAME, &mut opened).unwrap();
        assert_eq!(opened.trust(), Trust::Doubtful);
    }
}
/// A new evolution is told what was found before it began, or it is in doubt from its first
/// save on. Later is too late, since nobody knows what it took over by then.
#[test]
fn a_new_evolution_is_told_what_was_found_before() {
    let _alone = alone();
    let mut desk = Desk::new();
    desk.refute(OTHER);
    let sessions = desk.sessions.clone();
    for is_told in [true, false] {
        let graph = Graph::open(&desk.store, desk.first).unwrap();
        let mut new = Evolution::new(drifting(0), &graph, LIMITS).unwrap();
        if is_told {
            sessions.begin_evolution(&desk.repo, &mut new).unwrap();
        }
        let values = [(PROMPT, VALUES[0]), (WAITS, 1.0)];
        new.observe(&mut desk.store, values).unwrap();
        let late = sessions.begin_evolution(&desk.repo, &mut new).unwrap_err();
        let expected = Failed::from(Error::Unsupported);
        assert_eq!(late.to_string(), expected.to_string());

        let name = if is_told { "told" } else { "untold" };
        desk.save_as(name, &mut new).unwrap();
        let expected = match is_told {
            true => Trust::Unquestioned,
            false => Trust::Doubtful,
        };
        assert_eq!(new.trust(), expected);
        let mut opened = desk.open_as(name, LIMITS);
        assert_eq!(opened.trust(), expected);
        let change = opened.observe(&mut desk.store, values).map(drop);
        assert_eq!(change.is_ok(), is_told, "{change:?}");
    }
}
/// An operation that has to change needs a new version. The saved evolution does not open
/// under that. A new one that is told the log learns what is right, and finds nothing of
/// what the old one shared.
#[test]
fn an_operation_that_changes_needs_a_new_evolution() {
    let _alone = alone();
    let mut desk = Desk::new();
    let right = desk.evolution(0);
    let wrong = commits(&desk.misled());
    let changed = || Pupil {
        version: [8; 32],
        ..Pupil::default()
    };
    let sessions = desk.sessions.clone();
    desk.store = desk.repo.load(Verify::OnRead).unwrap();
    let opened = sessions.open_evolution(&desk.repo, NAME, changed(), &mut desk.store, LIMITS);
    let refused = opened.map(drop).unwrap_err().to_string();
    assert!(refused.contains("operations"), "{refused}");

    let log = sessions.log(&desk.repo, NAME).unwrap().unwrap();
    let graph = Graph::open(&desk.store, desk.first).unwrap();
    let mut new = Evolution::new(changed(), &graph, LIMITS).unwrap();
    sessions.begin_evolution(&desk.repo, &mut new).unwrap();
    let mut told = 0;
    for entry in log.entries() {
        if let Fact::Observe { values, .. } = entry.fact().unwrap() {
            let values = values.into_iter();
            let values = values.map(|(node, bytes)| (node, Bits.decode(bytes).unwrap()));
            new.observe(&mut desk.store, values).unwrap();
            told += 1;
        }
    }
    assert_eq!(told, VALUES.len());
    desk.save_as("new", &mut new).unwrap();
    assert_eq!(new.trust(), Trust::Unquestioned);
    assert!(commits(&new) == commits(&right) && commits(&new) != wrong);
}
/// What was learned again is what honest results teach. It counts from the save on that
/// completes it, also after a restart, and the old graphs keep a branch.
#[test]
fn learning_again_ends_the_doubt() {
    let _alone = alone();
    let mut desk = Desk::new();
    let right = desk.evolution(0);
    drop(desk.misled());
    let mut opened = desk.open_as(NAME, LIMITS);
    let wrong = commits(&opened);
    assert!(wrong != commits(&right), "nothing to mend");
    learn(&mut desk, &mut opened);
    let ticks = opened.session().ticks();
    assert_eq!(opened.trust(), Trust::Relearning { done: ticks, ticks });
    assert!(commits(&opened) == wrong, "counted before a save");
    desk.save_as(NAME, &mut opened).unwrap();
    assert_eq!(opened.trust(), Trust::Unquestioned);
    assert!(commits(&opened) == commits(&right));
    let heads = desk.repo.branches().unwrap();
    let kept = heads
        .iter()
        .filter(|(name, _)| name.starts_with("knotrail/replaced/"));
    assert_eq!(kept.count(), 1);

    let mut again = desk.open_as(NAME, LIMITS);
    assert_eq!(again.trust(), Trust::Unquestioned);
    assert!(commits(&again) == commits(&right));
    again.settle(&desk.store).unwrap();
    again.observe(&mut desk.store, []).unwrap();
    desk.save_as(NAME, &mut again).unwrap();
    assert_eq!(desk.open_as(NAME, LIMITS).trust(), Trust::Unquestioned);
    // What came later puts it in doubt again.
    desk.refute("third");
    assert_eq!(desk.open_as(NAME, LIMITS).trust(), Trust::Doubtful);
}
/// Without its row nothing says that it learned again, so it has to once more.
#[test]
fn a_lost_row_costs_learning_and_no_answer() {
    let _alone = alone();
    for harm in [
        "DROP TABLE knotrail_doubt",
        "DELETE FROM knotrail_doubt WHERE owner<>x''",
        "UPDATE knotrail_doubt SET digest=zeroblob(32)",
        "UPDATE knotrail_doubt SET content=x''",
    ] {
        let mut desk = Desk::new();
        let right = desk.evolution(0);
        drop(desk.misled());
        let mut opened = desk.open_as(NAME, LIMITS);
        learn(&mut desk, &mut opened);
        desk.save_as(NAME, &mut opened).unwrap();
        desk.run(harm);
        let mut opened = desk.open_as(NAME, LIMITS);
        assert_eq!(opened.trust(), Trust::Doubtful, "{harm}");
        learn(&mut desk, &mut opened);
        // Nobody can tell from whom the saved results are. What was learned waits.
        let refused = desk.save_as(NAME, &mut opened);
        assert!(
            matches!(refused, Err(Failed::Suspect)),
            "{harm}: {refused:?}"
        );
        desk.forget();
        desk.save_as(NAME, &mut opened).unwrap();
        assert!(
            commits(&desk.open_as(NAME, LIMITS)) == commits(&right),
            "{harm}"
        );
        assert_eq!(opened.trust(), Trust::Unquestioned, "{harm}");
    }
}
/// The database without a log beside it, and where the table of refutations lies in it.
fn ended(desk: &Desk) -> (std::ops::Range<usize>, Vec<u8>) {
    let db = desk.db();
    db.query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |_| Ok(()))
        .unwrap();
    let root = "SELECT rootpage FROM sqlite_schema WHERE name='knotrail_doubt'";
    let root: u32 = db.query_row(root, [], |r| r.get(0)).unwrap();
    let root = root as usize;
    let bytes = std::fs::read(desk.scratch.0.join("graph")).unwrap();
    ((root - 1) * 4096..root * 4096, bytes)
}
/// The page of the table is the one from before somebody was found to be wrong. It is whole, so
/// neither SQLite nor a backup sees that, and the copy has it. The logs say what it lacks, so
/// everything is as in a copy with the right page.
#[test]
fn a_backup_with_an_older_table_ends_no_doubt() {
    let _alone = alone();
    let mut begun = vec![];
    for is_older in [false, true] {
        let mut desk = Desk::new();
        let right = desk.evolution(0);
        let mut misled = desk.evolution(WRONG);
        desk.save_as(NAME, &mut misled).unwrap();
        let (page, before) = ended(&desk);
        desk.refute(OTHER);
        let (still, mut bytes) = ended(&desk);
        assert_eq!(page, still);
        assert!(bytes[page.clone()] != before[page.clone()]);
        if is_older {
            bytes[page.clone()].copy_from_slice(&before[page]);
        }
        let [damaged, to] = ["damaged", "copy"].map(|n| desk.scratch.0.join(n));
        std::fs::write(&damaged, bytes).unwrap();

        assert_eq!(Repository::check_file(&damaged).unwrap(), [""; 0]);
        let original = Repository::open(&damaged, Durability::System).unwrap();
        desk.repo = original.backup(&to).unwrap();
        desk.sessions = Arc::new(Sessions::of(&mut desk.repo, Bits, ROOMY).unwrap());
        for name in [NAME, OTHER] {
            assert_eq!(desk.open_as(name, LIMITS).trust(), Trust::Doubtful);
        }
        // A new one may take what others computed, and takes nothing that is wrong.
        let graph = Graph::open(&desk.store, desk.first).unwrap();
        let mut new = Evolution::new(drifting(0), &graph, LIMITS).unwrap();
        desk.save_as("new", &mut new).unwrap();
        let mut new = desk.open_as("new", LIMITS);
        begun.push(new.trust());
        if new.trust() != Trust::Unquestioned {
            learn_rest(&mut desk, &mut new);
            desk.save_as("new", &mut new).unwrap();
        }
        for value in VALUES {
            let values = [(PROMPT, value), (WAITS, 1.0)];
            new.observe(&mut desk.store, values).unwrap();
        }
        new.settle(&desk.store).unwrap();
        assert!(commits(&new) == commits(&right));
    }
    assert_eq!(begun[0], begun[1]);
}
/// The logs alone say which refutations there are, so the table is never the only one that
/// knows. Nothing takes an entry out of a log: learning again adds to it, and what refuted
/// the evolution stays before that. Whoever has not learned again is in doubt, whatever
/// becomes of the table.
#[test]
fn a_refutation_stays_in_its_log() {
    let _alone = alone();
    let mut desk = Desk::new();
    drop(desk.misled());
    let digests = |desk: &Desk| -> Vec<Pin> {
        let log = desk.sessions.log(&desk.repo, OTHER).unwrap().unwrap();
        log.entries().iter().map(|entry| entry.digest()).collect()
    };
    let before = digests(&desk);
    let mut refuted = desk.open_as(OTHER, LIMITS);
    learn(&mut desk, &mut refuted);
    desk.save_as(OTHER, &mut refuted).unwrap();
    assert_eq!(refuted.trust(), Trust::Unquestioned);
    assert_eq!(digests(&desk)[..before.len()], before);
    for harm in ["DELETE FROM knotrail_doubt", "DROP TABLE knotrail_doubt"] {
        desk.run(harm);
        for name in [NAME, OTHER] {
            assert_eq!(
                desk.open_as(name, LIMITS).trust(),
                Trust::Doubtful,
                "{harm}"
            );
        }
    }
    // Compaction and a backup keep the logs, and with them the doubt.
    desk.store = desk.repo.load(Verify::Now).unwrap();
    desk.repo.compact(&desk.store, &[], 1 << 20).unwrap();
    let scratch = Scratch::new();
    desk.repo = desk.repo.backup(&scratch.0.join("copy")).unwrap();
    desk.sessions = Arc::new(Sessions::of(&mut desk.repo, Bits, ROOMY).unwrap());
    assert_eq!(desk.open_as(NAME, LIMITS).trust(), Trust::Doubtful);
}
/// An evolution that is made again from its log is told of the refutation by its first save.
/// It stays in doubt, and no checkpoint from before counts, until it has learned again.
#[test]
fn one_made_from_its_log_is_in_doubt_once_it_is_saved() {
    let _alone = alone();
    for is_read in [false, true] {
        let mut desk = Desk::new();
        let right = desk.evolution(0);
        let mut misled = desk.evolution(WRONG);
        desk.save_as(NAME, &mut misled).unwrap();
        // Its checkpoint is verified with the operations that were wrong.
        let sessions = desk.sessions.clone();
        let checkpoint = misled.checkpoint(&desk.store, &Bits).unwrap();
        sessions
            .save_evolution_checkpoint(&mut desk.repo, NAME, &mut misled, &checkpoint)
            .unwrap();
        let log = sessions.log(&desk.repo, NAME).unwrap().unwrap();
        let mut store = desk.repo.load(Verify::OnRead).unwrap();
        let entry = log.last_entry();
        let receipt = log
            .verify_evolution(entry, drifting(WRONG), &Bits, &mut store, LIMITS, FREE)
            .unwrap();
        assert_eq!(receipt.finding, None);
        assert_eq!(misled.admit(&receipt), Ok(true));
        desk.save_as(NAME, &mut misled).unwrap();
        drop(misled);
        // Read before anybody knows, so that following it goes on from the checkpoint.
        let log = sessions.log(&desk.repo, NAME).unwrap().unwrap();
        desk.refute(OTHER);
        let log = match is_read {
            false => log,
            true => {
                let entries = log.entries().iter();
                let entries = entries.map(|e| (e.as_bytes().to_vec(), e.digest()));
                Log::read(entries).unwrap()
            }
        };
        let counts = |evolution: &Evolution<Pupil>| {
            let all = evolution.session().checkpoints();
            all.iter().filter(|s| s.has_authority()).count()
        };
        desk.store = desk.repo.load(Verify::OnRead).unwrap();
        // Without the rows of its ticks nobody compares what it learned.
        let ops = drifting(WRONG);
        let made = log.evolution(ops, &Bits, &mut desk.store, LIMITS, FREE);
        let mut made = made.unwrap();
        made.session().operations().drift.store(0, Relaxed);
        for _ in 0..2 {
            desk.save_as(NAME, &mut made).unwrap();
            assert_eq!((made.trust(), counts(&made)), (Trust::Doubtful, 0));
            let opened = desk.open_as(NAME, LIMITS);
            assert_eq!((opened.trust(), counts(&opened)), (Trust::Doubtful, 0));
        }
        learn(&mut desk, &mut made);
        desk.save_as(NAME, &mut made).unwrap();
        let opened = desk.open_as(NAME, LIMITS);
        for evolution in [&made, &opened] {
            assert_eq!(
                (evolution.trust(), counts(evolution)),
                (Trust::Unquestioned, 0)
            );
            assert!(commits(evolution) == commits(&right), "read {is_read}");
        }
    }
}
/// The list is lost and no log names a refutation, but a session has a row, which is only
/// written after one. So nobody can say that there was none.
#[test]
fn a_row_of_a_session_contradicts_an_empty_list() {
    let _alone = alone();
    let mut desk = Desk::new();
    let mut evolution = desk.evolution(0);
    desk.save_as(NAME, &mut evolution).unwrap();
    drop(evolution);
    desk.run("DELETE FROM knotrail_doubt");
    assert_eq!(desk.open_as(NAME, LIMITS).trust(), Trust::Unquestioned);
    desk.run("INSERT INTO knotrail_doubt VALUES(randomblob(32),x'00',zeroblob(32))");
    assert_eq!(desk.open_as(NAME, LIMITS).trust(), Trust::Doubtful);
}
/// A log from an older copy lacks a refutation, and the list that named it is lost, but not
/// the row of a session. Nobody can say then what was refuted, so nothing in that file
/// becomes valid again. What the log was told makes the right graphs in a new repository.
#[test]
fn what_no_list_and_no_log_names_ends_no_doubt() {
    let _alone = alone();
    let mut desk = Desk::new();
    let right = commits(&desk.evolution(0));
    let mut misled = desk.evolution(WRONG);
    desk.save_as(NAME, &mut misled).unwrap();
    desk.run(
        "DELETE FROM knotrail_doubt;
         INSERT INTO knotrail_doubt VALUES(zeroblob(32),x'00',zeroblob(32))",
    );
    let mut opened = desk.open_as(NAME, LIMITS);
    assert_eq!(opened.trust(), Trust::Doubtful);
    let refused = desk.save_as(NAME, &mut opened);
    assert!(matches!(refused, Err(Failed::Suspect)), "{refused:?}");
    desk.forget();
    for _ in 0..2 {
        learn_rest(&mut desk, &mut opened);
        let refused = desk.save_as(NAME, &mut opened);
        assert!(matches!(refused, Err(Failed::Refuted)), "{refused:?}");
        assert_ne!(opened.trust(), Trust::Unquestioned);
        opened = desk.open_as(NAME, LIMITS);
        assert_eq!(opened.trust(), Trust::Doubtful);
    }
    // A new one here would be in doubt as well, and is told so before it begins.
    let sessions = desk.sessions.clone();
    let graph = Graph::open(&desk.store, desk.first).unwrap();
    let mut new = Evolution::new(drifting(0), &graph, LIMITS).unwrap();
    let begun = sessions.begin_evolution(&desk.repo, &mut new);
    assert!(matches!(begun, Err(Failed::Refuted)), "{begun:?}");
    let values = [(PROMPT, VALUES[0]), (WAITS, 1.0)];
    new.observe(&mut desk.store, values).unwrap();
    desk.save_as("new", &mut new).unwrap();
    assert_eq!(new.trust(), Trust::Doubtful);

    let mut there = Desk::new();
    let mut again = there.evolution(0);
    there.save_as(NAME, &mut again).unwrap();
    let again = there.open_as(NAME, LIMITS);
    assert_eq!(again.trust(), Trust::Unquestioned);
    assert!(commits(&again) == right);
}
/// A row of a session that is damaged says nothing about a refutation, and there was none
/// here. So the next save and the beginning of an evolution both name the damage.
#[test]
fn a_damaged_session_is_not_called_a_refutation() {
    let _alone = alone();
    for harm in [
        "SET digest=zeroblob(32)",
        "SET name='mine'",
        "SET content=x'00'",
    ] {
        let mut desk = Desk::new();
        let mut evolution = desk.evolution(0);
        desk.save_as(NAME, &mut evolution).unwrap();
        // While the list is there, it says that nothing was refuted.
        desk.run(&format!(
            "DELETE FROM knotrail_doubt; UPDATE knotrail_session {harm}"
        ));
        let sessions = desk.sessions.clone();
        let graph = Graph::open(&desk.store, desk.first).unwrap();
        let mut new = Evolution::new(drifting(0), &graph, LIMITS).unwrap();
        let begun = sessions.begin_evolution(&desk.repo, &mut new).unwrap_err();
        let is_named = matches!(begun, Failed::Store(Failure::Damaged(Damage::Sessions)));
        assert!(is_named, "{harm}: {begun:?}");
        // A save does not read what another row says, but it reads the list of them.
        if !harm.contains("content") {
            let saved = desk.save_as("new", &mut new).unwrap_err();
            assert_eq!(saved.to_string(), begun.to_string(), "{harm}");
        }
    }
}
/// A program that ends in the middle forgets what it learned, and not the doubt.
#[test]
fn a_restart_in_the_middle_leaves_the_doubt() {
    let _alone = alone();
    let mut desk = Desk::new();
    drop(desk.misled());
    let mut opened = desk.open_as(NAME, LIMITS);
    let wrong = commits(&opened);
    learn(&mut desk, &mut opened);
    drop(opened);
    let opened = desk.open_as(NAME, LIMITS);
    assert_eq!(opened.trust(), Trust::Doubtful);
    assert!(commits(&opened) == wrong);
}
/// Somebody finds another wrong result before the save that completes it. That save
/// writes nothing, and learning again starts over.
#[test]
fn a_refutation_meanwhile_starts_it_over() {
    let _alone = alone();
    let mut desk = Desk::new();
    let right = desk.evolution(0);
    drop(desk.misled());
    let mut opened = desk.open_as(NAME, LIMITS);
    let store = &desk.store;
    let amend = [(0, PROMPT, Amend::Replace(Some(0.75)))];
    opened.begin_again(store, None, amend).unwrap();
    learn(&mut desk, &mut opened);
    let wrong = commits(&opened);
    desk.refute("third");
    let refused = desk.save_as(NAME, &mut opened);
    assert!(matches!(refused, Err(Failed::Refuted)), "{refused:?}");
    assert!(commits(&opened) == wrong);
    let ticks = opened.session().ticks();
    assert_eq!(opened.trust(), Trust::Relearning { done: 0, ticks });
    // The correction is still among what is learned again.
    learn(&mut desk, &mut opened);
    desk.save_as(NAME, &mut opened).unwrap();
    let mut right = right;
    right
        .intervene(&mut desk.store, 0, PROMPT, Some(0.75))
        .unwrap();
    assert!(commits(&opened) == commits(&right));
    assert_eq!(desk.open_as(NAME, LIMITS).trust(), Trust::Unquestioned);
}
/// A repository in which nothing was refuted has nothing to doubt.
#[test]
fn nothing_is_doubted_without_a_refutation() {
    let _alone = alone();
    let mut desk = Desk::new();
    let mut one = desk.evolution(0);
    desk.save_as(NAME, &mut one).unwrap();
    let mut opened = desk.open_as(NAME, LIMITS);
    assert_eq!(opened.trust(), Trust::Unquestioned);
    let refused = opened.learn_again(&mut desk.store).unwrap_err();
    assert_eq!(refused, Refusal::Graph(Error::Unsupported));
    opened.observe(&mut desk.store, []).unwrap();
}
/// Every call goes on where the last one ended. If not even one tick fits, it is refused
/// by what was too little, and nothing changes. How many calls it takes changes no graph.
#[test]
fn learning_again_makes_progress_or_says_what_was_too_little() {
    let _alone = alone();
    let mut desk = Desk::new();
    let right = desk.evolution(0);
    drop(desk.misled());
    let (mut refused, mut in_parts, mut at_once) = (0, 0, 0);
    for operations in 1.. {
        let mut opened = desk.open_as(NAME, LIMITS);
        let wrong = commits(&opened);
        opened.change_options(|options| {
            options.budget.logical = Work {
                operations,
                ..Work::UNLIMITED
            }
        });
        let ticks = opened.session().ticks();
        let (mut done, mut calls) = (0, 0);
        while done < ticks {
            let before = opened.trust();
            match opened.learn_again(&mut desk.store) {
                Ok(relearned) => {
                    assert!(relearned.done > done, "{operations}");
                    done = relearned.done;
                    calls += 1;
                }
                Err(refusal) => {
                    let Refusal::NoProgress { tick, needs, .. } = refusal else {
                        panic!("{refusal}");
                    };
                    assert_eq!(tick, Some(done));
                    assert!(needs.operations > operations);
                    if calls > 0 {
                        assert_eq!(opened.trust(), before);
                    }
                    break;
                }
            }
            assert!(commits(&opened) == wrong);
        }
        if done < ticks {
            assert!(commits(&opened) == wrong);
            refused += 1;
            continue;
        }
        if calls > 1 {
            in_parts += 1;
        }
        // Another call after that does nothing.
        assert!(opened.learn_again(&mut desk.store).unwrap().is_complete());
        if calls == 1 {
            at_once += 1;
            desk.save_as(NAME, &mut opened).unwrap();
            assert!(commits(&opened) == commits(&right));
            break;
        }
    }
    assert!(
        refused > 0 && in_parts > 0 && at_once == 1,
        "{refused}, {in_parts}"
    );
}
/// An older version goes on with a session and knows nothing of its row. What the row
/// says holds for the entry that it names and for no later one.
#[test]
fn a_row_says_nothing_about_what_was_saved_without_it() {
    let _alone = alone();
    let mut desk = Desk::new();
    drop(desk.misled());
    let mut opened = desk.open_as(NAME, LIMITS);
    learn(&mut desk, &mut opened);
    desk.save_as(NAME, &mut opened).unwrap();
    desk.run("CREATE TABLE kept AS SELECT * FROM knotrail_doubt WHERE owner<>x''");
    opened.observe(&mut desk.store, []).unwrap();
    desk.save_as(NAME, &mut opened).unwrap();
    assert_eq!(desk.open_as(NAME, LIMITS).trust(), Trust::Unquestioned);
    desk.run("INSERT OR REPLACE INTO knotrail_doubt SELECT * FROM kept; DROP TABLE kept");
    assert_eq!(desk.open_as(NAME, LIMITS).trust(), Trust::Doubtful);
}
/// Somebody else finds a wrong result while this one runs and saves nothing. It hears of
/// that where it looks for a result. The call is right, since it uses nothing from there,
/// and the next change is refused.
#[test]
fn a_running_evolution_hears_of_a_refutation_without_a_save() {
    let _alone = alone();
    let mut desk = Desk::new();
    let mut misled = desk.evolution(WRONG);
    desk.save_as(NAME, &mut misled).unwrap();
    let mut opened = desk.open_as(NAME, LIMITS);
    opened.observe(&mut desk.store, [(PROMPT, 0.625)]).unwrap();
    assert_eq!(opened.trust(), Trust::Unquestioned);
    desk.refute(OTHER);
    assert_eq!(
        opened.trust(),
        Trust::Unquestioned,
        "nobody has told it yet"
    );
    opened.observe(&mut desk.store, [(PROMPT, 0.875)]).unwrap();
    assert_eq!(opened.trust(), Trust::Doubtful);
    let before = commits(&opened);
    let refused = opened.observe(&mut desk.store, []).unwrap_err();
    assert_eq!(refused, Refusal::Doubtful);
    assert!(commits(&opened) == before);
    learn(&mut desk, &mut opened);
    // The save that completes it has to be told first which refutations there are.
    while opened.trust() != Trust::Unquestioned {
        match desk.save_as(NAME, &mut opened) {
            Ok(()) => assert_eq!(opened.trust(), Trust::Unquestioned),
            Err(Failed::Refuted | Failed::Superseded) => {
                _ = opened.learn_again(&mut desk.store);
            }
            Err(failed) => panic!("{failed}"),
        }
    }
    let mut right = desk.evolution(0);
    for value in [0.625, 0.875] {
        right.observe(&mut desk.store, [(PROMPT, value)]).unwrap();
    }
    assert!(commits(&opened) == commits(&right));
}
/// The log still has what was learned wrongly, before the entry with which everything was
/// learned again. Whoever has to follow it, because rows are lost, gets the right graphs.
#[test]
fn the_log_can_be_followed_after_learning_again() {
    let _alone = alone();
    for corrected in [None, Some(PROMPT)] {
        let mut desk = Desk::new();
        let mut right = desk.evolution(0);
        drop(desk.misled());
        let mut opened = desk.open_as(NAME, LIMITS);
        let amend = corrected.map(|node| (0, node, Amend::Replace(Some(0.75))));
        opened.begin_again(&desk.store, None, amend).unwrap();
        learn(&mut desk, &mut opened);
        desk.save_as(NAME, &mut opened).unwrap();
        if let Some(node) = corrected {
            right
                .intervene(&mut desk.store, 0, node, Some(0.75))
                .unwrap();
        }
        assert!(commits(&opened) == commits(&right));
        let log = desk.sessions.log(&desk.repo, NAME).unwrap().unwrap();
        let mut store = desk.repo.load(Verify::OnRead).unwrap();
        let made = log.evolution(drifting(0), &Bits, &mut store, LIMITS, FREE);
        let made = made.unwrap_or_else(|unmade| panic!("{corrected:?}: {unmade}"));
        assert!(commits(&made) == commits(&right), "{corrected:?}");
        desk.run("DELETE FROM knotrail_tick");
        let opened = desk.open_as(NAME, LIMITS);
        assert!(commits(&opened) == commits(&right), "{corrected:?}");
    }
}
/// The log names a correction before everything is learned again, on the graphs from
/// before. So one of an occurrence that these do not have has to wait until it is done.
#[test]
fn a_correction_on_the_graphs_to_come_has_to_wait() {
    let _alone = alone();
    let mut tried = 0;
    for drift in 1..8 {
        let mut desk = Desk::new();
        let mut right = desk.evolution(0);
        drop(desk.misled_by(drift));
        let mut opened = desk.open_as(NAME, LIMITS);
        let only = (0..4).find_map(|tick| {
            let wrong = ids(&opened, &desk.store, tick);
            let mut right = ids(&right, &desk.store, tick).into_iter();
            Some((tick, right.find(|id| !wrong.contains(id))?))
        });
        let Some((tick, node)) = only else {
            continue;
        };
        tried += 1;
        let amend = [(tick, node, Amend::Replace(Some(0.75)))];
        let refused = opened.begin_again(&desk.store, None, amend).unwrap_err();
        assert_eq!(refused, Absent::Occurrence { node, tick }.into());
        opened.begin_again(&desk.store, None, []).unwrap();
        learn(&mut desk, &mut opened);
        desk.save_as(NAME, &mut opened).unwrap();
        for evolution in [&mut opened, &mut right] {
            evolution
                .intervene(&mut desk.store, tick, node, Some(0.75))
                .unwrap();
        }
        assert!(commits(&opened) == commits(&right));
    }
    assert!(tried > 0, "every wrong graph has all occurrences");
}
impl Desk {
    /// The logs with a refutation that the row of the repository lists.
    fn listed(&self) -> usize {
        let row = "SELECT content FROM knotrail_doubt WHERE owner=x''";
        let row = self.db().query_row(row, [], |r| r.get::<_, Vec<u8>>(0));
        let row = row.unwrap();
        // The digest of the sessions, and that of the results if there are any.
        let rest = row.len() - if row[32] == 0 { 33 } else { 65 };
        assert_eq!(rest % 80, 0);
        rest / 80
    }
    fn audited(&self, name: &str) -> Result<Serving, Failed> {
        let mut db = self.db();
        let tx = db.transaction().unwrap();
        tables::audit(&tx, &self.repo.lineage(), name)
    }
}
/// SQLite cannot read a page of the table. It is as in v0.9.0 with a page of
/// `knotrail_derived`: every save is refused with what SQLite says and changes nothing, and
/// so is `forget_results`. Whoever only reads asks the logs, and the doubt stays.
/// Unlike there, a recovery does without the table and makes it again.
#[test]
fn a_page_of_the_table_that_cannot_be_read_ends_no_doubt() {
    let _alone = alone();
    // Where in the page: its kind, the number of its cells, and where the first one is.
    for at in [0, 3, 8] {
        let mut desk = Desk::new();
        let right = desk.evolution(0);
        drop(desk.misled());
        desk.refute("third");
        assert_eq!(desk.listed(), 2);
        let mut opened = desk.open_as(NAME, LIMITS);
        learn(&mut desk, &mut opened);
        desk.save_as(NAME, &mut opened).unwrap();
        drop(opened);
        let db = desk.db();
        let ask = |sql: &str| db.query_row(sql, [], |r| r.get::<_, i64>(0)).unwrap();
        let size = ask("PRAGMA page_size");
        let page = ask("SELECT rootpage FROM sqlite_schema WHERE name='knotrail_doubt'");
        assert_eq!(ask("PRAGMA wal_checkpoint(TRUNCATE)"), 0);
        drop(db);
        let path = desk.scratch.0.join("graph");
        let mut bytes = std::fs::read(&path).unwrap();
        let start = ((page - 1) * size) as usize + at;
        bytes[start..start + 2].iter_mut().for_each(|b| *b ^= 0x7f);
        std::fs::write(&path, bytes).unwrap();

        let same = |desk: &mut Desk| {
            desk.repo = Repository::open(&path, Durability::System).unwrap();
            desk.sessions = Arc::new(Sessions::of(&mut desk.repo, Bits, ROOMY).unwrap());
        };
        same(&mut desk);
        let mut opened = desk.open_as(NAME, LIMITS);
        // In the last case SQLite finds the row of the session and not that of the
        // repository. The logs still say which refutations there are, and it knows them all.
        let is_lost = at != 8;
        let trust = [Trust::Unquestioned, Trust::Doubtful][usize::from(is_lost)];
        assert_eq!(opened.trust(), trust, "{at}");
        // An audit says what is wrong, and the log can be read by itself.
        let found = desk.audited(NAME).unwrap_err();
        assert!(matches!(&found, Failed::File(_)), "{at}: {found:?}");
        let log = desk.sessions.log(&desk.repo, NAME).unwrap().unwrap();
        assert!(log.entries().len() > VALUES.len());
        if is_lost {
            learn(&mut desk, &mut opened);
        } else {
            opened.intervene(&mut desk.store, 0, PROMPT, None).unwrap();
        }
        let entries = |desk: &Desk| {
            let count = "SELECT count(*) FROM knotrail_log";
            let count = desk.db().query_row(count, [], |r| r.get::<_, i64>(0));
            count.unwrap()
        };
        let before = entries(&desk);
        for _ in 0..2 {
            let refused = desk.save_as(NAME, &mut opened).unwrap_err();
            assert!(matches!(&refused, Failed::File(_)), "{at}: {refused:?}");
            assert!(refused.to_string().contains("Repository::recover"));
        }
        same(&mut desk);
        let sessions = desk.sessions.clone();
        let refused = sessions.forget_results(&mut desk.repo).unwrap_err();
        assert!(matches!(refused, Failed::File(_)), "{at}: {refused:?}");
        assert_eq!(entries(&desk), before);
        if is_lost {
            // What was learned is still here.
            assert!(commits(&opened) == commits(&right));
        }

        let to = desk.scratch.0.join("recovered");
        let (_, recovered) = Repository::recover(&path, &to).unwrap();
        assert!(recovered.doubt_again, "{at}");
        std::fs::rename(&to, &path).unwrap();
        for rest in ["graph-wal", "graph-shm"] {
            _ = std::fs::remove_file(desk.scratch.0.join(rest));
        }
        same(&mut desk);
        assert_eq!(Repository::check_file(&path).unwrap(), Vec::<String>::new());
        assert_eq!(desk.listed(), 2, "{at}");
        let mut opened = desk.open_as(NAME, LIMITS);
        assert_eq!(opened.trust(), Trust::Doubtful, "{at}");
        learn(&mut desk, &mut opened);
        desk.save_as(NAME, &mut opened).unwrap();
        assert!(commits(&opened) == commits(&right));
        drop(opened);
        // Until a save it lacks the results, as after every recovery.
        assert!(desk.audited(NAME).unwrap().lost.is_empty());
        assert_eq!(desk.open_as(NAME, LIMITS).trust(), Trust::Unquestioned);
    }
}
/// Graphs that are learned again while a session is opened find shared results also after
/// a refutation, once somebody vouches for them.
#[test]
fn opening_uses_shared_results_after_a_refutation() {
    let _alone = alone();
    let mut spent = vec![];
    for is_refuted in [false, true] {
        let mut desk = Desk::new();
        let mut one = desk.evolution(0);
        desk.save_as(NAME, &mut one).unwrap();
        if is_refuted {
            desk.refute(OTHER);
        }
        let mut opened = desk.open_as(NAME, LIMITS);
        if is_refuted {
            learn(&mut desk, &mut opened);
        }
        opened.settle(&desk.store).unwrap();
        desk.save_as(NAME, &mut opened).unwrap();
        desk.run("DELETE FROM knotrail_tick");
        let opened = desk.open_as(NAME, LIMITS);
        spent.push(opened.session().spent().physical);
        assert!(commits(&opened) == commits(&one));
    }
    assert_eq!(spent[0], spent[1]);
    assert!(spent[0].edits > 0, "nothing was learned again");
    assert_eq!(spent[0].operations, 0);
}
/// What was wrong before everything was learned again says nothing about a checkpoint from
/// after it, although the log still has it and one from before it was verified.
#[test]
fn a_cured_evolution_is_not_refuted_again() {
    let _alone = alone();
    let mut desk = Desk::new();
    let right = desk.evolution(0);
    let graph = Graph::open(&desk.store, desk.first).unwrap();
    let mut one = Evolution::new(drifting(0), &graph, LIMITS).unwrap();
    let sessions = desk.sessions.clone();
    // Others go on from a checkpoint only once it was verified.
    let keep = |desk: &mut Desk, one: &mut Evolution<Pupil>| {
        one.settle(&desk.store).unwrap();
        desk.save_as(NAME, one).unwrap();
        let checkpoint = one.whole_checkpoint(&desk.store, &Bits).unwrap();
        sessions
            .save_evolution_checkpoint(&mut desk.repo, NAME, one, &checkpoint)
            .unwrap();
        let log = sessions.log(&desk.repo, NAME).unwrap().unwrap();
        let mut store = desk.repo.load(Verify::OnRead).unwrap();
        let entry = log.last_entry();
        let receipt = log
            .verify_evolution(entry, drifting(0), &Bits, &mut store, LIMITS, FREE)
            .unwrap();
        assert_eq!(receipt.finding, None);
        assert_eq!(one.admit(&receipt), Ok(true));
        desk.save_as(NAME, one).unwrap();
    };
    for (tick, value) in VALUES.into_iter().enumerate() {
        if tick == 2 {
            keep(&mut desk, &mut one);
            one.session().operations().drift.store(WRONG, Relaxed);
        }
        let values = [(PROMPT, value), (WAITS, 1.0)];
        one.observe(&mut desk.store, values).unwrap();
    }
    one.settle(&desk.store).unwrap();
    desk.save_as(NAME, &mut one).unwrap();
    assert!(commits(&one) != commits(&right));
    desk.refute(OTHER);
    let mut one = desk.open_as(NAME, LIMITS);
    learn(&mut desk, &mut one);
    desk.save_as(NAME, &mut one).unwrap();
    assert!(commits(&one) == commits(&right));
    keep(&mut desk, &mut one);
}
/// Evidence that only wrong graphs had a place for, and then a rebase that was wrong too. An
/// honest check cannot learn from it, and says so in a receipt.
#[test]
fn evidence_that_only_a_wrong_graph_accepts_is_a_finding() {
    let _alone = alone();
    let mut tried = 0;
    for drift in 1..8 {
        let mut desk = Desk::new();
        let right = desk.evolution(0);
        let mut wrong = desk.evolution(drift);
        let only = (0..4).find_map(|tick| {
            let there = ids(&right, &desk.store, tick);
            let mut here = ids(&wrong, &desk.store, tick).into_iter();
            Some((tick, here.find(|id| !there.contains(id))?))
        });
        let Some((tick, node)) = only else {
            continue;
        };
        tried += 1;
        let (store, first) = (&mut desk.store, desk.first);
        wrong.intervene(store, tick, node, Some(0.75)).unwrap();
        wrong.rebase(store, first).unwrap();
        wrong.settle(store).unwrap();
        desk.save_as(NAME, &mut wrong).unwrap();
        let checkpoint = wrong.checkpoint(&desk.store, &Bits).unwrap();
        let sessions = desk.sessions.clone();
        sessions
            .save_evolution_checkpoint(&mut desk.repo, NAME, &mut wrong, &checkpoint)
            .unwrap();
        let log = sessions.log(&desk.repo, NAME).unwrap().unwrap();
        let mut store = desk.repo.load(Verify::OnRead).unwrap();
        let entry = log.last_entry();
        let receipt = log.verify_evolution(entry, drifting(0), &Bits, &mut store, LIMITS, FREE);
        let receipt = receipt.unwrap();
        assert_eq!(receipt.finding, Some(Finding::Result { tick, node }));
        assert_eq!(wrong.admit(&receipt), Ok(true));
        desk.save_as(NAME, &mut wrong).unwrap();
        assert_eq!(desk.open_as(NAME, LIMITS).trust(), Trust::Doubtful);
        // Nobody goes on from the log as if nothing were wrong.
        let mut store = desk.repo.load(Verify::OnRead).unwrap();
        let made = log.evolution(drifting(0), &Bits, &mut store, LIMITS, FREE);
        assert!(made.is_err());
    }
    assert!(tried > 0, "no wrong graph has an occurrence of its own");
}
/// The consumer panics at any of its calls while learning again begins or goes on. The
/// evolution is as before, and what is saved then is all of it.
#[test]
fn a_panic_while_learning_again_loses_nothing() {
    let _alone = alone();
    let mut desk = Desk::new();
    let right = desk.evolution(0);
    drop(desk.misled());
    let mut opened = desk.open_as(NAME, LIMITS);
    let (before, ticks) = (commits(&opened), opened.session().ticks());
    let mut burnt = 0;
    loop {
        opened.session().operations().burn_after(Some(burnt));
        let run = AssertUnwindSafe(|| opened.learn_again(&mut desk.store).map(drop));
        let run = catch_unwind(run);
        opened.session().operations().burn_after(None);
        assert_eq!(opened.session().ticks(), ticks, "after {burnt} calls");
        assert!(commits(&opened) == before, "after {burnt} calls");
        // It is still the one that was saved, so no other name takes it.
        let other = desk.save_as("new", &mut opened);
        assert!(other.is_err(), "a second name after {burnt} calls");
        if run.is_ok() {
            break;
        }
        if burnt % 8 == 0 {
            desk.save_as(NAME, &mut opened).unwrap();
            let again = desk.open_as(NAME, LIMITS);
            assert!(commits(&again) == before, "saved after {burnt} calls");
            assert_eq!(again.trust(), Trust::Doubtful);
            opened = again;
        }
        burnt += 1;
    }
    assert!(burnt > 8, "only {burnt} calls");
    learn_rest(&mut desk, &mut opened);
    desk.save_as(NAME, &mut opened).unwrap();
    assert!(commits(&opened) == commits(&right));
}
/// Something was not saved yet, and a result is refuted before the save that should
/// complete it. That is saved, and the caller hears that nothing was completed.
#[test]
fn a_save_that_cannot_complete_says_so() {
    let _alone = alone();
    let mut desk = Desk::new();
    let mut right = desk.evolution(0);
    desk.refute(OTHER);
    let mut one = desk.evolution(0);
    // Its first save makes it doubtful, since nobody told it of the refutation.
    desk.save_as(NAME, &mut one).unwrap();
    assert_eq!(one.trust(), Trust::Doubtful);
    learn(&mut desk, &mut one);
    let checkpoint = one.checkpoint(&desk.store, &Bits).unwrap();
    drop(checkpoint);
    assert!(one.session().unsaved() > 0);
    desk.refute("third");
    let said = desk.save_as(NAME, &mut one);
    assert!(matches!(said, Err(Failed::Superseded)), "{said:?}");
    assert_eq!(one.session().unsaved(), 0);
    // It is said once. After that a save is a save.
    desk.save_as(NAME, &mut one).unwrap();
    learn(&mut desk, &mut one);
    desk.save_as(NAME, &mut one).unwrap();
    assert_eq!(one.trust(), Trust::Unquestioned);
    right.settle(&desk.store).unwrap();
    assert!(commits(&one) == commits(&right));
}
/// Somebody has a branch of the name under which the old graphs are kept.
#[test]
fn a_taken_name_does_not_stop_completing() {
    let _alone = alone();
    let mut desk = Desk::new();
    drop(desk.misled());
    let copy = desk.scratch.0.join("copy");
    desk.repo.backup(&copy).unwrap();
    let mut opened = desk.open_as(NAME, LIMITS);
    let old = opened.session().revision();
    learn(&mut desk, &mut opened);
    desk.save_as(NAME, &mut opened).unwrap();
    let is_kept = |name: &String| name.starts_with("knotrail/replaced/");
    let tip = |desk: &Desk, name: &str| desk.repo.head(name).unwrap();
    let heads = desk.repo.branches().unwrap();
    let mut names = heads.into_iter().map(|(name, _)| name);
    let name = names.find(is_kept).unwrap();

    desk.repo = Repository::open(&copy, Durability::System).unwrap();
    desk.sessions = Arc::new(Sessions::of(&mut desk.repo, Bits, ROOMY).unwrap());
    desk.repo.branch(&name, "base").unwrap();
    let mut opened = desk.open_as(NAME, LIMITS);
    learn(&mut desk, &mut opened);
    desk.save_as(NAME, &mut opened).unwrap();
    assert_eq!(opened.trust(), Trust::Unquestioned);
    assert_eq!(tip(&desk, &name), Some(desk.first));
    assert_eq!(tip(&desk, &format!("{name}/2")), Some(old));
}
/// With what a refusal says that is needed, the next call comes further, until all is
/// learned. So nobody has to guess, whatever it was that was too little.
#[test]
fn what_is_needed_is_enough_to_go_on() {
    let _alone = alone();
    let mut desk = Desk::new();
    let right = desk.evolution(0);
    drop(desk.misled());
    let copy = desk.scratch.0.join("copy");
    desk.repo.backup(&copy).unwrap();
    let only = |resource, most| {
        let mut work = Work::UNLIMITED;
        match resource {
            Resource::Operations => work.operations = most,
            Resource::Reads => work.reads = most,
            Resource::Cost => work.cost = most,
            Resource::Bytes => work.bytes = most,
            Resource::Edits => work.edits = most,
            _ => unreachable!(),
        }
        work
    };
    let resources = [
        Resource::Operations,
        Resource::Reads,
        Resource::Cost,
        Resource::Bytes,
        Resource::Edits,
    ];
    let mut refusals = [0; 3];
    for (index, asked) in [Measure::Pass, Measure::Logical, Measure::Physical]
        .into_iter()
        .enumerate()
    {
        for resource in resources {
            if asked == Measure::Pass && resource != Resource::Operations {
                continue;
            }
            let mut opened = desk.open_as(NAME, LIMITS);
            let (mut most, mut before) = (0, 0);
            loop {
                opened.change_options(|options| match asked {
                    Measure::Pass => options.operations = most as usize,
                    Measure::Logical => options.budget.logical = only(resource, most),
                    _ => options.budget.physical = only(resource, most),
                });
                match opened.learn_again(&mut desk.store) {
                    Ok(relearned) if relearned.is_complete() => break,
                    Ok(_) => {}
                    Err(Refusal::NoProgress {
                        measure,
                        resource: named,
                        needs,
                        allowed,
                        tick,
                    }) => {
                        assert_eq!((measure, named), (asked, resource));
                        assert_eq!(allowed.of(resource), most);
                        assert!(needs.of(resource) > most, "{asked} {resource}");
                        if tick.is_none() {
                            before += 1;
                        }
                        most = needs.of(resource);
                        refusals[index] += 1;
                    }
                    Err(refusal) => panic!("{asked} {resource}: {refusal}"),
                }
            }
            // To begin takes a known number of looks and nothing else.
            let is_looking = (asked, resource) == (Measure::Physical, Resource::Reads);
            assert_eq!(before, u32::from(is_looking), "{asked} {resource}");
            opened.change_options(|options| *options = LIMITS);
            desk.save_as(NAME, &mut opened).unwrap();
            assert!(commits(&opened) == commits(&right), "{asked} {resource}");
            desk.repo = Repository::open(&copy, Durability::System).unwrap();
            let next = desk.scratch.0.join(format!("{asked}-{resource}"));
            desk.repo.backup(&next).unwrap();
            desk.repo = Repository::open(&next, Durability::System).unwrap();
            desk.sessions = Arc::new(Sessions::of(&mut desk.repo, Bits, ROOMY).unwrap());
        }
    }
    assert!(refusals.iter().all(|times| *times > 0), "{refusals:?}");
}
