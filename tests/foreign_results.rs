#![cfg(all(feature = "compute", feature = "sqlite"))]
//! Results that v0.9.0 wrote after somebody was found to be wrong. It does not know of the
//! table of refutations, so nobody compared them, and no later save may vouch for them.
//!
//! `tests/data/foreign-0.9.0.db` was made by this file, which compiles with v0.9.0 too:
//! `FILE=... STAGE=1 cargo test --all-features --test foreign_results -- --ignored` in the
//! released v0.9.0, STAGE=2 in the version that made the table, and STAGE=3 in v0.9.0 again.
#[path = "saved/scratch.rs"]
#[allow(dead_code)]
mod scratch;

use knotrail::{compute::*, ordered2::*, pin, Pin};
use scratch::Scratch;
use std::{
    env, fs,
    path::Path,
    sync::{
        atomic::{AtomicU64, Ordering::Relaxed},
        Arc,
    },
};

const FOREIGN: &[u8] = include_bytes!("data/foreign-0.9.0.db");
/// STAGE=4 in the version that made the table, and STAGE=5 in v0.9.0.
const REPLACED: &str = "tests/data/replaced-0.9.0.db";
/// STAGE=6 in the version that made the table, and STAGE=7 in v0.9.0.
const VOUCHED: &str = "tests/data/vouched-0.9.0.db";
/// STAGE=8 in the version that gives the results another number when they are dropped, and
/// STAGE=9 in v0.9.0, where that number was always zero.
const FORGOTTEN: &str = "tests/data/forgotten-0.9.0.db";
const ROOMY: u64 = 1 << 20;
/// What was observed, and what the broken operation made of it.
const GIVEN: u64 = 77;
const WRONG: u64 = 78;

/// Gives back what was observed, and something more if it is broken.
struct Given(u64);
impl Operations for Given {
    type Value = u64;
    type Error = ();
    fn version(&self) -> Pin {
        [1; 32]
    }
    fn run(&self, call: Call<'_, u64>) -> Result<u64, ()> {
        Ok(call.observed.copied().unwrap_or(0) + self.0)
    }
    fn identity(&self, value: &u64) -> Pin {
        pin(&value.to_le_bytes())
    }
}
struct Bytes;
impl Codec for Bytes {
    type Value = u64;
    fn version(&self) -> Pin {
        [2; 32]
    }
    fn encode(&self, value: &u64) -> Vec<u8> {
        value.to_le_bytes().to_vec()
    }
    fn decode(&self, bytes: &[u8]) -> Option<u64> {
        Some(u64::from_le_bytes(bytes.try_into().ok()?))
    }
}
struct Desk {
    repo: Repository,
    store: Store<'static>,
    sessions: Arc<Sessions<Bytes>>,
}
impl Desk {
    fn new(file: &Path) -> Self {
        let mut repo = Repository::create(file, Durability::System).unwrap();
        let body = Body::new("Given", 1, &[]).unwrap();
        let first = commit(&Store::new(), &[], &[Edit::PutNode(1, body)]).unwrap();
        repo.publish("main", &first, &[]).unwrap();
        drop(repo);
        Self::open(file)
    }
    fn open(file: &Path) -> Self {
        let mut repo = Repository::open(file, Durability::System).unwrap();
        Self {
            store: repo.load(Verify::OnRead).unwrap(),
            sessions: Arc::new(Sessions::of(&mut repo, Bytes, ROOMY).unwrap()),
            repo,
        }
    }
    fn graph(&self) -> Graph<'_> {
        let head = self.repo.head("main").unwrap().unwrap();
        Graph::open(&self.store, head).unwrap()
    }
    fn session(&self, broken: u64) -> Session<Given> {
        Session::new(Given(broken), &self.graph(), Options::DEFAULT).unwrap()
    }
    fn save(&mut self, name: &str, session: &mut Session<Given>) {
        let sessions = self.sessions.clone();
        let saved = sessions.save(&mut self.repo, name, session);
        // Where an older version wrote behind a refutation, somebody has to drop that first.
        // Then the same session is saved.
        let is_refused = |why: &tables::Failed| why.to_string().contains("forget_results");
        if saved.as_ref().is_err_and(is_refused) {
            sessions.forget_results(&mut self.repo).unwrap();
            sessions.save(&mut self.repo, name, session).unwrap();
        } else {
            saved.unwrap();
        }
    }
    fn saved(&self, name: &str) -> Session<Given> {
        let (given, options) = (Given(0), Options::DEFAULT);
        let opened = self
            .sessions
            .open(&self.repo, name, given, &self.store, options);
        opened.unwrap().unwrap()
    }
    /// Save a checkpoint and what verifying it gives, or that it was found to be wrong.
    fn verify(&mut self, name: &str, session: &mut Session<Given>, finding: Option<Finding>) {
        self.save(name, session);
        let checkpoint = session.checkpoint(&self.graph(), &Bytes).unwrap();
        let sessions = self.sessions.clone();
        sessions
            .save_checkpoint(&mut self.repo, name, session, &checkpoint)
            .unwrap();
        let log = sessions.log(&self.repo, name).unwrap().unwrap();
        let entry = log.entries().last().unwrap().number();
        let given = Given(session.operations().0);
        let (options, budget) = (Options::DEFAULT, Budget::UNLIMITED);
        let receipt = log.verify_session(entry, given, &Bytes, &self.store, options, budget);
        let mut receipt = receipt.unwrap();
        assert_eq!(receipt.finding, None);
        receipt.finding = finding;
        assert_eq!(session.admit(&receipt), Ok(true));
        self.save(name, session);
    }
    fn observe(&self, session: &mut Session<Given>, value: u64) {
        session.observe(&self.graph(), [(1, value)]).unwrap();
    }
    /// What a session gets that begins here, knows of all refutations and may look up.
    fn ask(&mut self, name: &str) -> Option<u64> {
        let mut session = self.session(0);
        self.save(name, &mut session);
        let mut session = self.saved(name);
        self.observe(&mut session, GIVEN);
        session.value(0, 1).copied()
    }
    fn shared(&self, file: &Path) -> Vec<Vec<u8>> {
        let db = rusqlite::Connection::open(file).unwrap();
        let mut find = db.prepare("SELECT value FROM knotrail_result").unwrap();
        let all = find.query_map([], |r| r.get(0)).unwrap();
        all.map(Result::unwrap).collect()
    }
}
/// What the shared results have until all of them are dropped.
fn number(file: &Path) -> i64 {
    let db = rusqlite::Connection::open(file).unwrap();
    let sql = "SELECT turn FROM knotrail_derived WHERE session=0";
    db.query_row(sql, [], |r| r.get(0)).unwrap()
}
fn audit(desk: &Desk, file: &Path) {
    let mut db = rusqlite::Connection::open(file).unwrap();
    let tx = db.transaction().unwrap();
    for name in ["old", "also"] {
        let found = tables::audit(&tx, &desk.repo.lineage(), name);
        found.map(drop).unwrap();
    }
}
#[test]
#[ignore = "makes the file"]
fn make() {
    let file = env::var_os("FILE").expect("a file");
    let file = Path::new(&file);
    match env::var("STAGE").as_deref() {
        // The broken operation confirms a checkpoint of its own.
        Ok("1") => {
            let mut desk = Desk::new(file);
            let mut old = desk.session(WRONG - GIVEN);
            desk.observe(&mut old, GIVEN);
            desk.verify("old", &mut old, None);
        }
        // Another session is found to be wrong. That drops all shared results.
        Ok("2") => {
            let mut desk = Desk::open(file);
            let mut one = desk.session(0);
            desk.observe(&mut one, 5);
            desk.verify("one", &mut one, Some(Finding::Result { tick: 0, node: 1 }));
        }
        // The operation is repaired. The old value comes back from the checkpoint.
        Ok("3") => {
            let mut desk = Desk::open(file);
            let mut old = desk.saved("old");
            assert_eq!(old.value(0, 1), Some(&WRONG));
            desk.observe(&mut old, 3);
            desk.save("old", &mut old);
        }
        // Two sessions share a wrong result. One learns of a refutation and computes again.
        Ok("4") => {
            let mut desk = Desk::new(file);
            for name in ["old", "also"] {
                let mut session = desk.session(WRONG - GIVEN);
                desk.observe(&mut session, GIVEN);
                desk.verify(name, &mut session, None);
            }
            let mut one = desk.session(0);
            desk.observe(&mut one, 5);
            desk.verify("one", &mut one, Some(Finding::Result { tick: 0, node: 1 }));
            let mut also = desk.saved("also");
            desk.observe(&mut also, 3);
            also.settle(&desk.graph()).unwrap();
            assert_eq!(also.value(0, 1), Some(&GIVEN));
            desk.save("also", &mut also);
        }
        // The other one is saved with what its checkpoint says, in the same place.
        Ok("5") => {
            let mut desk = Desk::open(file);
            let log = desk.sessions.log(&desk.repo, "old").unwrap().unwrap();
            let (options, free) = (Options::DEFAULT, Budget::UNLIMITED);
            let made = log.session(Given(0), &Bytes, &desk.store, options, free);
            let mut made = made.unwrap();
            assert_eq!(made.value(0, 1), Some(&WRONG));
            desk.save("old", &mut made);
        }
        // A save that knows of no refutation writes down what the results are.
        Ok("6") => {
            let mut desk = Desk::new(file);
            let mut old = desk.session(WRONG - GIVEN);
            desk.observe(&mut old, GIVEN);
            desk.verify("old", &mut old, None);
        }
        // All of them go with a refutation, and then the same come back from a checkpoint.
        Ok("7") => {
            let mut desk = Desk::open(file);
            let mut one = desk.session(0);
            desk.observe(&mut one, 5);
            desk.verify("one", &mut one, Some(Finding::Result { tick: 0, node: 1 }));
            let log = desk.sessions.log(&desk.repo, "old").unwrap().unwrap();
            let (options, free) = (Options::DEFAULT, Budget::UNLIMITED);
            let made = log.session(Given(0), &Bytes, &desk.store, options, free);
            desk.save("old", &mut made.unwrap());
        }
        // All results are dropped on purpose, and computed and saved again.
        Ok("8") => {
            let mut desk = Desk::new(file);
            let sessions = desk.sessions.clone();
            let mut both = ["old", "also"].map(|name| (name, desk.session(0)));
            for (name, session) in &mut both {
                desk.observe(session, GIVEN);
                desk.save(name, session);
            }
            sessions.forget_results(&mut desk.repo).unwrap();
            for (name, session) in &mut both {
                desk.save(name, session);
            }
            assert_ne!(number(file), 0);
        }
        // v0.9.0 opens it, runs nothing, goes on with one session, and finds nothing wrong.
        Ok("9") => {
            let before = number(file);
            let mut desk = Desk::open(file);
            for name in ["old", "also"] {
                let session = desk.saved(name);
                assert_eq!(session.value(0, 1), Some(&GIVEN));
                assert_eq!(session.spent().physical.operations, 0);
            }
            let mut old = desk.saved("old");
            desk.observe(&mut old, 3);
            desk.save("old", &mut old);
            assert_eq!(number(file), before);
            audit(&desk, file);
            // A pack would lie beside the file, so it compacts a copy.
            let copy = file.with_extension("copy");
            fs::copy(file, &copy).unwrap();
            let wal = |file: &Path| format!("{}-wal", file.display());
            fs::copy(wal(file), wal(&copy)).unwrap();
            let mut there = Desk::open(&copy);
            let head = there.repo.head("main").unwrap().unwrap();
            there.repo.compact(&there.store, &[head], 9).unwrap();
            audit(&there, &copy);
            assert_eq!(number(&copy), before);
        }
        _ => panic!("STAGE is 1 to 9"),
    }
    let db = rusqlite::Connection::open(file).unwrap();
    let end = "PRAGMA wal_checkpoint(TRUNCATE)";
    db.query_row(end, [], |_| Ok(())).unwrap();
}
/// v0.9.0 verified a checkpoint with the broken operation, and gave the wrong value back
/// from it after another session was found to be wrong. It counts here only if it was made
/// after the session had given up what it held.
#[test]
fn a_checkpoint_from_before_a_refutation_gives_nothing_back() {
    let scratch = Scratch::new();
    let file = scratch.0.join("graph");
    fs::write(&file, FOREIGN).unwrap();
    let mut desk = Desk::open(&file);
    let mut old = desk.saved("old");
    assert_eq!(old.value(0, 1), None);
    assert!(!old.checkpoints()[0].has_authority());
    old.settle(&desk.graph()).unwrap();
    assert_eq!(old.value(0, 1), Some(&GIVEN));
    // What it computed since then is there after a restart, and nothing runs.
    desk.save("old", &mut old);
    let again = desk.saved("old");
    assert_eq!(again.value(0, 1), Some(&GIVEN));
    assert_eq!(again.spent().physical.operations, 0);
    // So is a checkpoint that was made since, also without the rows.
    let mut again = again;
    desk.verify("old", &mut again, None);
    let counts = |session: &Session<Given>| -> Vec<bool> {
        let all = session.checkpoints().iter();
        all.map(Standing::has_authority).collect()
    };
    assert_eq!(counts(&again), [false, true]);
    let db = rusqlite::Connection::open(&file).unwrap();
    db.execute_batch("DELETE FROM knotrail_placed").unwrap();
    let third = desk.saved("old");
    assert_eq!(counts(&third), [false, true]);
    assert_eq!(
        third.value(third.ticks() - 1, 1),
        again.value(again.ticks() - 1, 1)
    );
    // The log that others verify from says the same.
    let log = desk.sessions.log(&desk.repo, "old").unwrap().unwrap();
    let all = log.standings().unwrap();
    let all = all.iter().map(Standing::has_authority);
    assert_eq!(all.collect::<Vec<_>>(), [false, true]);
}
/// The save that tells a running session of a refutation vouches for nothing of it, and
/// neither does its checkpoint from before.
#[test]
fn a_save_that_tells_of_a_refutation_vouches_for_nothing() {
    let scratch = Scratch::new();
    let file = scratch.0.join("graph");
    let mut desk = Desk::new(&file);
    let mut old = desk.session(WRONG - GIVEN);
    desk.observe(&mut old, GIVEN);
    desk.verify("old", &mut old, None);
    let mut one = desk.session(0);
    desk.observe(&mut one, 5);
    desk.verify("one", &mut one, Some(Finding::Result { tick: 0, node: 1 }));
    assert_eq!(old.value(0, 1), Some(&WRONG), "nobody has told it yet");
    desk.save("old", &mut old);
    assert_eq!(old.value(0, 1), None);
    let mut opened = desk.saved("old");
    assert_eq!(opened.value(0, 1), None);
    opened.settle(&desk.graph()).unwrap();
    assert_eq!(opened.value(0, 1), Some(&GIVEN));
}
/// A session made again from a checkpoint in its log holds what the checkpoint says. It is
/// told at its next save, and shares none of that.
#[test]
fn a_session_made_from_an_old_checkpoint_shares_nothing() {
    let scratch = Scratch::new();
    let file = scratch.0.join("graph");
    let mut desk = Desk::new(&file);
    let mut old = desk.session(WRONG - GIVEN);
    desk.observe(&mut old, GIVEN);
    desk.verify("old", &mut old, None);
    // Read while nobody knew.
    let log = desk.sessions.log(&desk.repo, "old").unwrap().unwrap();
    let mut one = desk.session(0);
    desk.observe(&mut one, 5);
    desk.verify("one", &mut one, Some(Finding::Result { tick: 0, node: 1 }));

    let (options, free) = (Options::DEFAULT, Budget::UNLIMITED);
    let made = log.session(Given(0), &Bytes, &desk.store, options, free);
    let mut made = made.unwrap();
    assert_eq!(made.value(0, 1), Some(&WRONG), "nothing came from there");
    desk.save("old", &mut made);
    assert_eq!(made.value(0, 1), None);
    let wrong = WRONG.to_le_bytes().to_vec();
    assert!(!desk.shared(&file).contains(&wrong));
    made.settle(&desk.graph()).unwrap();
    assert_eq!(made.value(0, 1), Some(&GIVEN));
    desk.save("old", &mut made);
    assert_eq!(desk.saved("old").value(0, 1), Some(&GIVEN));
}
/// v0.9.0 replaces a shared result in its place. The rows of a session that computed it
/// again after a refutation still name that place, and nothing in them changes. It takes
/// nothing from there, is not refuted for it, and hands nothing of it on.
#[test]
fn a_result_that_was_replaced_later_is_not_taken() {
    let wrong = WRONG.to_le_bytes().to_vec();
    for is_saved_first in [false, true] {
        let scratch = Scratch::new();
        let file = scratch.0.join("graph");
        fs::copy(REPLACED, &file).unwrap();
        let mut desk = Desk::open(&file);
        assert!(
            desk.shared(&file).contains(&wrong),
            "the file shows nothing"
        );
        let mut also = desk.saved("also");
        assert_ne!(also.value(0, 1), Some(&WRONG));
        if is_saved_first {
            desk.save("also", &mut also);
            assert!(!desk.shared(&file).contains(&wrong));
            assert_eq!(desk.ask("asks"), Some(GIVEN));
            also = desk.saved("also");
        }
        also.settle(&desk.graph()).unwrap();
        assert_eq!(also.value(0, 1), Some(&GIVEN));
        desk.save("also", &mut also);
        let again = desk.saved("also");
        assert_eq!(again.value(0, 1), Some(&GIVEN));
        assert_eq!(again.spent().physical.operations, 0);
        assert_eq!(desk.ask("asks later"), Some(GIVEN));
        let mut old = desk.saved("old");
        old.settle(&desk.graph()).unwrap();
        assert_eq!(old.value(0, 1), Some(&GIVEN));
    }
}
/// The shared results are bit for bit those that this version wrote down once, and since then
/// somebody was found to be wrong. That they are the same says nothing for them.
#[test]
fn the_same_results_do_not_count_again_after_a_refutation() {
    let scratch = Scratch::new();
    let file = scratch.0.join("graph");
    fs::copy(VOUCHED, &file).unwrap();
    let mut desk = Desk::open(&file);
    assert!(desk.shared(&file).contains(&WRONG.to_le_bytes().to_vec()));
    // One that never saved, one that is saved first, and one after other saves.
    let mut first = desk.session(0);
    desk.observe(&mut first, GIVEN);
    assert_eq!(first.value(0, 1), Some(&GIVEN));
    assert_eq!(desk.ask("new"), Some(GIVEN));
    let mut old = desk.saved("old");
    old.settle(&desk.graph()).unwrap();
    assert_eq!(old.value(0, 1), Some(&GIVEN));
    desk.save("old", &mut old);
    assert_eq!(desk.ask("later"), Some(GIVEN));
    assert!(!desk.shared(&file).contains(&WRONG.to_le_bytes().to_vec()));
    Repository::check_sessions(&file).unwrap();
}
/// The same session was found to be wrong once in each of two copies, for other reasons. One
/// that runs and heard of the first only is not taken for one that knows of the second.
#[test]
fn as_many_refutations_in_a_copy_are_not_the_same() {
    let scratch = Scratch::new();
    let (file, copy) = (scratch.0.join("graph"), scratch.0.join("copy"));
    let wrong = |tick| Some(Finding::Result { tick, node: 1 });
    let mut desk = Desk::new(&file);
    let mut one = desk.session(0);
    desk.observe(&mut one, 5);
    desk.save("one", &mut one);
    let mut running = desk.session(WRONG - GIVEN);
    desk.save("running", &mut running);
    drop(desk.repo.backup(&copy).unwrap());

    desk.verify("one", &mut one, wrong(0));
    let mut there = Desk::open(&copy);
    let mut other = there.saved("one");
    there.observe(&mut other, 6);
    there.verify("one", &mut other, wrong(1));

    // It asks here, where it hears of the first, and computes with what is still broken.
    let options = Options::DEFAULT;
    let broken = Given(WRONG - GIVEN);
    let opened = desk
        .sessions
        .open(&desk.repo, "running", broken, &desk.store, options);
    let mut running = opened.unwrap().unwrap();
    desk.observe(&mut running, GIVEN);
    assert_eq!(running.value(0, 1), Some(&WRONG));
    there.save("running", &mut running);
    assert!(!there.shared(&copy).contains(&WRONG.to_le_bytes().to_vec()));
    assert_eq!(there.ask("new"), Some(GIVEN));
}
/// The refutations in the row of the repository.
fn listed(file: &Path) -> Vec<u8> {
    let db = rusqlite::Connection::open(file).unwrap();
    let sql = "SELECT content FROM knotrail_doubt WHERE owner=x''";
    let row: Vec<u8> = db.query_row(sql, [], |r| r.get(0)).unwrap();
    row[if row[32] == 0 { 33 } else { 65 }..].to_vec()
}
/// What happens to the session "one": 'r' finds its first tick to be wrong, 'R' the second,
/// and 'o' observes something.
fn play(desk: &mut Desk, what: &str) {
    for step in what.chars() {
        let mut one = desk.saved("one");
        let wrong = |tick| Some(Finding::Result { tick, node: 1 });
        match step {
            'r' => desk.verify("one", &mut one, wrong(0)),
            'R' => desk.verify("one", &mut one, wrong(1)),
            _ => {
                desk.observe(&mut one, 6);
                desk.save("one", &mut one);
            }
        }
    }
}
/// One that can be refuted, and one that goes on with the broken operation.
fn two_sessions(file: &Path) -> Desk {
    let mut desk = Desk::new(file);
    let mut one = desk.session(0);
    desk.observe(&mut one, 5);
    desk.observe(&mut one, 7);
    desk.save("one", &mut one);
    let mut running = desk.session(WRONG - GIVEN);
    desk.save("running", &mut running);
    desk
}
/// The running session hears of what is known here, computes a wrong result, and is saved
/// there. Returns whether others can take it there.
fn shares(desk: &Desk, there: &mut Desk, copy: &Path) -> bool {
    let broken = Given(WRONG - GIVEN);
    let (options, repo) = (Options::DEFAULT, &desk.repo);
    let opened = desk
        .sessions
        .open(repo, "running", broken, &desk.store, options);
    let mut running = opened.unwrap().unwrap();
    desk.observe(&mut running, GIVEN);
    assert_eq!(running.value(0, 1), Some(&WRONG));
    there.save("running", &mut running);
    let is_shared = there.shared(copy).contains(&WRONG.to_le_bytes().to_vec());
    let expected = if is_shared { WRONG } else { GIVEN };
    assert_eq!(there.ask("new"), Some(expected));
    is_shared
}
/// Two copies know the same only if the same entries say so, whatever became of the table.
#[test]
fn copies_know_the_same_only_if_their_logs_say_the_same() {
    for (before, here, there_did, is_same) in [
        ("", "r", "R", false),
        ("", "r", "r", true),
        ("", "r", "ro", true),
        ("", "r", "or", false),
        ("", "r", "rr", false),
        ("", "rr", "Rr", false),
        ("", "rR", "rR", true),
        ("r", "", "", true),
        ("r", "o", "oo", true),
        ("r", "R", "r", false),
        ("r", "r", "", false),
        ("r", "", "R", false),
        ("", "", "r", false),
    ] {
        // As it is, lost, and the one from before, which v0.9.0 would leave.
        for table in ["whole", "lost", "old"] {
            let at = format!("{before:?} {here:?} {there_did:?} {table}");
            let scratch = Scratch::new();
            let (file, copy) = (scratch.0.join("graph"), scratch.0.join("copy"));
            let mut desk = two_sessions(&file);
            play(&mut desk, before);
            drop(desk.repo.backup(&copy).unwrap());
            play(&mut desk, here);
            let db = rusqlite::Connection::open(&copy).unwrap();
            db.execute_batch("CREATE TABLE old AS SELECT * FROM knotrail_doubt")
                .unwrap();
            play(&mut Desk::open(&copy), there_did);
            let full = listed(&copy);
            let harm = match table {
                "whole" => "",
                "lost" => "DROP TABLE knotrail_doubt;",
                _ => "DELETE FROM knotrail_doubt; INSERT INTO knotrail_doubt SELECT * FROM old;",
            };
            db.execute_batch(&format!("{harm} DROP TABLE old")).unwrap();
            drop(db);
            let mut there = Desk::open(&copy);
            assert_eq!(shares(&desk, &mut there, &copy), is_same, "{at}");
            assert_eq!(listed(&copy), full, "{at}");
            assert_eq!(listed(&file) == full, is_same, "{at}");
        }
    }
}
/// A list names refutations that the log beside it does not have, as after a log from an
/// older copy. A new one is noticed all the same, whichever has more, and none is let go.
#[test]
fn a_list_that_is_ahead_of_its_log_hides_no_new_refutation() {
    for here in ["r", "rr", "rR"] {
        for (there_did, at) in [("R", 1), ("RR", 2), ("RRR", 3)] {
            let scratch = Scratch::new();
            let (file, copy) = (scratch.0.join("graph"), scratch.0.join("copy"));
            let mut desk = two_sessions(&file);
            drop(desk.repo.backup(&copy).unwrap());
            play(&mut desk, here);
            let ahead = listed(&file);
            let db = rusqlite::Connection::open(&copy).unwrap();
            db.execute("ATTACH ?1 AS other", [file.to_str().unwrap()])
                .unwrap();
            db.execute_batch(
                "DELETE FROM knotrail_doubt;
                 INSERT INTO main.knotrail_doubt SELECT * FROM other.knotrail_doubt;
                 DETACH other",
            )
            .unwrap();
            drop(db);
            let mut there = Desk::open(&copy);
            play(&mut there, there_did);
            let both = listed(&copy);
            assert_eq!(both.len(), 2 * ahead.len(), "{here} {at}");
            assert!(both.chunks(80).any(|one| one == ahead), "{here} {at}");
            assert!(!shares(&desk, &mut there, &copy), "{here} {at}");
        }
    }
}
/// The receipt that counts lies behind others that found nothing, and is found without the
/// table.
#[test]
fn the_last_refutation_is_found_behind_other_receipts() {
    let scratch = Scratch::new();
    let file = scratch.0.join("graph");
    let mut desk = two_sessions(&file);
    play(&mut desk, "r");
    let list = listed(&file);
    let mut one = desk.saved("one");
    for value in 0..5 {
        desk.observe(&mut one, value);
        desk.verify("one", &mut one, None);
    }
    assert_eq!(listed(&file), list);
    let db = rusqlite::Connection::open(&file).unwrap();
    db.execute_batch("DROP TABLE knotrail_doubt").unwrap();
    let mut other = desk.session(0);
    desk.save("other", &mut other);
    assert_eq!(listed(&file), list);
}
/// Two sessions that ran before their first save have another value each for one cause, so
/// one of them broke the contract. Nobody was refuted, and nobody can say which it is. The
/// save that meets both keeps neither for others, and whoever had one computes it again.
#[test]
fn two_values_of_one_cause_are_both_given_up() {
    for (first, second) in [(0, 1), (1, 0)] {
        let scratch = Scratch::new();
        let file = scratch.0.join("graph");
        let mut desk = Desk::new(&file);
        let mut running = [first, second].map(|broken| {
            let mut session = desk.session(broken * (WRONG - GIVEN));
            // The second tick is no part of it, and stays shared.
            desk.observe(&mut session, GIVEN);
            desk.observe(&mut session, 7 + broken);
            session
        });
        for (name, session) in ["first", "second"].into_iter().zip(&mut running) {
            desk.save(name, session);
        }
        let of = |value: u64| value.to_le_bytes().to_vec();
        let has = |desk: &Desk| {
            let shared = desk.shared(&file);
            [GIVEN, WRONG].map(|value| shared.contains(&of(value)))
        };
        assert_eq!(has(&desk), [false; 2], "{first} came first");
        Repository::check_sessions(&file).unwrap();
        for name in ["first", "second"] {
            let opened = desk.saved(name);
            assert_eq!(opened.value(0, 1), None, "{name}, {first} came first");
        }
        // A running one does not hand on what it still has.
        for (name, session) in ["first", "second"].into_iter().zip(&mut running) {
            desk.observe(session, 20);
            desk.save(name, session);
            assert_eq!(has(&desk), [false; 2], "{name}, {first} came first");
        }
        for name in ["first", "second", "first"] {
            let mut opened = desk.saved(name);
            opened.settle(&desk.graph()).unwrap();
            assert_eq!(opened.value(0, 1), Some(&GIVEN), "{name}");
            desk.save(name, &mut opened);
        }
        assert_eq!(has(&desk), [true, false], "{first} came first");
        assert_eq!(desk.ask("asks"), Some(GIVEN));
        Repository::check_sessions(&file).unwrap();
    }
}
/// One save gives all of them up, however many there are, and still shares what is new.
#[test]
fn many_values_are_given_up_at_once() {
    let scratch = Scratch::new();
    let file = scratch.0.join("graph");
    let mut desk = Desk::new(&file);
    let [mut right, mut wrong] = [0, 1].map(|broken| {
        let mut session = desk.session(broken);
        (0..40).for_each(|at| desk.observe(&mut session, 100 + 2 * at));
        session
    });
    desk.save("right", &mut right);
    assert_eq!(desk.shared(&file).len(), 40);
    desk.observe(&mut wrong, 1000);
    desk.save("wrong", &mut wrong);
    assert_eq!(desk.shared(&file), [1001_u64.to_le_bytes()]);
    Repository::check_sessions(&file).unwrap();
    let mut opened = desk.saved("right");
    assert_eq!(opened.value(3, 1), None);
    opened.settle(&desk.graph()).unwrap();
    assert_eq!(opened.value(3, 1), Some(&106));
}
/// A codec may write one value in other bytes each time. That is no contradiction, and two
/// honest sessions that are saved in turns keep what they have.
#[test]
fn one_value_in_other_bytes_is_no_contradiction() {
    /// The value and then a number that means nothing.
    struct Loose(AtomicU64);
    impl Codec for Loose {
        type Value = u64;
        fn version(&self) -> Pin {
            [5; 32]
        }
        fn encode(&self, value: &u64) -> Vec<u8> {
            let count = self.0.fetch_add(1, Relaxed);
            [value.to_le_bytes(), count.to_le_bytes()].concat()
        }
        fn decode(&self, bytes: &[u8]) -> Option<u64> {
            Some(u64::from_le_bytes(*bytes.first_chunk()?))
        }
    }
    let scratch = Scratch::new();
    let file = scratch.0.join("graph");
    let mut desk = Desk::new(&file);
    let loose = Arc::new(Sessions::of(&mut desk.repo, Loose(AtomicU64::new(0)), ROOMY).unwrap());
    // One alone finds its own results again when it is told the same twice.
    let mut alone = desk.session(0);
    for tick in 0..20 {
        desk.observe(&mut alone, tick % 3);
        loose.save(&mut desk.repo, "alone", &mut alone).unwrap();
    }
    assert_eq!(desk.shared(&file).len(), 3);
    let (given, options) = (Given(0), Options::DEFAULT);
    let opened = loose.open(&desk.repo, "alone", given, &desk.store, options);
    let opened = opened.unwrap().unwrap();
    assert!((0..20).all(|tick| opened.value(tick, 1) == Some(&(tick % 3))));
    let names = ["first", "second"];
    let mut running = names.map(|_| desk.session(0));
    for tick in 0..20 {
        for (name, session) in names.iter().zip(&mut running) {
            desk.observe(session, tick);
            loose.save(&mut desk.repo, name, session).unwrap();
        }
    }
    assert_eq!(desk.shared(&file).len(), 20);
    for name in names {
        let (given, options) = (Given(0), Options::DEFAULT);
        let opened = loose.open(&desk.repo, name, given, &desk.store, options);
        let opened = opened.unwrap().unwrap();
        let values = (0..20).map(|tick| opened.value(tick, 1).copied());
        assert!(values.eq((0..20).map(Some)), "{name}");
        assert_eq!(opened.spent().physical.operations, 0);
    }
    Repository::check_sessions(&file).unwrap();
}
/// How somebody comes to a session who was never told what the repository knows.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Made {
    /// From its log, which knows which checkpoints are in doubt.
    Log,
    /// From the entries alone, which do not.
    Entries,
    /// From nothing, under a name of its own.
    New,
    /// From its log, after v0.9.0 had saved it with the wrong value.
    Foreign,
}
/// Whoever is not told of a refutation doubts every checkpoint from before its first save.
/// None gets its authority back, neither in the running session nor for whoever opens it,
/// and the wrong value never returns.
#[test]
fn no_way_to_make_a_session_gives_a_checkpoint_its_authority_back() {
    for how in [Made::Log, Made::Entries, Made::New, Made::Foreign] {
        for is_settled in [false, true] {
            made_again(how, is_settled);
        }
    }
}
fn made_again(how: Made, is_settled: bool) {
    let at = format!("{how:?} {is_settled}");
    let scratch = Scratch::new();
    let file = scratch.0.join("graph");
    let mut desk = if how == Made::Foreign {
        fs::write(&file, FOREIGN).unwrap();
        Desk::open(&file)
    } else {
        let mut desk = Desk::new(&file);
        let mut old = desk.session(WRONG - GIVEN);
        desk.observe(&mut old, GIVEN);
        desk.verify("old", &mut old, None);
        let mut one = desk.session(0);
        desk.observe(&mut one, 5);
        desk.verify("one", &mut one, Some(Finding::Result { tick: 0, node: 1 }));
        desk
    };

    let counts = |session: &Session<Given>| -> Vec<bool> {
        let all = session.checkpoints().iter();
        all.map(Standing::has_authority).collect()
    };
    let saved = desk.sessions.log(&desk.repo, "old").unwrap().unwrap();
    let (options, free) = (Options::DEFAULT, Budget::UNLIMITED);
    let make = |log: &Log| log.session(Given(0), &Bytes, &desk.store, options, free);
    let (name, mut made) = match how {
        Made::Log | Made::Foreign => ("old", make(&saved).unwrap()),
        Made::Entries => {
            let entries = saved.entries().iter();
            let entries = entries.map(|e| (e.as_bytes().to_vec(), e.digest()));
            ("old", make(&Log::read(entries).unwrap()).unwrap())
        }
        Made::New => {
            let mut new = desk.session(0);
            desk.observe(&mut new, GIVEN);
            ("new", new)
        }
    };
    if is_settled {
        made.settle(&desk.graph()).unwrap();
    }
    let before = counts(&made).len();
    let db = rusqlite::Connection::open(&file).unwrap();
    for save in 0..3 {
        desk.save(name, &mut made);
        assert_eq!(counts(&made), vec![false; before], "{at}, save {save}");
        let mut opened = desk.saved(name);
        assert_eq!(counts(&opened), vec![false; before], "{at}, save {save}");
        desk.observe(&mut opened, 3 + save);
        desk.save(name, &mut opened);
        // Without the rows only a checkpoint could give anything back.
        db.execute_batch("DELETE FROM knotrail_placed").unwrap();
        made = desk.saved(name);
        assert_eq!(counts(&made), vec![false; before], "{at}, save {save}");
        assert_ne!(made.value(0, 1), Some(&WRONG), "{at}, save {save}");
        made.settle(&desk.graph()).unwrap();
        assert_eq!(made.value(0, 1), Some(&GIVEN), "{at}, save {save}");
    }
    // What it verifies from now on counts.
    desk.verify(name, &mut made, None);
    assert_eq!(counts(&made).last(), Some(&true), "{at}");
    assert_eq!(counts(&desk.saved(name)), counts(&made), "{at}");
}
#[test]
fn no_save_vouches_for_what_nobody_compared() {
    for saves in 0..3 {
        let scratch = Scratch::new();
        let file = scratch.0.join("graph");
        fs::write(&file, FOREIGN).unwrap();
        let mut desk = Desk::open(&file);
        let wrong = WRONG.to_le_bytes().to_vec();
        assert!(
            desk.shared(&file).contains(&wrong),
            "the file shows nothing"
        );
        // Nothing is saved before this looks it up.
        let mut one = desk.saved("one");
        desk.observe(&mut one, GIVEN);
        assert_eq!(one.value(1, 1), Some(&GIVEN));
        for save in 0..saves {
            let mut session = desk.session(0);
            desk.observe(&mut session, 9 + save);
            desk.save(&format!("saved {save}"), &mut session);
            assert!(!desk.shared(&file).contains(&wrong), "{save} of {saves}");
        }
        assert_eq!(desk.ask("asks"), Some(GIVEN), "after {saves}");
        assert_eq!(desk.ask("asks again"), Some(GIVEN), "after {saves}");
    }
}
/// All results were dropped, which gave them another number. v0.9.0 went on with the file, kept
/// the number and found nothing wrong. So nothing is computed again here, and whoever took
/// some still notices when they are dropped once more.
#[test]
fn v0_9_0_goes_on_with_results_that_were_dropped_once() {
    let scratch = Scratch::new();
    let file = scratch.0.join("graph");
    fs::write(&file, fs::read(FORGOTTEN).unwrap()).unwrap();
    let before = number(&file);
    assert_ne!(before, 0);
    let mut desk = Desk::open(&file);
    audit(&desk, &file);
    let [mut old, mut also] = ["old", "also"].map(|name| desk.saved(name));
    assert_eq!([old.ticks(), also.ticks()], [2, 1]);
    for session in [&old, &also] {
        assert_eq!(session.value(0, 1), Some(&GIVEN));
        assert_eq!(session.spent().physical.operations, 0);
    }
    assert_eq!(old.value(1, 1), Some(&3));
    desk.observe(&mut old, 4);
    desk.save("old", &mut old);
    assert_eq!(number(&file), before);
    assert_eq!(old.value(0, 1), Some(&GIVEN), "nothing was dropped");

    let sessions = desk.sessions.clone();
    sessions.forget_results(&mut desk.repo).unwrap();
    desk.save("also", &mut also);
    assert_eq!(also.value(0, 1), None, "it keeps what it took");
    also.settle(&desk.graph()).unwrap();
    assert_eq!(also.value(0, 1), Some(&GIVEN));
    assert_ne!(number(&file), before);
}
